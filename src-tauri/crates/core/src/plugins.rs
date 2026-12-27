//! Plugins: where they come from, what their manifest says, and the
//! processes that run them.
//!
//! A source is a git repository cloned under the app's directory, or a
//! directory on the machine for a plugin being written. Its manifest,
//! `workbench-plugins.toml`, names any number of plugins, each with the
//! command that runs it and a summary of what it declares. The core keeps
//! the list of sources and which plugins are on, runs one process per
//! plugin that is, and tells the window as each changes state.

use crate::events::Sink;
use crate::known::KnownSource;
use crate::newer_keys;
use crate::show::{
    Answer, DiffRequest, NotifyRequest, PresentRequest, ShowRequest, ToolRequest, DIFF_REQUEST,
    NOTIFY_REQUEST, PRESENT_REQUEST, SHOW_REQUEST,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The event a plugin's state change is told by.
pub const PLUGIN_STATE: &str = "plugin_state";

/// The event a section's rows are told by, one section of one project at
/// a time.
pub const PLUGIN_SECTION: &str = "plugin_section";

/// The event an action's error is told by.
pub const PLUGIN_NOTICE: &str = "plugin_notice";

/// The event a plugin's page is told by, one project at a time.
pub const PLUGIN_VIEW: &str = "plugin_view";

/// The event a message for an open page is told by.
pub const PLUGIN_VIEW_DATA: &str = "plugin_view_data";

/// The event a plugin's notification that names no session is told by.
pub const PLUGIN_NOTIFY: &str = "plugin_notify";

/// The event a plugin's mark on a session's row is told by.
pub const PLUGIN_MARK: &str = "plugin_mark";

/// The event a web address a plugin opens is told by.
pub const PLUGIN_OPEN_URL: &str = "plugin_open_url";

/// The event a plugin's ask to start a session is told by. The window puts
/// it before the user and starts nothing without a yes.
pub const PLUGIN_START: &str = "plugin_start";

/// The event a line a plugin sends to a session it started is told by.
pub const PLUGIN_SEND: &str = "plugin_send";

/// The event a line a plugin tells a session it heard from is told by.
pub const PLUGIN_TELL: &str = "plugin_tell";

/// The event told as a plugin that tells sessions comes to hear from one,
/// so the window keeps a record of its own of whom each plugin heard from.
pub const PLUGIN_HEARD: &str = "plugin_heard";

/// The event told when an enabled plugin comes to listen for commands, or
/// the last one stops, so the hooks are brought up to date at once.
pub const PLUGIN_HEARS: &str = "plugin_hears";

/// The event a plugin's commands for the palette are told by, one project
/// at a time.
pub const PLUGIN_PALETTE: &str = "plugin_palette";

/// The manifest at a source's root.
pub const MANIFEST: &str = "workbench-plugins.toml";

/// A plugin as its manifest declares it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Declared {
    pub name: String,
    /// The plugin's directory, relative to the source.
    pub path: String,
    pub description: String,
    pub version: String,
    /// The program and its arguments, run in the plugin's directory.
    pub run: Vec<String>,
    /// The command that produces what `run` needs, run where `run` is.
    /// Empty for a plugin whose script is in its directory already.
    pub build: Vec<String>,
    pub tools: Vec<String>,
    pub sections: Vec<String>,
    /// "wide" or "full", when the plugin has a view.
    pub view: Option<String>,
    /// The beginnings of the shell commands the plugin is told a session
    /// ran, each as words separated by one space.
    #[serde(default)]
    pub commands: Vec<String>,
    /// The ids of the commands the plugin may put in the command palette.
    /// Not the shell commands of `commands`: these are the user's to pick.
    #[serde(default)]
    pub palette: Vec<String>,
    /// Which sessions the plugin may write a line to unasked: `heard`, the
    /// ones it heard from, or none.
    #[serde(default)]
    pub tells: Option<String>,
    /// What the plugin writes to those sessions, in its own words, for the
    /// settings row and the question asked when it is turned on.
    #[serde(default)]
    pub tells_why: Option<String>,
}

impl Declared {
    /// A plugin the app's own list names and no manifest has been read
    /// for yet: the name and the line the list carries, and nothing else
    /// until the source is fetched.
    pub(crate) fn listed(name: &str, description: &str) -> Self {
        Self {
            name: name.to_string(),
            path: String::new(),
            description: description.to_string(),
            version: String::new(),
            run: Vec::new(),
            build: Vec::new(),
            tools: Vec::new(),
            sections: Vec::new(),
            view: None,
            commands: Vec::new(),
            palette: Vec::new(),
            tells: None,
            tells_why: None,
        }
    }
}

/// Where a plugin process is, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Off,
    /// The build the manifest declares is running; the process comes after
    /// it.
    Building,
    Starting,
    Running,
    /// Went, and will be started again after a pause.
    Stopped,
    /// Could not be started at all.
    Failed,
}

/// What the plugin said of itself as it came up.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Hello {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub tools: Vec<serde_json::Value>,
    #[serde(default)]
    pub sections: Vec<serde_json::Value>,
    #[serde(default)]
    pub view: Option<serde_json::Value>,
}

/// A running plugin's tool, as the tool server offers it to the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedTool {
    /// The plugin's name, an underscore and the tool's, so nothing
    /// collides with the app's tools or another plugin's.
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
    /// Where a call goes: the source, the plugin, and the tool as the
    /// plugin calls it.
    pub source: String,
    pub plugin: String,
    pub tool: String,
    /// Whether the plugin said the tool only reads, with `"readOnly": true`
    /// in its greeting. Plugins run with the user's privileges, so the word
    /// is taken as given: the tool is listed with MCP's `readOnlyHint` and a
    /// session that reads only leaves it to the mode.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

/// The file the running plugins' tools are listed in, which the tool
/// server reads as the agent asks.
pub fn tools_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("plugin-tools.json")
}

/// The tools of the plugins running here, as the core published them. No
/// file, or one that cannot be read, means no plugin is running.
pub fn published(home: &Path) -> Vec<PublishedTool> {
    std::fs::read_to_string(tools_path(home))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Whether `name`, as the tool server lists it, is a running plugin's tool
/// that the plugin said only reads. A name one of the server's own tools
/// has is the server's, whatever a plugin published under it.
pub fn reading_tool(home: &Path, name: &str) -> bool {
    !crate::mcp::own_name(name)
        && published(home)
            .iter()
            .any(|tool| tool.name == name && tool.read_only)
}

/// A schema for a tool that declared none: arguments of any shape.
fn any_object() -> serde_json::Value {
    serde_json::json!({ "type": "object", "properties": {} })
}

/// A plugin as the window lists it: the manifest's word plus what is on
/// and running.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    #[serde(flatten)]
    pub declared: Declared,
    pub enabled: bool,
    /// Whether the user allowed it to tell sessions, by turning it on while
    /// its manifest declared `tells`.
    pub tells_allowed: bool,
    pub state: State,
    /// Why the state is what it is, when there is something to say.
    pub detail: Option<String>,
    pub hello: Option<Hello>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    /// "git" for a clone, "dir" for a directory on the machine.
    pub kind: String,
    /// The URL or the path, as given.
    pub location: String,
    /// The ref asked for, when one was.
    pub reference: Option<String>,
    /// The commit the clone is at.
    pub commit: Option<String>,
    /// A newer commit on the ref, once a check found one.
    pub newer: Option<String>,
    /// Why the source is unusable, when it is.
    pub error: Option<String>,
    /// Whether the app's own list names this source.
    pub known: bool,
    pub plugins: Vec<PluginInfo>,
}

/// The state change of one plugin, as told to the window.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateEvent {
    pub source: String,
    pub name: String,
    pub state: State,
    pub detail: Option<String>,
    pub hello: Option<Hello>,
}

/// One of the named options a choice offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

/// What an action asks for before it runs: a line of text, or a choice
/// among named options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub id: String,
    pub label: String,
    /// "text" or "choice".
    pub kind: String,
    #[serde(default)]
    pub options: Option<Vec<Choice>>,
    #[serde(default)]
    pub placeholder: Option<String>,
}

/// Something the user can have a plugin do, on a row or on a section's
/// header. An action with fields is asked about first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub input: Option<Vec<Field>>,
    /// What the dialog that asks for the fields is titled, in place of the
    /// label.
    #[serde(default)]
    pub title: Option<String>,
    /// What the dialog's button says, in place of Run.
    #[serde(default)]
    pub run: Option<String>,
    /// A line the dialog says under its title.
    #[serde(default)]
    pub help: Option<String>,
}

/// A plugin that hears a command: whether it tells sessions, where its
/// input goes, and which parts of the line it hears.
type Listener = (Key, bool, Arc<Mutex<ChildStdin>>, Vec<usize>);

/// The most an action's dialog title may hold, in characters.
const ACTION_TITLE_MOST: usize = 60;

/// The most an action's button label may hold, in characters.
const ACTION_RUN_MOST: usize = 24;

/// The most an action's line of help may hold, in characters.
const ACTION_HELP_MOST: usize = 200;

/// A plugin's words on one line, or None when nothing is left of them or
/// they run past `most` characters.
fn short_line(words: Option<String>, most: usize) -> Option<String> {
    words
        .map(|words| words.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|words| !words.is_empty() && words.chars().count() <= most)
}

/// A line of a section, as the tree draws it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub detail: Option<String>,
    /// "ok", "busy", "waiting" or "failed", drawn as a session's dot is.
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub actions: Option<Vec<Action>>,
    /// Which of the row's actions Enter runs.
    #[serde(default)]
    pub default: Option<String>,
    /// What the row says once it is opened, in the order given.
    #[serde(default, deserialize_with = "lenient_facts")]
    pub facts: Vec<Fact>,
}

/// One line an opened row shows: a label, what it says, and how it is
/// doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub label: String,
    #[serde(default)]
    pub text: Option<String>,
    /// One of the four a row's state may be.
    #[serde(default)]
    pub state: Option<String>,
}

/// How many facts a row keeps.
const FACTS: usize = 8;

/// A row's facts, each one that is a fact kept and the rest dropped, so a
/// bad fact costs itself and not its row.
fn lenient_facts<'de, D>(deserializer: D) -> Result<Vec<Fact>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_array()
        .map(|facts| {
            facts
                .iter()
                .filter_map(|fact| serde_json::from_value::<Fact>(fact.clone()).ok())
                .filter(|fact| !fact.label.is_empty())
                .filter(|fact| {
                    fact.state
                        .as_deref()
                        .is_none_or(|state| STATES.contains(&state))
                })
                .map(|fact| Fact {
                    text: fact.text.filter(|text| !text.is_empty()),
                    ..fact
                })
                .take(FACTS)
                .collect()
        })
        .unwrap_or_default())
}

/// A section's rows for one project, as told to the window. Empty rows,
/// no actions and no detail is the section gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SectionEvent {
    pub source: String,
    pub plugin: String,
    pub section: String,
    pub title: String,
    /// A short line beside the title, the branch and its standing say.
    pub detail: Option<String>,
    pub project: String,
    /// The token of the session the rows are for, or None for rows that
    /// are the whole project's.
    pub session: Option<String>,
    pub rows: Vec<Row>,
    pub actions: Vec<Action>,
    /// Whether the section starts folded where it is drawn as a group
    /// inside its plugin's fold.
    pub folded: bool,
    /// Where the section stands among the ones the greeting declared,
    /// `u32::MAX` for one the greeting does not name. A `u32`, so the
    /// window reads the number exactly.
    pub order: u32,
}

/// A plugin's page for one project, as told to the window. No html and
/// not open is the page gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ViewEvent {
    pub source: String,
    pub plugin: String,
    pub project: String,
    /// "wide" or "full", the room the manifest's view asks for.
    pub width: String,
    pub html: String,
    /// Whether the window shows the page now.
    pub open: bool,
}

/// A message from a plugin to its page, which is of use while the page is
/// open and is kept nowhere.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ViewData {
    pub source: String,
    pub plugin: String,
    pub project: String,
    pub data: serde_json::Value,
}

/// A plugin's mark on one session's row, as told to the window. No icon
/// is the mark gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarkEvent {
    pub source: String,
    pub plugin: String,
    pub project: String,
    /// The token of the session the mark is on.
    pub session: String,
    /// One of [`ICONS`].
    pub icon: Option<String>,
    pub count: Option<u32>,
    /// One of the four a row's state may be.
    pub state: Option<String>,
    /// What the mark stands for, in words.
    pub label: Option<String>,
    /// A word or two drawn after the icon in place of the count.
    pub word: Option<String>,
}

/// The icons a mark may carry. The window draws each; a plugin naming
/// another gets the last, a plain dot.
pub const ICONS: [&str; 7] = [
    "pull-request",
    "branch",
    "issue",
    "check",
    "comment",
    "watch",
    "dot",
];

/// The most a mark's word may hold, in characters.
const WORD_MOST: usize = 16;

/// A web address a plugin opens in the user's browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenUrl {
    pub source: String,
    pub plugin: String,
    pub project: String,
    pub url: String,
}

/// A plugin's ask to start a session, as told to the window. The request
/// is what the start names it by, so the session is known to be the
/// plugin's from its first line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartAsk {
    /// The one-use id for delivery to an integrated session.
    pub message: String,
    pub source: String,
    pub plugin: String,
    pub project: String,
    pub request: String,
    pub prompt: String,
    /// The name the plugin asks for, on one line and cut to `NAME_MOST`.
    pub name: Option<String>,
    /// Whether it asks for a worktree of the session's own.
    pub worktree: bool,
    /// What the session is for, where the window keeps a pick of its own:
    /// `review` is the one purpose known.
    pub purpose: Option<String>,
    /// The title of the agent the plugin suggests the session start as, on
    /// one line. The user picks; the window reads an unknown title as none.
    pub agent: Option<String>,
}

/// A line a plugin sends to a session it started, as told to the window,
/// which says what came of it with [`Plugins::sent`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SendAsk {
    /// The one-use id for delivery to an integrated session.
    pub message: String,
    pub source: String,
    pub plugin: String,
    pub project: String,
    pub request: String,
    /// The request of the plugin's start the session is, which the window
    /// names on each run of it from then on.
    pub started: String,
    /// The agent's id of the session, as the plugin names it.
    pub session: String,
    pub text: String,
}

/// What came of a plugin's line to a session, as the window says and the
/// plugin hears it.
pub const SENT: [&str; 3] = ["delivered", "gone", "refused"];

/// A line a plugin tells a session it heard from, unasked, as told to the
/// window, which says what came of it with [`Plugins::told`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TellAsk {
    /// The one-use id for delivery to an integrated session.
    pub message: String,
    pub source: String,
    pub plugin: String,
    /// The project the session was heard in.
    pub project: String,
    pub request: String,
    /// The agent's id of the session, as the plugin names it.
    pub session: String,
    pub text: String,
}

/// A plugin that tells sessions heard from one just now, as told to the
/// window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeardEvent {
    pub source: String,
    pub plugin: String,
    /// The project the session was heard in.
    pub project: String,
    /// The agent's id of the session.
    pub session: String,
}

/// What came of a plugin's tell, as the window says and the plugin hears
/// it. `held` is not the last word: a later one says `delivered` or
/// `dropped`.
pub const TOLD: [&str; 6] = ["delivered", "held", "dropped", "away", "gone", "refused"];

/// A plugin's notification that names no session, for the window to
/// show as the plugin's. A click on it opens the plugin's page, which is
/// handed the target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notified {
    pub source: String,
    pub plugin: String,
    pub project: String,
    pub text: String,
    pub target: Option<String>,
}

/// What a plugin said went wrong with an action or a palette command, for
/// the window to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub source: String,
    pub plugin: String,
    pub text: String,
    /// The label of the palette command the notice is about, which the
    /// window says where the user is looking, since the palette has closed
    /// by then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

/// One command a plugin puts in the command palette: the id its manifest
/// declares, and the label the user reads and types.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PaletteCommand {
    pub id: String,
    pub label: String,
}

/// A plugin's commands for the palette in one project, as told to the
/// window. No commands is the plugin's commands gone from that project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PaletteEvent {
    pub source: String,
    pub plugin: String,
    pub project: String,
    pub commands: Vec<PaletteCommand>,
}

/// How many commands one plugin may put in the palette.
pub const PALETTE_MOST: usize = 8;

/// How long a palette command's label may be, in characters.
pub const LABEL_MOST: usize = 60;

/// How long a picked palette command waits for the plugin's result before
/// the user is told it did not answer.
const PICK_WAIT: Duration = Duration::from_secs(10);

/// What every pick's id starts with, which no tool call's does: a result
/// under such an id is a pick's and is never written for the tool server,
/// even once the pick is over.
const PICK_ID: &str = "pick-";

/// The states a row may be in.
const STATES: [&str; 4] = ["ok", "busy", "waiting", "failed"];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSource {
    id: String,
    kind: String,
    location: String,
    reference: Option<String>,
    #[serde(default)]
    enabled: Vec<String>,
    /// The commit each plugin's build last ran at, by plugin name, so a
    /// plugin is built once per commit of its source.
    #[serde(default)]
    built: HashMap<String, String>,
    /// The plugins the user turned on while their manifest declared
    /// `tells`, by name. One that comes to declare it later is turned off
    /// until the user turns it on again.
    #[serde(default)]
    tells: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default, deserialize_with = "newer_keys::list")]
    sources: Vec<StoredSource>,
}

struct Running {
    child: Child,
    /// Which start of a plugin this process is. A reader that gets to the
    /// end of its process late can find the next one under the same key,
    /// and this is how it tells the two apart.
    launch: u64,
    stdin: Arc<Mutex<ChildStdin>>,
    state: State,
    detail: Option<String>,
    hello: Option<Hello>,
    /// How many starts in a row went wrong, for the pause before the next.
    failures: u32,
    /// The last lines the plugin wrote to its error output, for the row
    /// to say why it went.
    complaints: Arc<Mutex<VecDeque<String>>>,
    /// Disconnects once the error output has been read to its end.
    complained: std::sync::mpsc::Receiver<()>,
    /// The beginnings of the commands its manifest listens for.
    commands: Vec<String>,
    /// The ids of the palette commands its manifest declares.
    palette: Vec<String>,
    /// Whether its manifest declares `tells`, which the user allowed.
    tells: bool,
}

/// How many lines of a plugin's error output are kept for its row.
const COMPLAINTS: usize = 5;

/// How long a plugin that has gone is given for the last of its error
/// output to be read: the process is reaped by then, so the pipe ends
/// unless something the plugin started still holds it.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// How many starts in a row may go wrong before the plugin is left alone:
/// one that dies before it greets is broken, not unlucky, and is not
/// started every half minute until the app closes.
const TRIES: u32 = 5;

/// The pause before a plugin that stopped is started again, doubled for
/// each start in a row that went wrong, up to six times.
const RESTART_PAUSE: Duration = Duration::from_millis(500);

/// Ends a process that was replaced while still going, after the time stop
/// gives one, and collects it.
fn reap(mut child: Child) {
    std::thread::spawn(move || {
        for _ in 0..20 {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = child.wait();
    });
}

/// Numbers every start of a plugin's process, for [`Running::launch`].
static LAUNCHES: AtomicU64 = AtomicU64::new(0);

type Key = (String, String);

/// How long after the user acts its plugin may answer: open a web address,
/// ask to start a session, or send a line to one it started.
const OPEN_WINDOW: Duration = Duration::from_secs(30);

/// The most a plugin's prompt for a session may hold, in bytes.
const PROMPT_MOST: usize = 8 * 1024;

/// The most a plugin's line to a session may hold, in bytes.
const LINE_MOST: usize = 4 * 1024;

/// The most a plugin's name for a session may hold, in characters.
const NAME_MOST: usize = 60;

/// The most a plugin's own ref for a session may hold, in bytes.
const REF_MOST: usize = 256;

/// What a plugin's start may say the session is for.
const PURPOSES: [&str; 1] = ["review"];

/// The most a plugin's target for its page may hold, in bytes.
const TARGET_MOST: usize = 256;

/// The most notifications a plugin may give that name no session, in any
/// span of `NOTIFY_SPAN`. One over it is dropped.
const NOTIFY_MOST: usize = 3;

/// The span `NOTIFY_MOST` counts over.
const NOTIFY_SPAN: Duration = Duration::from_secs(60);

/// Whether a character shows nothing of its own or changes how others
/// show: a control (Cc), a format character (Cf), a line or paragraph
/// separator (Zl, Zp), or a default-ignorable code point. These are the
/// characters the window treats as unseen.
fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(
            c as u32,
            0x00AD
                | 0x034F
                | 0x0600..=0x0605
                | 0x061C
                | 0x06DD
                | 0x070F
                | 0x0890..=0x0891
                | 0x08E2
                | 0x115F..=0x1160
                | 0x17B4..=0x17B5
                | 0x180B..=0x180F
                | 0x200B..=0x200F
                | 0x2028..=0x202E
                | 0x2060..=0x206F
                | 0x3164
                | 0xFE00..=0xFE0F
                | 0xFEFF
                | 0xFFA0
                | 0xFFF0..=0xFFFB
                | 0x110BD
                | 0x110CD
                | 0x13430..=0x1343F
                | 0x1BCA0..=0x1BCA3
                | 0x1D173..=0x1D17A
                | 0xE0000..=0xE0FFF
        )
}

/// The most starts a plugin is kept owning: the ones whose sessions last
/// ran, so the record stays small however many it asks for.
const OWNED_MOST: usize = 300;

/// The most agent's ids one start is kept owning: the ones its session
/// last ran under.
const IDS_MOST: usize = 32;

/// The most the record of plugins' sessions may hold on disk, in bytes. A
/// record over it is read as none.
const OWNED_BYTES: u64 = 1024 * 1024;

/// How long a plugin's line waits for the window to say what came of it,
/// which a window loaded afresh meanwhile never does.
const SENDING_MOST: Duration = Duration::from_secs(60);

/// What a manifest's `tells` may say: `heard`, the sessions the plugin
/// heard from.
const TELLS: [&str; 1] = ["heard"];

/// The most a manifest's `tells_why` may hold, in characters.
const TELLS_WHY_MOST: usize = 80;

/// The most sessions a plugin is kept having heard from: the ones it heard
/// from last.
const HEARD_MOST: usize = 300;

/// The most the record of the sessions plugins heard from may hold on
/// disk, in bytes. A record over it is read as none.
const HEARD_BYTES: u64 = 1024 * 1024;

/// Where the sessions plugins heard from are kept, beside the sources.
const HEARD_FILE: &str = "heard.json";

/// The most lines a plugin may tell one session in any `TELL_SPAN`.
const TELL_MOST: usize = 12;

/// The span `TELL_MOST` counts over.
const TELL_SPAN: Duration = Duration::from_secs(60 * 60);

/// The least time between two lines a plugin tells one session.
const TELL_GAP: Duration = Duration::from_secs(10);

/// How long a line the window holds for a busy terminal waits for its last
/// word.
const HELD_MOST: Duration = Duration::from_secs(60 * 60);

/// The most an id a plugin gives its tell may hold, in bytes.
const TELL_ID_MOST: usize = 128;

/// A session a plugin heard from: it was told a command the session ran,
/// the session called one of its tools, or the user ran one of its actions
/// on the session's section. The agent's id, the project it was heard in,
/// and when, in milliseconds since the epoch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Heard {
    id: String,
    project: String,
    at: u64,
}

/// One plugin's sessions heard from, as kept on disk.
#[derive(Debug, Serialize, Deserialize)]
struct HeardRecord {
    plugin: Key,
    sessions: Vec<Heard>,
}

/// A plugin's tell on its way to a session, until the window says what
/// came of it: the plugin, the id it gave, the session it named, when it
/// went or was last held, and whether the window holds it.
struct Telling {
    plugin: Key,
    id: String,
    session: String,
    sent: Instant,
    held: bool,
}

/// The core assigns the integrated message id. The outcome and
/// message travel independently, so settling the request can precede
/// delivery. Keep a bounded, short-lived record separate from outcomes.
struct Delivery {
    message: String,
    plugin: String,
    project: String,
    target: Target,
    text: String,
    at: Instant,
}

enum Target {
    Started(String),
    Heard(String),
}

struct Destination(Option<crate::events::PluginOrigin>);

/// The ways a plugin may answer something the user did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reply {
    Open,
    Start,
    Send,
}

/// Something the user did that went to a plugin: an action, or a message
/// from its page that came of a click or a key. For `OPEN_WINDOW` after it
/// was sent its plugin may answer it once in each way: open one web
/// address, ask to start one session, send one line to a session it
/// started.
struct Act {
    origin: Option<crate::events::PluginOrigin>,
    plugin: Key,
    sent: Instant,
    spent: Vec<Reply>,
}

impl Act {
    fn new(plugin: Key) -> Self {
        let sent = Instant::now();
        Self {
            origin: crate::caller::connection().map(|connection| crate::events::PluginOrigin {
                connection,
                client: crate::caller::current().unwrap_or_default().client,
                until: sent + OPEN_WINDOW,
            }),
            plugin,
            sent,
            spent: Vec::new(),
        }
    }

    /// Whether `plugin` may answer this act so at `now`: it went to that
    /// plugin less than `OPEN_WINDOW` ago, and the plugin has not answered
    /// it so yet.
    fn may(&self, plugin: &Key, reply: Reply, now: Instant) -> bool {
        &self.plugin == plugin
            && now.duration_since(self.sent) < OPEN_WINDOW
            && !self.spent.contains(&reply)
    }
}

/// A session a plugin asked to start: the plugin, the project, the plugin's
/// own ref for it, the agent's ids it has run under since the user allowed
/// it, none before, and when it last ran, in milliseconds since the epoch.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Owned {
    plugin: Key,
    project: String,
    reference: Option<String>,
    ids: Vec<String>,
    at: u64,
}

/// A plugin's line on its way to a session, until the window says what
/// came of it or `SENDING_MOST` has gone: the plugin, the act it answered,
/// the session it named, and when it went.
struct Sending {
    plugin: Key,
    answers: String,
    session: String,
    sent: Instant,
}

/// Now, in milliseconds since the epoch, for [`Owned::at`].
fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// An agent's pty as the runtime follows it: the session it runs, known at
/// the spawn or found afterwards, the token the workbench gave it, the
/// project it belongs to, the folder it runs in, what its row reads as, and
/// the agent's ids of the session that started it and the one it goes on
/// from.
struct Pty {
    session: Option<String>,
    token: Option<String>,
    project: String,
    cwd: String,
    name: Option<String>,
    starter: Option<String>,
    continues: Option<String>,
    /// Whether the app made `cwd` as a worktree for this session.
    worktree: bool,
    /// The branch that worktree was made on, when the app knows it.
    branch: Option<String>,
    /// The start of a plugin's that this session is, by its request.
    by: Option<String>,
}

/// A session as it starts, for [`Plugins::session_started`].
pub struct Started<'a> {
    /// The agent's id for the session, None for an agent that mints its
    /// own and says it later.
    pub session: Option<&'a str>,
    /// What the session's tools name it by.
    pub token: Option<&'a str>,
    /// The project the session belongs to.
    pub project: &'a str,
    /// The folder it runs in: a worktree under the project, or the project.
    pub cwd: &'a str,
    /// What the session's row reads as in the window, None while nothing
    /// names it.
    pub name: Option<&'a str>,
    /// The agent's id of the session that started this one, if one did.
    pub starter: Option<&'a str>,
    /// The agent's id of the session this one goes on from the notes of,
    /// if it goes on from one.
    pub continues: Option<&'a str>,
    /// Whether `cwd` is a worktree the app made for this session, and not
    /// one it merely runs in.
    pub worktree: bool,
    /// The branch that worktree was made on, when the app knows it.
    pub branch: Option<&'a str>,
    /// The request of the plugin's start the user allowed, for a session a
    /// plugin asked for, on every run of it.
    pub by: Option<&'a str>,
}

/// What the window says of a session after its start, for
/// [`Plugins::session_told`].
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionNews {
    /// The agent's id for the session.
    pub id: String,
    /// What its row reads as, None while nothing names it.
    #[serde(default)]
    pub name: Option<String>,
    /// The agent's id, as it is now, of the session that started this one,
    /// None to leave what was said before.
    #[serde(default)]
    pub starter: Option<String>,
    /// The agent's id of the session this one goes on from the notes of,
    /// None to leave what was said before.
    #[serde(default)]
    pub continues: Option<String>,
    /// Where it ran, for a session that has ended.
    #[serde(default)]
    pub ended: Option<EndedIn>,
}

/// Where a session that has ended ran.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndedIn {
    pub cwd: String,
    /// Whether `cwd` is a worktree the window had made for the session.
    #[serde(default)]
    pub made_worktree: bool,
}

/// The most characters of a session's name a plugin is told.
const SESSION_NAME_MOST: usize = 200;

/// A session's name as plugins are told it: trimmed and bounded, None for
/// one with nothing in it.
fn name_told(name: Option<&str>) -> Option<String> {
    let name = name.map(str::trim).filter(|name| !name.is_empty())?;
    Some(name.chars().take(SESSION_NAME_MOST).collect())
}

/// An agent's id the window gave with a session, None for one left empty
/// or that is the session's own.
fn other_session(id: Option<&str>, own: Option<&str>) -> Option<String> {
    id.filter(|id| !id.trim().is_empty() && Some(*id) != own)
        .map(str::to_string)
}

/// A shell command a session ran, for [`Plugins::command_ran`].
pub struct Ran<'a> {
    /// The pty or integrated run it ran in, where the source knows it.
    pub pty: Option<&'a str>,
    /// The agent's id for the session, where the source knows it and not
    /// the pty.
    pub session: Option<&'a str>,
    /// The agent's id for the tool call, which tells one command heard
    /// twice from two commands.
    pub call: &'a str,
    pub command: &'a str,
    /// The folder it ran in, where the source says.
    pub cwd: Option<&'a str>,
    pub ok: bool,
    pub output: &'a str,
    /// Whether the source cut the output short already.
    pub truncated: bool,
}

/// A source, a plugin, a section of that plugin, the project the rows are
/// for, and the agent's id of the session they are for, empty for rows of
/// the whole project: what one set of rows is kept under.
type SectionKey = (String, String, String, String, String);

/// A source, a plugin, the project, and the agent's id of the session a
/// mark is on.
type MarkKey = (String, String, String, String);

/// A source, a plugin, and the project a page is for: what one page is
/// kept under.
type ViewKey = (String, String, String);

struct Inner {
    home: PathBuf,
    root: PathBuf,
    sink: Arc<dyn Sink>,
    /// The sources the app offers out of the box.
    known: Vec<KnownSource>,
    stored: Mutex<Stored>,
    running: Mutex<HashMap<Key, Running>>,
    /// Newer commits found by a check, by source id.
    newer: Mutex<HashMap<String, String>>,
    /// The rows each section last sent, so what a plugin leaves behind can
    /// be taken off the tree when it goes.
    sections: Mutex<HashMap<SectionKey, SectionEvent>>,
    /// The page each plugin last sent for a project, so what a plugin
    /// leaves in the viewer can be taken out of it when it goes.
    views: Mutex<HashMap<ViewKey, ViewEvent>>,
    /// The palette commands each plugin last sent for a project, so what a
    /// plugin leaves in the palette can be taken out of it when it goes.
    palettes: Mutex<HashMap<ViewKey, PaletteEvent>>,
    /// The palette commands picked and waiting for the plugin's result, by
    /// id: the plugin and the command's label, until the result comes, the
    /// plugin goes or `pick_wait` is over. A pick's entries in `pending`
    /// and `acts` are added and taken away under this lock.
    picks: Mutex<HashMap<String, (Key, String)>>,
    /// How long a pick waits for its result: `PICK_WAIT`, or less in a
    /// test.
    pick_wait: Duration,
    /// The first pause before a restart: `RESTART_PAUSE`, or less in a
    /// test.
    restart_pause: Duration,
    /// The actions waiting for an answer, by the plugin they went to, which
    /// tells an action's result from a tool call's, until it comes or the
    /// plugin goes.
    pending: Mutex<HashMap<String, Key>>,
    /// What the user did that went to a plugin, by its id, for
    /// `OPEN_WINDOW` or until the plugin goes.
    acts: Mutex<HashMap<String, Act>>,
    /// The sessions plugins asked to start, by request: on disk once a
    /// session runs under one, until the plugin's source is removed or
    /// added afresh, the window says its start began none or its row was
    /// closed for good, or the plugin has `OWNED_MOST` newer that began
    /// one.
    owned: Mutex<HashMap<String, Owned>>,
    /// The lines plugins sent to sessions, by request, until the window
    /// says what came of each.
    sending: Mutex<HashMap<String, Sending>>,
    /// The sessions each plugin that declares `tells` heard from, on disk,
    /// until its source is removed or added afresh.
    heard_from: Mutex<HashMap<Key, Vec<Heard>>>,
    /// The lines plugins told sessions, by request, until the window says
    /// the last of what came of each.
    telling: Mutex<HashMap<String, Telling>>,
    deliveries: Mutex<VecDeque<Delivery>>,
    /// When each plugin told each session a line, the ones within
    /// `TELL_SPAN`, by plugin and the agent's id.
    told_at: Mutex<HashMap<(Key, String), VecDeque<Instant>>>,
    /// The mark each plugin last put on a session's row.
    marks: Mutex<HashMap<MarkKey, MarkEvent>>,
    /// Where the build of a plugin with no process has got to: building,
    /// or the build that failed. What a row says until a process is there.
    building: Mutex<HashMap<Key, (State, Option<String>)>>,
    /// Held for the whole of a start, from the look at what is running or
    /// building to the claim on the build or the process, so two starts
    /// of one plugin, a restart after a crash and the user's own, cannot
    /// both find nothing there and both go ahead.
    starting: Mutex<()>,
    /// Held for the whole of a publish, from the look at what is running
    /// to the files written and the news told, so two at once, the
    /// greetings of two plugins above all, cannot both find the hooks'
    /// file behind and both say so, nor leave the older look in place.
    publishing: Mutex<()>,
    /// The projects open on this machine, as the window last said.
    projects: Mutex<Vec<String>>,
    /// The agents' ptys, by pty id, so a session that ends is named by the
    /// session it ran. A shell has no entry.
    ptys: Mutex<HashMap<String, Pty>>,
    /// Held while a session's line is made and sent, so plugins hear a
    /// session's lines in the order its state changed. Nothing that reads
    /// what a plugin says takes it.
    lining: Mutex<()>,
    /// The session and call of the commands plugins were told of last.
    told: Mutex<VecDeque<(String, String)>>,
    /// When each plugin last gave notifications that name no session, the
    /// ones within `NOTIFY_SPAN`.
    notifying: Mutex<HashMap<Key, VecDeque<Instant>>>,
}

/// The sources and their processes. Shared with the threads that read a
/// process's output, which outlive any one call.
#[derive(Clone)]
pub struct Plugins {
    inner: Arc<Inner>,
}

pub(crate) fn source_id(location: &str) -> String {
    let digest = crc32(location.as_bytes());
    let stem = location
        .trim_end_matches('/')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("source")
        .trim_end_matches(".git");
    let stem: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    format!(
        "{}-{digest:08x}",
        if stem.is_empty() { "source" } else { &stem }
    )
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// A plugin's name: what the manifest calls it, and what its tools are
/// prefixed with, so it is a plain identifier.
pub(crate) fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && name.len() <= 40
}

/// A ref names a branch or a tag: letters, digits and the few marks a
/// name holds, so it is never read as an option.
fn plain_reference(reference: &str) -> bool {
    !reference.is_empty()
        && !reference.starts_with('-')
        && reference
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
}

/// Reads and checks a source's manifest: every path under the source,
/// every runtime and every build's program on the login shell's PATH,
/// every name a plain identifier.
pub fn read_manifest(
    source: &Path,
    vars: &HashMap<String, String>,
) -> Result<Vec<Declared>, String> {
    let path = source.join(MANIFEST);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("no {MANIFEST} at the source's root"))?;
    let document = text.parse::<toml_edit::DocumentMut>().map_err(|e| {
        format!(
            "manifest invalid: {}",
            e.to_string().lines().next().unwrap_or("")
        )
    })?;
    let entries = document
        .get("plugin")
        .and_then(|item| item.as_array_of_tables())
        .ok_or("manifest has no [[plugin]] entries")?;
    let mut declared = Vec::new();
    for (index, table) in entries.iter().enumerate() {
        let at = index + 1;
        let string = |key: &str| -> Result<String, String> {
            table
                .get(key)
                .and_then(|item| item.as_str())
                .map(str::to_string)
                .ok_or_else(|| format!("plugin {at}: {key} is missing or not a string"))
        };
        let strings = |key: &str| -> Result<Vec<String>, String> {
            match table.get(key) {
                None => Ok(Vec::new()),
                Some(item) => item
                    .as_array()
                    .map(|array| {
                        array
                            .iter()
                            .map(|value| {
                                value.as_str().map(str::to_string).ok_or_else(|| {
                                    format!(
                                        "plugin {at}: {key} holds something that is not a string"
                                    )
                                })
                            })
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .ok_or_else(|| format!("plugin {at}: {key} is not a list"))?,
            }
        };
        let name = string("name")?;
        if !valid_name(&name) {
            return Err(format!(
                "plugin {at}: the name {name:?} must be lowercase letters, digits, - and _"
            ));
        }
        if declared.iter().any(|d: &Declared| d.name == name) {
            return Err(format!("plugin {at}: the name {name:?} is used twice"));
        }
        let relative = string("path")?;
        let relative_path = Path::new(&relative);
        if relative_path.is_absolute()
            || relative_path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(format!(
                "plugin {name}: the path must stay under the source"
            ));
        }
        let dir = source.join(relative_path);
        if !dir.is_dir() {
            return Err(format!("plugin {name}: no directory at {relative}"));
        }
        let run = strings("run")?;
        let Some(program) = run.first() else {
            return Err(format!("plugin {name}: run names no program"));
        };
        if !Path::new(program).is_absolute() && crate::env::find_on_path(vars, program).is_none() {
            return Err(format!(
                "plugin {name}: needs {program}, which is not on the PATH"
            ));
        }
        let build = strings("build")?;
        if let Some(program) = build.first() {
            if !Path::new(program).is_absolute()
                && crate::env::find_on_path(vars, program).is_none()
            {
                return Err(format!(
                    "plugin {name}: the build needs {program}, which is not on the PATH"
                ));
            }
        }
        // A plugin that declares a build is not asked for its script here:
        // the build is what writes it, and it runs before the process does.
        if run.len() > 1 && build.is_empty() {
            let script = &run[1];
            let script_path = Path::new(script);
            if !script.starts_with('-')
                && !script_path.is_absolute()
                && !dir.join(script_path).exists()
            {
                return Err(format!("plugin {name}: {script} is not in its directory"));
            }
        }
        let tools = strings("tools")?;
        for tool in &tools {
            if !valid_name(tool) {
                return Err(format!(
                    "plugin {name}: the tool {tool:?} must be a plain identifier"
                ));
            }
        }
        let view = table
            .get("view")
            .and_then(|item| item.as_str())
            .map(str::to_string);
        if let Some(view) = &view {
            if view != "wide" && view != "full" {
                return Err(format!("plugin {name}: view must be wide or full"));
            }
        }
        let mut commands = Vec::new();
        for command in strings("commands")? {
            let words = command.split_whitespace().collect::<Vec<_>>().join(" ");
            if words.is_empty()
                || words.len() > COMMAND_BEGINNING
                || words.chars().any(char::is_control)
            {
                return Err(format!(
                    "plugin {name}: the command {command:?} must be words of at most {COMMAND_BEGINNING} characters"
                ));
            }
            if !commands.contains(&words) {
                commands.push(words);
            }
        }
        if commands.len() > COMMAND_BEGINNINGS {
            return Err(format!(
                "plugin {name}: at most {COMMAND_BEGINNINGS} commands are listened for"
            ));
        }
        let mut palette: Vec<String> = Vec::new();
        for id in strings("palette")? {
            if !valid_name(&id) {
                return Err(format!(
                    "plugin {name}: the palette command {id:?} must be a plain identifier"
                ));
            }
            if palette.contains(&id) {
                return Err(format!(
                    "plugin {name}: the palette command {id:?} is named twice"
                ));
            }
            palette.push(id);
        }
        if palette.len() > PALETTE_MOST {
            return Err(format!(
                "plugin {name}: at most {PALETTE_MOST} palette commands are declared"
            ));
        }
        let tells = table
            .get("tells")
            .map(|item| {
                item.as_str()
                    .filter(|tells| TELLS.contains(tells))
                    .map(str::to_string)
                    .ok_or_else(|| format!("plugin {name}: tells must be heard"))
            })
            .transpose()?;
        let tells_why = table
            .get("tells_why")
            .map(|item| {
                item.as_str()
                    .map(str::trim)
                    .filter(|why| {
                        !why.is_empty()
                            && why.chars().count() <= TELLS_WHY_MOST
                            && !why.chars().any(unseen)
                    })
                    .map(str::to_string)
                    .ok_or_else(|| {
                        format!(
                            "plugin {name}: tells_why must be one line of at most {TELLS_WHY_MOST} characters"
                        )
                    })
            })
            .transpose()?;
        if tells_why.is_some() && tells.is_none() {
            return Err(format!("plugin {name}: tells_why needs tells"));
        }
        declared.push(Declared {
            name,
            path: relative,
            description: string("description").unwrap_or_default(),
            version: string("version").unwrap_or_else(|_| "0.0.0".to_string()),
            run,
            build,
            tools,
            sections: strings("sections")?,
            view,
            commands,
            palette,
            tells,
            tells_why,
        });
    }
    if declared.is_empty() {
        return Err("manifest names no plugins".to_string());
    }
    Ok(declared)
}

/// Every git call the plugins make. What the caller passes is arguments
/// alone.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = crate::git::command(dir)
        .args(args)
        .output()
        .map_err(|e| format!("could not run git: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(stderr
            .lines()
            .last()
            .unwrap_or("git failed")
            .trim()
            .to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The commit a revision names. `--end-of-options` keeps the revision a
/// revision, and `--verify` has git print the one object name and nothing
/// else.
fn commit_at(dir: &Path, revision: &str) -> Result<String, String> {
    git(
        dir,
        &["rev-parse", "--verify", "--end-of-options", revision],
    )
}

/// What a location is: a directory here, or a repository to clone.
fn kind_of(location: &str) -> &'static str {
    if Path::new(location).is_dir() {
        "dir"
    } else {
        "git"
    }
}

/// A source the app offers and nothing has been fetched for: the
/// repository and ref the list gives, and its plugins as the list names
/// them, every one of them off.
fn offered(source: &KnownSource) -> SourceInfo {
    SourceInfo {
        id: crate::known::stored_id(&source.id),
        kind: "git".to_string(),
        location: source.repository.clone(),
        reference: source.reference.clone(),
        commit: None,
        newer: None,
        error: None,
        known: true,
        plugins: source
            .plugins
            .iter()
            .map(|plugin| PluginInfo {
                declared: Declared::listed(&plugin.name, &plugin.description),
                enabled: false,
                tells_allowed: false,
                state: State::Off,
                detail: None,
                hello: None,
            })
            .collect(),
    }
}

/// An address with what does not tell repositories apart taken off: case,
/// a trailing slash and a trailing `.git`.
fn same_address(address: &str) -> String {
    let trimmed = address.trim().trim_end_matches('/');
    trimmed
        .strip_suffix(".git")
        .unwrap_or(trimmed)
        .to_lowercase()
}

/// Carries a fetched known source that was stored under one of its former
/// addresses to the current one: the checkout's remote first, then the
/// stored location. The source keeps its id, so its enabled plugins and
/// remembered builds stay with it. A step that fails leaves the source
/// on the address it had, and the next start tries again.
fn move_to_current_addresses(root: &Path, stored: &mut Stored, known: &[KnownSource]) {
    for at in 0..stored.sources.len() {
        let source = &stored.sources[at];
        if source.kind != "git" {
            continue;
        }
        let Some(listed) =
            crate::known::suffix(&source.id).and_then(|name| known.iter().find(|k| k.id == name))
        else {
            continue;
        };
        let here = same_address(&source.location);
        if here == same_address(&listed.repository)
            || !listed.former.iter().any(|f| same_address(f) == here)
        {
            continue;
        }
        let checkout = root.join(&source.id).join("repo");
        let Ok(remote) = git(&checkout, &["remote", "get-url", "origin"]) else {
            continue;
        };
        let set = |url: &str| git(&checkout, &["remote", "set-url", "origin", "--", url]);
        if set(&listed.repository).is_err() {
            continue;
        }
        let before = std::mem::replace(&mut stored.sources[at].location, listed.repository.clone());
        if write_state(root, stored).is_err() {
            stored.sources[at].location = before;
            let _ = set(&remote);
        }
    }
}

fn write_state(root: &Path, stored: &Stored) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| format!("could not create {root:?}: {e}"))?;
    let path = root.join("state.json");
    let text = newer_keys::kept(&path, &[&[], &["sources", "#id"]], stored)
        .and_then(|kept| serde_json::to_string_pretty(&kept))
        .map_err(|e| e.to_string())?;
    crate::hook::write_whole(&path, &text)
}

/// Where the sessions plugins started are kept, beside the sources.
const OWNED_FILE: &str = "owned.json";

/// Keeps the sessions plugins started, the ones that have run under an id:
/// a start with none has nothing a send could name after a restart.
fn write_owned(root: &Path, owned: &HashMap<String, Owned>) {
    let kept: HashMap<&String, &Owned> = owned
        .iter()
        .filter(|(_, owned)| !owned.ids.is_empty())
        .collect();
    let Ok(text) = serde_json::to_string(&kept) else {
        return;
    };
    // Non-fatal: the plugins own the sessions until the app quits.
    if std::fs::create_dir_all(root).is_ok() {
        let _ = std::fs::write(root.join(OWNED_FILE), text);
    }
}

/// Leaves room for `keep` among a plugin's `OWNED_MOST` starts: of its
/// others, the ones that ran longest ago go. Whether any went.
fn make_room(owned: &mut HashMap<String, Owned>, plugin: &Key, keep: &str) -> bool {
    let mut others: Vec<(u64, String)> = owned
        .iter()
        .filter(|(request, owned)| &owned.plugin == plugin && request.as_str() != keep)
        .map(|(request, owned)| (owned.at, request.clone()))
        .collect();
    if others.len() < OWNED_MOST {
        return false;
    }
    others.sort();
    for (_, old) in &others[..others.len() + 1 - OWNED_MOST] {
        owned.remove(old);
    }
    true
}

/// Keeps the last `IDS_MOST` of a start's ids.
fn keep_last(ids: &mut Vec<String>) {
    let over = ids.len().saturating_sub(IDS_MOST);
    ids.drain(..over);
}

/// The sessions plugins started, as kept, of the sources still installed:
/// each plugin's `OWNED_MOST` that ran last, each with its last `IDS_MOST`
/// ids. A start whose ref is over `REF_MOST` or whose project is not a
/// full path is left out. A record that does not read, or holds more than
/// `OWNED_BYTES`, is none.
fn read_owned(root: &Path, stored: &Stored) -> HashMap<String, Owned> {
    use std::io::Read;
    let mut text = String::new();
    let size = std::fs::File::open(root.join(OWNED_FILE))
        .and_then(|file| file.take(OWNED_BYTES + 1).read_to_string(&mut text));
    let mut read: HashMap<String, Owned> = match size {
        Ok(size) if size as u64 <= OWNED_BYTES => serde_json::from_str(&text).unwrap_or_default(),
        _ => HashMap::new(),
    };
    read.retain(|_, owned| {
        !owned.ids.is_empty()
            && owned
                .reference
                .as_ref()
                .is_none_or(|reference| reference.len() <= REF_MOST)
            && Path::new(&owned.project).is_absolute()
            && stored
                .sources
                .iter()
                .any(|source| source.id == owned.plugin.0)
    });
    let mut by_plugin: HashMap<Key, Vec<(u64, String)>> = HashMap::new();
    for (request, owned) in &mut read {
        keep_last(&mut owned.ids);
        by_plugin
            .entry(owned.plugin.clone())
            .or_default()
            .push((owned.at, request.clone()));
    }
    for mut its in by_plugin.into_values() {
        if its.len() > OWNED_MOST {
            its.sort();
            for (_, old) in &its[..its.len() - OWNED_MOST] {
                read.remove(old);
            }
        }
    }
    read
}

/// Keeps the sessions plugins heard from.
fn write_heard(root: &Path, heard: &HashMap<Key, Vec<Heard>>) {
    let kept: Vec<HeardRecord> = heard
        .iter()
        .filter(|(_, sessions)| !sessions.is_empty())
        .map(|(plugin, sessions)| HeardRecord {
            plugin: plugin.clone(),
            sessions: sessions.clone(),
        })
        .collect();
    let Ok(text) = serde_json::to_string(&kept) else {
        return;
    };
    // Non-fatal: the plugins may tell the sessions until the app quits.
    if std::fs::create_dir_all(root).is_ok() {
        let _ = std::fs::write(root.join(HEARD_FILE), text);
    }
}

/// Keeps the `HEARD_MOST` a plugin heard from last.
fn keep_heard(sessions: &mut Vec<Heard>) {
    if sessions.len() > HEARD_MOST {
        sessions.sort_by_key(|heard| std::cmp::Reverse(heard.at));
        sessions.truncate(HEARD_MOST);
    }
}

/// The sessions plugins heard from, as kept, of the sources still
/// installed: each plugin's `HEARD_MOST` heard from last, each with a full
/// path for its project. A record that does not read, or holds more than
/// `HEARD_BYTES`, is none.
fn read_heard(root: &Path, stored: &Stored) -> HashMap<Key, Vec<Heard>> {
    use std::io::Read;
    let mut text = String::new();
    let size = std::fs::File::open(root.join(HEARD_FILE))
        .and_then(|file| file.take(HEARD_BYTES + 1).read_to_string(&mut text));
    let read: Vec<HeardRecord> = match size {
        Ok(size) if size as u64 <= HEARD_BYTES => serde_json::from_str(&text).unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut heard: HashMap<Key, Vec<Heard>> = HashMap::new();
    for record in read {
        if !stored
            .sources
            .iter()
            .any(|source| source.id == record.plugin.0)
        {
            continue;
        }
        let sessions = heard.entry(record.plugin).or_default();
        for one in record.sessions {
            if !one.id.is_empty()
                && one.id.len() <= REF_MOST
                && Path::new(&one.project).is_absolute()
                && !sessions.iter().any(|kept| kept.id == one.id)
            {
                sessions.push(one);
            }
        }
        keep_heard(sessions);
    }
    heard.retain(|_, sessions| !sessions.is_empty());
    heard
}

impl Plugins {
    /// The sources' directory is under the app's own in the home.
    pub fn new(home: &Path, sink: Arc<dyn Sink>) -> Self {
        Self::with_known(home, sink, crate::known::known())
    }

    /// The same, with the sources offered out of the box given rather
    /// than read from the app's own list.
    fn with_known(home: &Path, sink: Arc<dyn Sink>, known: Vec<KnownSource>) -> Self {
        let root = crate::home::dir(home).join("plugins");
        let mut stored: Stored = std::fs::read_to_string(root.join("state.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        move_to_current_addresses(&root, &mut stored, &known);
        let owned = read_owned(&root, &stored);
        let heard_from = read_heard(&root, &stored);
        Self {
            inner: Arc::new(Inner {
                home: home.to_path_buf(),
                root,
                sink,
                known,
                stored: Mutex::new(stored),
                running: Mutex::new(HashMap::new()),
                newer: Mutex::new(HashMap::new()),
                sections: Mutex::new(HashMap::new()),
                views: Mutex::new(HashMap::new()),
                palettes: Mutex::new(HashMap::new()),
                picks: Mutex::new(HashMap::new()),
                pick_wait: PICK_WAIT,
                restart_pause: RESTART_PAUSE,
                pending: Mutex::new(HashMap::new()),
                acts: Mutex::new(HashMap::new()),
                owned: Mutex::new(owned),
                sending: Mutex::new(HashMap::new()),
                heard_from: Mutex::new(heard_from),
                telling: Mutex::new(HashMap::new()),
                deliveries: Mutex::new(VecDeque::new()),
                told_at: Mutex::new(HashMap::new()),
                marks: Mutex::new(HashMap::new()),
                building: Mutex::new(HashMap::new()),
                starting: Mutex::new(()),
                publishing: Mutex::new(()),
                projects: Mutex::new(Vec::new()),
                ptys: Mutex::new(HashMap::new()),
                lining: Mutex::new(()),
                told: Mutex::new(VecDeque::new()),
                notifying: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// The same core with picks that wait `wait` for their result. Only
    /// the tests that run a plugin, which are Unix's, use it.
    #[cfg(all(test, unix))]
    fn waiting_for_picks(mut self, wait: Duration) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a core nothing holds yet")
            .pick_wait = wait;
        self
    }

    /// The same core with restarts that pause from `pause` up. Only the
    /// tests that run a plugin, which are Unix's, use it.
    #[cfg(all(test, unix))]
    fn restarting_after(mut self, pause: Duration) -> Self {
        Arc::get_mut(&mut self.inner)
            .expect("a core nothing holds yet")
            .restart_pause = pause;
        self
    }

    /// Every source, as the window lists them, manifests read afresh.
    pub fn list(&self) -> Vec<SourceInfo> {
        self.inner.list()
    }

    /// The sources on this machine, as [`list`](Self::list) describes them,
    /// without those the app offers and has not fetched.
    pub fn stored(&self) -> Vec<SourceInfo> {
        let sources = self
            .inner
            .stored
            .lock()
            .expect("plugins lock")
            .sources
            .clone();
        sources
            .iter()
            .map(|source| self.inner.describe(source))
            .collect()
    }

    /// Adds a source: clones a repository, or takes a directory as it is,
    /// and reads its manifest. A source whose manifest fails adds nothing.
    pub fn add(&self, location: &str, reference: Option<&str>) -> Result<SourceInfo, String> {
        self.inner.add(location, reference)
    }

    /// Clones a source the app's own list names, under the id that list
    /// gives it. The source's plugins are off, as any other source's are.
    pub fn fetch(&self, id: &str) -> Result<SourceInfo, String> {
        self.inner.fetch(id)
    }

    /// Stops the source's plugins and removes it, clone included.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.inner.remove(id)
    }

    /// Whether the source's ref has moved on from the clone.
    pub fn check(&self, id: &str) -> Result<Option<String>, String> {
        self.inner.check(id)
    }

    /// Moves the clone to the ref's latest commit, reads the manifest
    /// again, and starts the plugins that are on afresh.
    pub fn update(&self, id: &str) -> Result<SourceInfo, String> {
        self.inner.update(id)
    }

    /// Turns a plugin on or off: on starts its process, off stops it.
    pub fn enable(&self, id: &str, name: &str, on: bool) -> Result<SourceInfo, String> {
        self.inner.enable(id, name, on)
    }

    /// Starts every plugin that is on: what a core does as it comes up.
    pub fn start_enabled(&self) {
        self.inner.start_enabled();
    }

    /// The projects open on this machine, replacing what was known. Every
    /// running plugin hears about the ones opened and the ones closed.
    pub fn set_projects(&self, paths: Vec<String>) {
        self.inner.set_projects(paths);
    }

    /// The project folders the window last reported on this machine.
    pub(crate) fn open_projects(&self) -> Vec<PathBuf> {
        self.inner
            .projects
            .lock()
            .expect("plugins lock")
            .iter()
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .collect()
    }

    /// The tree moved under a watched root: every open project the root is
    /// in hears about it.
    pub fn tree_moved(&self, root: &str) {
        self.inner.tree_moved(root);
    }

    /// An agent's pty started in a project. The session is None for an
    /// agent that mints its own id, which `session_identified` brings. The
    /// token is what the session's tools name it by, which a plugin is
    /// never shown: a call from those tools reaches it under the session.
    pub fn session_started(&self, pty_id: &str, started: Started) {
        self.inner.session_started(pty_id, started);
    }

    /// The id an agent minted for a session of its own, once it is known.
    pub fn session_identified(&self, pty_id: &str, session: &str) {
        self.inner.session_identified(pty_id, session);
    }

    /// The window says what a session is called now, which session started
    /// it, by the ids both go by now, and which it goes on from. A running
    /// session where any of them changes is told to the plugins again as started, and
    /// one that has ended again as ended. `branch` is the one its worktree
    /// was made on, for an ended one. Answers the ptys the session runs on,
    /// none for one that is not known here.
    pub fn session_told(
        &self,
        project: &str,
        news: &SessionNews,
        branch: Option<&str>,
    ) -> Vec<String> {
        self.inner.session_told(project, news, branch)
    }

    /// A pty ended. One with no session on it, a shell's, says nothing.
    pub fn session_ended(&self, pty_id: &str) {
        self.inner.session_ended(pty_id);
    }

    /// A session ran a shell command. Each plugin whose manifest listens
    /// for one of the simple commands in it is told that command alone, and
    /// no other; a command of no session this core started, or one told
    /// already, is told to none.
    pub fn command_ran(&self, ran: Ran) {
        self.inner.command_ran(ran);
    }

    /// Writes a line to a running plugin.
    pub fn send(
        &self,
        source_id: &str,
        name: &str,
        message: &serde_json::Value,
    ) -> Result<(), String> {
        self.inner.send(source_id, name, message)
    }

    /// Hands a tool call to the plugin that owns the tool. The answer
    /// comes back on the plugin's output, and is written where the tool
    /// server waits for it; a plugin that is not running is answered here
    /// and now.
    pub fn call(&self, request: ToolRequest) {
        self.inner.call(request);
    }

    /// The tools of every plugin that is running, as the tool server
    /// offers them.
    pub fn tools(&self) -> Vec<PublishedTool> {
        self.inner.tools()
    }

    /// Runs an action of a section, on a row or on the header, and comes
    /// back at once: what it does shows up as rows, a place, a diff, media
    /// or a line, and what went wrong as a notice.
    #[allow(clippy::too_many_arguments)]
    pub fn action(
        &self,
        source_id: &str,
        name: &str,
        section: &str,
        action: &str,
        row: Option<&str>,
        input: &serde_json::Value,
        project: &str,
        session: Option<&str>,
    ) -> Result<(), String> {
        self.inner.action(
            source_id, name, section, action, row, input, project, session,
        )
    }

    /// Tells a plugin one of its palette commands was picked, for a project
    /// and the session on screen there, and comes back at once: what the
    /// plugin does shows up as its page, a web address or a start to say
    /// yes to, and what went wrong as a notice.
    pub fn palette_pick(
        &self,
        source_id: &str,
        name: &str,
        command: &str,
        project: &str,
        session: Option<&str>,
    ) -> Result<(), String> {
        self.inner.pick(source_id, name, command, project, session)
    }

    /// Hands a plugin's page's message to the plugin and comes back at
    /// once: whatever the plugin makes of it arrives as its own line. A
    /// message the window says came of the user's click or key carries an
    /// id, which the plugin answers as it answers an action.
    pub fn view_message(
        &self,
        source_id: &str,
        name: &str,
        project: &str,
        payload: &serde_json::Value,
        acted: bool,
    ) -> Result<(), String> {
        self.inner
            .view_message(source_id, name, project, payload, acted)
    }

    /// Only the request the core issued can name a plugin. A name from
    /// the delivering window plays no part, even when it agrees.
    pub(crate) fn delivery_author(
        &self,
        run: &str,
        message: &str,
        text: &str,
    ) -> Option<crate::integrated::MessageSender> {
        let mut deliveries = self.inner.deliveries.lock().expect("plugins lock");
        let index = deliveries.iter().position(|d| d.message == message)?;
        let delivery = &deliveries[index];
        if delivery.at.elapsed() >= HELD_MOST || delivery.text != text {
            return None;
        }
        let ptys = self.inner.ptys.lock().expect("plugins lock");
        let pty = ptys.get(run)?;
        let matches = match &delivery.target {
            Target::Started(start) => pty.by.as_ref() == Some(start),
            Target::Heard(session) => {
                pty.session.as_ref() == Some(session) || pty.continues.as_ref() == Some(session)
            }
        };
        if !matches || pty.project != delivery.project {
            return None;
        }
        let name = deliveries.remove(index)?.plugin;
        Some(crate::integrated::MessageSender::Plugin { name }.clean())
    }

    /// What came of a plugin's line to a session, one of [`SENT`], which
    /// the plugin hears with the act it answered. A request not on its way,
    /// or an outcome not one of those, says nothing.
    pub fn sent(&self, request: &str, outcome: &str) {
        self.inner.sent(request, outcome);
    }

    /// Whether a plugin's start began a session. One that did is kept
    /// among the plugin's `OWNED_MOST`, past which the start that ran
    /// longest ago goes. One that did not, the user's no, a start the
    /// window refused or one that failed, is the plugin's no longer, and
    /// so is one whose session's row was closed for good. The plugin hears
    /// nothing of it.
    /// What came of a line a plugin told a session, as the window tells
    /// it: the plugin hears it.
    pub fn told(&self, request: &str, outcome: &str) {
        self.inner.told(request, outcome);
    }

    pub fn start_settled(&self, request: &str, started: bool) {
        self.inner.start_settled(request, started);
    }
}

/// The line plugins hear a session by, or None for a pty whose session is
/// not known yet. The name is null while nothing names the session. The
/// starter is there only for a session another started, the session it goes
/// on from only for one that goes on from another's notes, and the branch
/// only for a session in a worktree the app made for it.
fn session_line(event: &str, pty: &Pty) -> Option<serde_json::Value> {
    let session = pty.session.as_deref()?;
    let mut line = serde_json::json!({
        "type": "session",
        "event": event,
        "id": session,
        "project": pty.project,
        "cwd": pty.cwd,
        "name": pty.name,
        "worktree": pty.worktree,
    });
    if let Some(starter) = &pty.starter {
        line["startedBy"] = serde_json::json!(starter);
    }
    if let Some(continues) = &pty.continues {
        line["continues"] = serde_json::json!(continues);
    }
    if let Some(branch) = &pty.branch {
        line["branch"] = serde_json::json!(branch);
    }
    Some(line)
}

/// Whether a plugin's address is one for a web browser: http or https,
/// with a host, and nothing a shell or the system's opener could take
/// for something else.
fn web_address(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        && url.len() <= 2048
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A palette command's label as the palette shows it: one line with no
/// character that shows nothing or moves others, of `LABEL_MOST`
/// characters at most, and starting with a letter or a digit that is not
/// lowercase: the app's own commands start with a capital, and a label in
/// a script without case, or one starting with a digit, starts as it is.
/// None for a label that is not fit to show, a long one included, which is
/// refused and not cut.
fn palette_label(label: &str) -> Option<String> {
    let seen: String = label
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !unseen(*c))
        .collect();
    let line = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = line.chars().count();
    (count > 0
        && count <= LABEL_MOST
        && line
            .chars()
            .next()
            .is_some_and(|first| first.is_alphanumeric() && !first.is_lowercase()))
    .then_some(line)
}

/// How long a command beginning in a manifest may be, and how many one
/// plugin may list.
const COMMAND_BEGINNING: usize = 200;
const COMMAND_BEGINNINGS: usize = 16;

/// How much of a command's output a plugin is told: the end of it, where
/// a command says what it made.
const COMMAND_OUTPUT: usize = 16 * 1024;

/// How many commands are remembered as told, so one heard both from a
/// conversation's stream and from a hook is told once.
const COMMANDS_TOLD: usize = 256;

/// How deep the scripts of `sh -c` and its like are looked into.
const SHELL_DEPTH: usize = 3;

/// Words a simple command can open with before the program it runs, and
/// the words that close a compound one: the shell's own words, which run
/// nothing, and the programs that run the command after them.
const LEADING_WORDS: &[&str] = &[
    "!", "{", "}", "if", "then", "elif", "else", "fi", "while", "until", "do", "done",
];
const RUNNERS: &[&str] = &["time", "exec", "command", "nohup", "env"];

/// The options to `set` that change how the shell runs and print nothing,
/// by their letters and by the names `-o` takes.
const QUIET_SET_FLAGS: &[char] = &['e', 'u', 'E', 'C', 'f'];
const QUIET_SET_OPTIONS: &[&str] = &[
    "errexit",
    "nounset",
    "pipefail",
    "errtrace",
    "noclobber",
    "noglob",
];

/// One simple command in a line: its words from the program on, with the
/// quotes taken off, and its text as written from the program to its last
/// word.
#[derive(Debug, Clone, PartialEq)]
struct Part {
    /// The words from the program on, with quotes taken off; none for a
    /// part that only sets variables or closes a compound command.
    words: Vec<String>,
    /// The line from the program to the last word.
    text: String,
    /// The line from the part's first word, the words before the program
    /// among them.
    whole: String,
    /// Whether a program such as `env` or `time` stands before the program.
    runner: bool,
}

impl Part {
    /// Whether the command surely prints nothing of its own: `NAME=value`
    /// words alone, `cd` to anywhere but `-`, `export` with only
    /// `NAME=value` words, and `set` with only those and options that print
    /// nothing. A part that expands anything, with `$`, a backquote or a
    /// process substitution, may print what it expands in an error, and a
    /// part a runner such as `env` or `time` opens prints of its own, so
    /// neither is ever quiet.
    fn quiet(&self) -> bool {
        if self.runner
            || ["$", "`", "<(", ">("]
                .iter()
                .any(|expands| self.whole.contains(expands))
        {
            return false;
        }
        let Some((program, words)) = self.words.split_first() else {
            return true;
        };
        match program.as_str() {
            "cd" => words.iter().all(|word| word != "-"),
            "export" => !words.is_empty() && words.iter().all(|word| assignment(word)),
            "set" => !words.is_empty() && quiet_set(words),
            _ => false,
        }
    }
}

/// Whether `set` given these words prints nothing: each is `NAME=value`,
/// or options from [`QUIET_SET_FLAGS`], `-o` naming one of
/// [`QUIET_SET_OPTIONS`].
fn quiet_set(words: &[String]) -> bool {
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if assignment(word) {
            continue;
        }
        let Some(flags) = word
            .strip_prefix(['-', '+'])
            .filter(|flags| !flags.is_empty())
        else {
            return false;
        };
        for flag in flags.chars() {
            let quiet = if flag == 'o' {
                words
                    .next()
                    .is_some_and(|name| QUIET_SET_OPTIONS.contains(&name.as_str()))
            } else {
                QUIET_SET_FLAGS.contains(&flag)
            };
            if !quiet {
                return false;
            }
        }
    }
    true
}

/// The simple commands a shell command line runs: the line is split where
/// `;`, `&`, `|`, a newline, a parenthesis or a backquote stands outside
/// quotes, and the words a command opens with before its program,
/// `NAME=value` among them, are dropped, as is a command of nothing else.
/// A heredoc's body is text and not commands. The script a shell is given
/// with `-c` stands in for that shell, so a command an agent wraps in
/// `zsh -lc '...'` is found inside and the wrapper is not a command of its
/// own.
fn command_parts(line: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    split_command(line, 0, &mut parts);
    parts
}

type Chars<'a> = std::iter::Peekable<std::str::CharIndices<'a>>;

/// A word being read: its text, with quotes taken off, and where it
/// starts in the line.
struct Word {
    text: String,
    start: Option<usize>,
}

impl Word {
    fn push(&mut self, at: usize, c: char) {
        self.start.get_or_insert(at);
        self.text.push(c);
    }

    fn end(&mut self, at: usize, words: &mut Vec<(String, usize, usize)>) {
        if let Some(start) = self.start.take() {
            words.push((std::mem::take(&mut self.text), start, at));
        }
    }
}

fn split_command(line: &str, depth: usize, parts: &mut Vec<Part>) {
    let mut words = Vec::new();
    let mut word = Word {
        text: String::new(),
        start: None,
    };
    let mut heredocs = Vec::new();
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '\'' => {
                word.start.get_or_insert(at);
                for (_, c) in chars.by_ref() {
                    if c == '\'' {
                        break;
                    }
                    word.text.push(c);
                }
            }
            '"' => {
                word.start.get_or_insert(at);
                double_quoted(&mut chars, &mut word.text);
            }
            '\\' => {
                if let Some((next_at, next)) = chars.next() {
                    if next != '\n' {
                        word.start.get_or_insert(at);
                        word.push(next_at, next);
                    }
                }
            }
            '#' if word.start.is_none() => while chars.next_if(|(_, c)| *c != '\n').is_some() {},
            '<' if chars.peek().is_some_and(|(_, c)| *c == '<') => {
                chars.next();
                if chars.next_if(|(_, c)| *c == '<').is_some() {
                    word.push(at, '<');
                    word.text.push_str("<<");
                } else {
                    word.end(at, &mut words);
                    heredocs.extend(heredoc(&mut chars));
                }
            }
            '&' if word.text.ends_with(['>', '<'])
                || chars.peek().is_some_and(|(_, c)| *c == '>') =>
            {
                word.push(at, c);
            }
            '\n' => {
                word.end(at, &mut words);
                end_part(line, &mut words, depth, parts);
                skip_heredocs(&mut chars, &mut heredocs);
            }
            ';' | '&' | '|' | '(' | ')' | '`' => {
                word.end(at, &mut words);
                end_part(line, &mut words, depth, parts);
            }
            c if c.is_whitespace() => word.end(at, &mut words),
            c => word.push(at, c),
        }
    }
    word.end(line.len(), &mut words);
    end_part(line, &mut words, depth, parts);
}

/// Reads a double-quoted string after its opening quote, into `word`. A
/// heredoc opened inside a `$(...)` in it has its body read as the
/// string's text, quotes and all, as the shell reads it.
fn double_quoted(chars: &mut Chars, word: &mut String) {
    let mut substitutions = 0usize;
    let mut heredocs = Vec::new();
    while let Some((_, c)) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.peek().map(|(_, c)| *c) {
                Some(next @ ('"' | '\\' | '$' | '`')) => {
                    word.push(next);
                    chars.next();
                }
                Some('\n') => {
                    chars.next();
                }
                _ => word.push('\\'),
            },
            '$' if chars.peek().is_some_and(|(_, c)| *c == '(') => {
                substitutions += 1;
                word.push(c);
            }
            ')' if substitutions > 0 => {
                substitutions -= 1;
                word.push(c);
            }
            '<' if substitutions > 0 && chars.peek().is_some_and(|(_, c)| *c == '<') => {
                chars.next();
                if chars.next_if(|(_, c)| *c == '<').is_some() {
                    word.push_str("<<<");
                } else {
                    heredocs.extend(heredoc(chars));
                }
            }
            '\n' => {
                word.push(c);
                skip_heredocs(chars, &mut heredocs);
            }
            c => word.push(c),
        }
    }
}

/// The word a heredoc ends at, read after its `<<`, quotes taken off, and
/// whether its body's lines may be indented with tabs, as `<<-` allows.
fn heredoc(chars: &mut Chars) -> Option<(String, bool)> {
    let tabs = chars.next_if(|(_, c)| *c == '-').is_some();
    while chars.next_if(|(_, c)| *c == ' ' || *c == '\t').is_some() {}
    let mut end = String::new();
    while let Some((_, c)) = chars.next_if(|(_, c)| {
        !c.is_whitespace() && !matches!(c, ';' | '&' | '|' | '(' | ')' | '<' | '>' | '`')
    }) {
        if !matches!(c, '\'' | '"' | '\\') {
            end.push(c);
        }
    }
    (!end.is_empty()).then_some((end, tabs))
}

/// Passes over the bodies of the heredocs a line opened, each up to the
/// line that ends it, or to the end of the text when none does.
fn skip_heredocs(chars: &mut Chars, heredocs: &mut Vec<(String, bool)>) {
    for (end, tabs) in heredocs.drain(..) {
        loop {
            let mut body_line = String::new();
            let mut more = false;
            for (_, c) in chars.by_ref() {
                if c == '\n' {
                    more = true;
                    break;
                }
                body_line.push(c);
            }
            let body_line = if tabs {
                body_line.trim_start_matches('\t')
            } else {
                &body_line
            };
            if body_line == end || !more {
                break;
            }
        }
    }
}

fn end_part(
    line: &str,
    words: &mut Vec<(String, usize, usize)>,
    depth: usize,
    parts: &mut Vec<Part>,
) {
    let mut words = std::mem::take(words);
    let (Some((_, first, _)), Some((_, _, end))) = (words.first(), words.last()) else {
        return;
    };
    let (first, end) = (*first, *end);
    let program = words
        .iter()
        .position(|(word, _, _)| {
            let word = word.as_str();
            !LEADING_WORDS.contains(&word) && !RUNNERS.contains(&word) && !assignment(word)
        })
        .unwrap_or(words.len());
    let runner = words[..program]
        .iter()
        .any(|(word, _, _)| RUNNERS.contains(&word.as_str()));
    let text = words
        .get(program)
        .map_or(String::new(), |(_, start, _)| line[*start..end].to_string());
    let words: Vec<String> = words.drain(program..).map(|(word, _, _)| word).collect();
    if depth < SHELL_DEPTH {
        if let Some(script) = shell_script(&words) {
            split_command(script, depth + 1, parts);
            return;
        }
    }
    parts.push(Part {
        words,
        text,
        whole: line[first..end].to_string(),
        runner,
    });
}

/// Whether a word sets a variable for the command after it.
fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        let mut chars = name.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The script a shell is given to run with `-c`, as in `zsh -lc '...'`.
fn shell_script(words: &[String]) -> Option<&str> {
    let shell = words.first()?.rsplit('/').next()?;
    if !matches!(shell, "sh" | "bash" | "zsh" | "dash" | "ksh") {
        return None;
    }
    let mut rest = words[1..].iter();
    while let Some(word) = rest.next() {
        if !word.starts_with('-') || word.starts_with("--") {
            return None;
        }
        if word.contains('c') {
            return rest.next().map(String::as_str);
        }
    }
    None
}

/// Whether a simple command runs what one of the beginnings names: its
/// words begin with the beginning's words, word for word, its program
/// known by its name wherever it lives.
fn runs(part: &Part, beginnings: &[String]) -> bool {
    beginnings.iter().any(|beginning| {
        let wanted: Vec<&str> = beginning.split(' ').collect();
        part.words.len() >= wanted.len()
            && part
                .words
                .iter()
                .zip(&wanted)
                .enumerate()
                .all(|(at, (word, want))| {
                    word == want
                        || (at == 0 && !want.contains('/') && word.rsplit('/').next() == Some(want))
                })
    })
}

/// The output a plugin may be told for the simple command at `heard` in a
/// line: all of it when every other command in the line prints nothing,
/// and none otherwise, since it is not that command's alone.
fn output_of<'a>(parts: &[Part], heard: usize, output: &'a str) -> Option<&'a str> {
    parts
        .iter()
        .enumerate()
        .all(|(at, part)| at == heard || part.quiet())
        .then_some(output)
}

/// The end of a command's output a plugin is told, and whether it was cut
/// to that.
fn output_end(output: &str) -> (&str, bool) {
    if output.len() <= COMMAND_OUTPUT {
        return (output, false);
    }
    let mut start = output.len() - COMMAND_OUTPUT;
    while !output.is_char_boundary(start) {
        start += 1;
    }
    (&output[start..], true)
}

/// Whether a watched root is in a project, or is the project itself.
fn inside(root: &str, project: &str) -> bool {
    let root = root.trim_end_matches(['/', '\\']);
    let project = project.trim_end_matches(['/', '\\']);
    root == project
        || root
            .strip_prefix(project)
            .is_some_and(|rest| rest.starts_with('/') || rest.starts_with('\\'))
}

/// A field of an action's input, as far as the window needs it to be one.
fn sound_field(field: &Field) -> bool {
    !field.id.is_empty() && matches!(field.kind.as_str(), "text" | "choice")
}

/// An action with an id and a label, its fields kept where they are whole.
fn checked_action(mut action: Action) -> Option<Action> {
    if action.id.is_empty() || action.label.is_empty() {
        return None;
    }
    action.input = action
        .input
        .map(|fields| fields.into_iter().filter(sound_field).collect());
    action.title = short_line(action.title, ACTION_TITLE_MOST);
    action.run = short_line(action.run, ACTION_RUN_MOST);
    action.help = short_line(action.help, ACTION_HELP_MOST);
    Some(action)
}

fn checked_actions(value: Option<&serde_json::Value>) -> Vec<Action> {
    value
        .and_then(|value| value.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| serde_json::from_value::<Action>(item.clone()).ok())
                .filter_map(checked_action)
                .collect()
        })
        .unwrap_or_default()
}

/// A row with an id, a label and a state that is one of the four. Its
/// default names one of its own actions or nothing at all.
fn checked_row(mut row: Row) -> Option<Row> {
    if row.id.is_empty() || row.label.is_empty() {
        return None;
    }
    if let Some(state) = &row.state {
        if !STATES.contains(&state.as_str()) {
            return None;
        }
    }
    row.actions = row
        .actions
        .map(|actions| actions.into_iter().filter_map(checked_action).collect());
    let named = |id: &String| {
        row.actions
            .as_ref()
            .is_some_and(|actions| actions.iter().any(|action| &action.id == id))
    };
    if !row.default.as_ref().is_some_and(named) {
        row.default = None;
    }
    Some(row)
}

/// One `section` line from a plugin: the section's rows for one project,
/// or None when the line names no section of a project. A row that is not
/// a row is dropped and the rest stand.
fn checked_section(
    source_id: &str,
    name: &str,
    message: &serde_json::Value,
    hello: Option<&Hello>,
    session: Option<String>,
) -> Option<SectionEvent> {
    let text = |key: &str| message.get(key).and_then(|value| value.as_str());
    let section = text("id").unwrap_or_default();
    if !valid_name(section) {
        return None;
    }
    let project = text("project").unwrap_or_default();
    if project.is_empty() {
        return None;
    }
    let rows = message
        .get("rows")
        .and_then(|rows| rows.as_array())
        .map(|rows| {
            rows.iter()
                .filter_map(|row| serde_json::from_value::<Row>(row.clone()).ok())
                .filter_map(checked_row)
                .collect()
        })
        .unwrap_or_default();
    Some(SectionEvent {
        source: source_id.to_string(),
        plugin: name.to_string(),
        section: section.to_string(),
        title: text("title")
            .filter(|title| !title.is_empty())
            .unwrap_or(section)
            .to_string(),
        detail: text("detail")
            .filter(|detail| !detail.is_empty())
            .map(str::to_string),
        project: project.to_string(),
        session,
        rows,
        actions: checked_actions(message.get("actions")),
        folded: message
            .get("folded")
            .and_then(|folded| folded.as_bool())
            .unwrap_or(false),
        order: declared_order(hello, section),
    })
}

/// Where a section stands among the ones the greeting declared, by the id
/// each declared section carries. One the greeting does not name comes
/// after every one it does.
fn declared_order(hello: Option<&Hello>, section: &str) -> u32 {
    hello
        .and_then(|hello| {
            hello
                .sections
                .iter()
                .position(|declared| declared.get("id").and_then(|id| id.as_str()) == Some(section))
        })
        .and_then(|at| u32::try_from(at).ok())
        .unwrap_or(u32::MAX)
}

/// A page of the plugin's own directory: the path stays under it, as a
/// manifest's paths do, and a link out of it is no page of the plugin's
/// either. None for anything else.
fn page_path(dir: &Path, path: &str) -> Option<PathBuf> {
    let relative = Path::new(path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let file = dunce::canonicalize(dir.join(relative)).ok()?;
    let root = dunce::canonicalize(dir).ok()?;
    file.starts_with(&root).then_some(file)
}

impl Inner {
    fn save(&self, stored: &Stored) -> Result<(), String> {
        write_state(&self.root, stored)
    }

    /// Where a source's files are: its clone, or the directory itself.
    fn dir_of(&self, source: &StoredSource) -> PathBuf {
        if source.kind == "dir" {
            PathBuf::from(&source.location)
        } else {
            self.root.join(&source.id).join("repo")
        }
    }

    fn vars() -> HashMap<String, String> {
        crate::env::environment().vars.clone()
    }

    fn describe(&self, source: &StoredSource) -> SourceInfo {
        let dir = self.dir_of(source);
        let commit = if source.kind == "git" {
            commit_at(&dir, "HEAD").ok()
        } else {
            None
        };
        let (plugins, error) = match read_manifest(&dir, &Self::vars()) {
            Ok(declared) => (declared, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let building = self.building.lock().expect("plugins lock").clone();
        let running = self.running.lock().expect("plugins lock");
        let plugins = plugins
            .into_iter()
            .map(|declared| {
                let enabled = source.enabled.contains(&declared.name);
                let key: Key = (source.id.clone(), declared.name.clone());
                let live = running.get(&key);
                // A plugin being built, or one whose build failed, has no
                // process to say where it is.
                let waiting = live.is_none().then(|| building.get(&key)).flatten();
                PluginInfo {
                    enabled,
                    tells_allowed: source.tells.contains(&declared.name),
                    state: live
                        .map(|r| r.state.clone())
                        .or_else(|| waiting.map(|(state, _)| state.clone()))
                        .unwrap_or(State::Off),
                    detail: live
                        .and_then(|r| r.detail.clone())
                        .or_else(|| waiting.and_then(|(_, detail)| detail.clone())),
                    hello: live.and_then(|r| r.hello.clone()),
                    declared,
                }
            })
            .collect();
        SourceInfo {
            id: source.id.clone(),
            kind: source.kind.clone(),
            location: source.location.clone(),
            reference: source.reference.clone(),
            commit,
            newer: self
                .newer
                .lock()
                .expect("plugins lock")
                .get(&source.id)
                .cloned(),
            error,
            known: self.known_source(&source.id).is_some(),
            plugins,
        }
    }

    /// The app's own list's word on a source, by stored id.
    fn known_source(&self, id: &str) -> Option<&KnownSource> {
        let name = crate::known::suffix(id)?;
        self.known.iter().find(|source| source.id == name)
    }

    /// Every source stored, and then every source the app offers that has
    /// not been fetched, as the list the window draws.
    fn list(&self) -> Vec<SourceInfo> {
        let sources = self.stored.lock().expect("plugins lock").sources.clone();
        let mut listed: Vec<SourceInfo> =
            sources.iter().map(|source| self.describe(source)).collect();
        for source in &self.known {
            let id = crate::known::stored_id(&source.id);
            if listed.iter().any(|listed| listed.id == id) {
                continue;
            }
            listed.push(offered(source));
        }
        listed
    }

    fn add(
        self: &Arc<Self>,
        location: &str,
        reference: Option<&str>,
    ) -> Result<SourceInfo, String> {
        self.add_as(None, location, reference)
    }

    /// Adds a source under the id given, or under the one its location
    /// makes when none is: a source of the user's is known by where it
    /// came from, one the app offers by the name the list gives it.
    fn add_as(
        self: &Arc<Self>,
        id: Option<&str>,
        location: &str,
        reference: Option<&str>,
    ) -> Result<SourceInfo, String> {
        let location = location.trim();
        if location.is_empty() {
            return Err("a repository URL or a directory is needed".to_string());
        }
        // The location and the ref reach git as arguments, so neither may
        // be one of git's own options.
        if location.starts_with('-') {
            return Err("a repository URL or a directory may not start with a dash".to_string());
        }
        let reference = reference
            .map(str::trim)
            .filter(|reference| !reference.is_empty());
        if let Some(reference) = reference {
            if !plain_reference(reference) {
                return Err(
                    "the ref may hold letters, digits, dot, slash, dash and underscore".to_string(),
                );
            }
        }
        let kind = kind_of(location);
        let location = if kind == "dir" {
            dunce::canonicalize(location)
                .map_err(|e| format!("could not read {location}: {e}"))?
                .to_string_lossy()
                .to_string()
        } else {
            location.to_string()
        };
        let id = id
            .map(str::to_string)
            .unwrap_or_else(|| source_id(&location));
        {
            let stored = self.stored.lock().expect("plugins lock");
            if stored.sources.iter().any(|s| s.id == id) {
                return Err("that source is already added".to_string());
            }
        }
        let source = StoredSource {
            id: id.clone(),
            kind: kind.to_string(),
            location: location.clone(),
            reference: reference.map(str::to_string),
            enabled: Vec::new(),
            built: HashMap::new(),
            tells: Vec::new(),
        };
        let dir = self.dir_of(&source);
        if kind == "git" {
            let parent = self.root.join(&id);
            let _ = std::fs::remove_dir_all(&parent);
            std::fs::create_dir_all(&parent)
                .map_err(|e| format!("could not create {parent:?}: {e}"))?;
            let mut args = vec!["clone", "--quiet", "--depth", "1"];
            if let Some(reference) = source.reference.as_deref() {
                args.extend(["--branch", reference]);
            }
            args.push("--");
            let target = dir.to_string_lossy().to_string();
            args.extend([location.as_str(), target.as_str()]);
            if let Err(error) = git(&self.root, &args) {
                let _ = std::fs::remove_dir_all(&parent);
                return Err(format!("could not clone: {error}"));
            }
        }
        if let Err(error) = read_manifest(&dir, &Self::vars()) {
            if kind == "git" {
                let _ = std::fs::remove_dir_all(self.root.join(&id));
            }
            return Err(error);
        }
        let mut stored = self.stored.lock().expect("plugins lock");
        stored.sources.push(source.clone());
        self.save(&stored)?;
        drop(stored);
        // A source new under this id owns nothing one before it started.
        {
            let mut owned = self.owned.lock().expect("plugins lock");
            let had = owned.len();
            owned.retain(|_, owned| owned.plugin.0 != id);
            if owned.len() != had {
                write_owned(&self.root, &owned);
            }
        }
        self.forget_heard(&id);
        Ok(self.describe(&source))
    }

    /// Clones a source the app's own list names. The list says where the
    /// source is; its manifest says what the source holds, and is what
    /// the answer carries.
    fn fetch(self: &Arc<Self>, id: &str) -> Result<SourceInfo, String> {
        let source = self
            .known_source(id)
            .ok_or("that source is not one the app offers")?
            .clone();
        {
            let stored = self.stored.lock().expect("plugins lock");
            if stored.sources.iter().any(|s| s.id == id) {
                return Err("that source is fetched already".to_string());
            }
        }
        self.add_as(Some(id), &source.repository, source.reference.as_deref())
    }

    fn remove(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let source = {
            let mut stored = self.stored.lock().expect("plugins lock");
            let at = stored
                .sources
                .iter()
                .position(|s| s.id == id)
                .ok_or("no such source")?;
            let source = stored.sources.remove(at);
            self.save(&stored)?;
            source
        };
        for name in &source.enabled {
            self.stop(&source.id, name);
        }
        // Its plugins own nothing once it is gone.
        {
            let mut owned = self.owned.lock().expect("plugins lock");
            owned.retain(|_, owned| owned.plugin.0 != source.id);
            write_owned(&self.root, &owned);
        }
        self.forget_heard(&source.id);
        if source.kind == "git" {
            let _ = std::fs::remove_dir_all(self.root.join(&source.id));
        }
        self.newer.lock().expect("plugins lock").remove(id);
        Ok(())
    }

    fn stored_source(&self, id: &str) -> Result<StoredSource, String> {
        let stored = self.stored.lock().expect("plugins lock");
        stored
            .sources
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or_else(|| "no such source".to_string())
    }

    fn check(&self, id: &str) -> Result<Option<String>, String> {
        let source = self.stored_source(id)?;
        if source.kind != "git" {
            return Ok(None);
        }
        let dir = self.dir_of(&source);
        git(&dir, &["fetch", "--quiet", "--depth", "1", "origin"])?;
        let head = commit_at(&dir, "HEAD")?;
        let upstream = match source.reference.as_deref() {
            Some(reference) => commit_at(&dir, &format!("origin/{reference}"))?,
            None => commit_at(&dir, "FETCH_HEAD")?,
        };
        let newer = if upstream != head {
            Some(upstream)
        } else {
            None
        };
        let mut found = self.newer.lock().expect("plugins lock");
        match &newer {
            Some(commit) => {
                found.insert(id.to_string(), commit.clone());
            }
            None => {
                found.remove(id);
            }
        }
        Ok(newer)
    }

    fn update(self: &Arc<Self>, id: &str) -> Result<SourceInfo, String> {
        let source = self.stored_source(id)?;
        if source.kind == "git" {
            let dir = self.dir_of(&source);
            git(&dir, &["fetch", "--quiet", "--depth", "1", "origin"])?;
            let target = match source.reference.as_deref() {
                Some(reference) => format!("origin/{reference}"),
                None => "FETCH_HEAD".to_string(),
            };
            git(&dir, &["reset", "--quiet", "--hard", &target, "--"])?;
        }
        self.newer.lock().expect("plugins lock").remove(id);
        for name in &source.enabled {
            self.stop(&source.id, name);
            self.start(&source, name);
        }
        Ok(self.describe(&source))
    }

    fn enable(self: &Arc<Self>, id: &str, name: &str, on: bool) -> Result<SourceInfo, String> {
        // Turned on, it is allowed what its manifest declares now: telling
        // sessions too, where it declares that. Read before the lock, as
        // the manifest is a file of the source's.
        let tells = on
            && self.stored_source(id).is_ok_and(|source| {
                read_manifest(&self.dir_of(&source), &Self::vars()).is_ok_and(|list| {
                    list.iter()
                        .any(|declared| declared.name == name && declared.tells.is_some())
                })
            });
        let source = {
            let mut stored = self.stored.lock().expect("plugins lock");
            let Some(source) = stored.sources.iter_mut().find(|s| s.id == id) else {
                return Err(if self.known_source(id).is_some() {
                    "fetch the source first".to_string()
                } else {
                    "no such source".to_string()
                });
            };
            if on && !source.enabled.iter().any(|n| n == name) {
                source.enabled.push(name.to_string());
            }
            if !on {
                source.enabled.retain(|n| n != name);
            }
            if tells && !source.tells.iter().any(|n| n == name) {
                source.tells.push(name.to_string());
            }
            if on && !tells {
                source.tells.retain(|n| n != name);
            }
            let source = source.clone();
            self.save(&stored)?;
            source
        };
        if on {
            self.start(&source, name);
        } else {
            self.stop(id, name);
        }
        Ok(self.describe(&source))
    }

    fn start_enabled(self: &Arc<Self>) {
        let sources: Vec<StoredSource> = self.stored.lock().expect("plugins lock").sources.clone();
        for source in sources {
            for name in &source.enabled {
                self.start(&source, name);
            }
        }
    }

    fn tell(
        &self,
        source: &str,
        name: &str,
        state: State,
        detail: Option<String>,
        hello: Option<Hello>,
    ) {
        let event = StateEvent {
            source: source.to_string(),
            name: name.to_string(),
            state,
            detail,
            hello,
        };
        if let Ok(value) = serde_json::to_value(event) {
            self.sink.emit(PLUGIN_STATE, value);
        }
    }

    /// The commit a source is at. A directory has none, so a plugin in one
    /// is built every time it starts, which is what writing one wants.
    fn source_commit(&self, source: &StoredSource) -> Option<String> {
        if source.kind != "git" {
            return None;
        }
        commit_at(&self.dir_of(source), "HEAD").ok()
    }

    /// Whether the build has to run: a plugin is built once per commit of
    /// its source.
    fn needs_build(&self, source: &StoredSource, name: &str) -> bool {
        let Some(commit) = self.source_commit(source) else {
            return true;
        };
        self.stored_source(&source.id)
            .map(|stored| stored.built.get(name) != Some(&commit))
            .unwrap_or(true)
    }

    fn remember_built(&self, source_id: &str, name: &str, commit: &str) {
        let mut stored = self.stored.lock().expect("plugins lock");
        if let Some(source) = stored.sources.iter_mut().find(|s| s.id == source_id) {
            source.built.insert(name.to_string(), commit.to_string());
        }
        let _ = self.save(&stored);
    }

    /// Runs a plugin's build where the plugin is, with the user's
    /// environment. What it wrote is the reason it failed.
    fn build(
        &self,
        dir: &Path,
        declared: &Declared,
        vars: &HashMap<String, String>,
    ) -> Result<(), String> {
        let program = &declared.build[0];
        let resolved = if Path::new(program).is_absolute() {
            PathBuf::from(program)
        } else {
            crate::env::find_on_path(vars, program)
                .ok_or_else(|| format!("build failed: needs {program}"))?
        };
        let output = Command::new(&resolved)
            .args(&declared.build[1..])
            .current_dir(dir.join(&declared.path))
            .env_clear()
            .envs(vars)
            .env("CHORD_PLUGIN", &declared.name)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("build failed: could not run {program}: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
        let last = |bytes: &[u8]| {
            String::from_utf8_lossy(bytes)
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .map(|line| line.trim().to_string())
        };
        Err(
            match last(&output.stderr).or_else(|| last(&output.stdout)) {
                Some(line) => format!("build failed: {line}"),
                None => match output.status.code() {
                    Some(code) => format!("build failed with code {code}"),
                    None => "build failed".to_string(),
                },
            },
        )
    }

    /// The build, and the process after it. On a thread of its own: a build
    /// takes as long as it takes, and the window asked for none of it.
    fn built_then_launched(
        self: &Arc<Self>,
        source: StoredSource,
        name: String,
        declared: Declared,
        failures: u32,
    ) {
        let key: Key = (source.id.clone(), name.clone());
        let dir = self.dir_of(&source);
        let vars = Self::vars();
        let mut trouble = self.build(&dir, &declared, &vars).err();
        if trouble.is_none() {
            if let Some(commit) = self.source_commit(&source) {
                self.remember_built(&source.id, &name, &commit);
            }
            // What the build was for: the script the plugin runs.
            if let Some(script) = declared.run.get(1) {
                let path = Path::new(script);
                if !script.starts_with('-')
                    && !path.is_absolute()
                    && !dir.join(&declared.path).join(path).exists()
                {
                    trouble = Some(format!("{script} is not in its directory"));
                }
            }
        }
        if let Some(why) = trouble {
            self.building
                .lock()
                .expect("plugins lock")
                .insert(key, (State::Failed, Some(why.clone())));
            self.tell(&source.id, &name, State::Failed, Some(why), None);
            return;
        }
        // A build is long enough for the plugin to have been turned off
        // while it ran.
        let still_on = self
            .stored_source(&source.id)
            .map(|stored| stored.enabled.contains(&name))
            .unwrap_or(false);
        if !still_on {
            self.building.lock().expect("plugins lock").remove(&key);
            return;
        }
        self.launch(&source, &declared, failures);
    }

    fn start(self: &Arc<Self>, source: &StoredSource, name: &str) {
        let _one_at_a_time = self.starting.lock().expect("plugins lock");
        let key: Key = (source.id.clone(), name.to_string());
        let failures = {
            let running = self.running.lock().expect("plugins lock");
            if let Some(live) = running.get(&key) {
                if matches!(live.state, State::Running | State::Starting) {
                    return;
                }
            }
            running.get(&key).map(|r| r.failures).unwrap_or(0)
        };
        if matches!(
            self.building.lock().expect("plugins lock").get(&key),
            Some((State::Building, _))
        ) {
            return;
        }
        let dir = self.dir_of(source);
        let vars = Self::vars();
        let declared = match read_manifest(&dir, &vars) {
            Ok(list) => list.into_iter().find(|d| d.name == name),
            Err(error) => {
                self.tell(&source.id, name, State::Failed, Some(error), None);
                return;
            }
        };
        let Some(declared) = declared else {
            self.tell(
                &source.id,
                name,
                State::Failed,
                Some("not in the manifest any more".to_string()),
                None,
            );
            return;
        };
        // A plugin that has come to declare `tells` since it was turned on
        // is not given it unasked: it is turned off, for the user to turn
        // on again with the question that says so.
        if declared.tells.is_some() && !source.tells.iter().any(|n| n == name) {
            let turned_off = {
                let mut stored = self.stored.lock().expect("plugins lock");
                stored
                    .sources
                    .iter_mut()
                    .find(|s| s.id == source.id)
                    .map(|s| s.enabled.retain(|n| n != name))
                    .is_some()
                    && self.save(&stored).is_ok()
            };
            if turned_off {
                self.tell(
                    &source.id,
                    name,
                    State::Off,
                    Some("asks to write to sessions now; turn it on to allow it".to_string()),
                    None,
                );
            }
            return;
        }
        if !declared.build.is_empty() && self.needs_build(source, name) {
            self.building
                .lock()
                .expect("plugins lock")
                .insert(key, (State::Building, None));
            self.tell(&source.id, name, State::Building, None, None);
            let plugins = Arc::clone(self);
            let source = source.clone();
            let name = name.to_string();
            std::thread::spawn(move || {
                plugins.built_then_launched(source, name, declared, failures)
            });
            return;
        }
        self.launch(source, &declared, failures);
    }

    /// Starts the process and reads it until its output ends.
    fn launch(self: &Arc<Self>, source: &StoredSource, declared: &Declared, failures: u32) {
        let name = declared.name.as_str();
        let key: Key = (source.id.clone(), name.to_string());
        self.building.lock().expect("plugins lock").remove(&key);
        let dir = self.dir_of(source);
        let vars = Self::vars();
        let program = declared.run[0].clone();
        let resolved = if Path::new(&program).is_absolute() {
            PathBuf::from(&program)
        } else {
            match crate::env::find_on_path(&vars, &program) {
                Some(found) => found,
                None => {
                    self.tell(
                        &source.id,
                        name,
                        State::Failed,
                        Some(format!("needs {program}")),
                        None,
                    );
                    return;
                }
            }
        };
        let mut command = Command::new(&resolved);
        command
            .args(&declared.run[1..])
            .current_dir(dir.join(&declared.path))
            .env_clear()
            .envs(&vars)
            .env("CHORD_PLUGIN", name)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                self.tell(
                    &source.id,
                    name,
                    State::Failed,
                    Some(format!("could not start: {error}")),
                    None,
                );
                return;
            }
        };
        let launch = LAUNCHES.fetch_add(1, Ordering::Relaxed);
        let stdin = Arc::new(Mutex::new(child.stdin.take().expect("piped stdin")));
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        // What the plugin complains of is kept, the last few lines of it,
        // so a plugin that dies can say why on its row.
        let complaints = Arc::new(Mutex::new(VecDeque::new()));
        let (read_to_end, complained) = std::sync::mpsc::channel::<()>();
        {
            let complaints = Arc::clone(&complaints);
            std::thread::spawn(move || {
                let _read_to_end = read_to_end;
                for line in BufReader::new(stderr).lines() {
                    let Ok(line) = line else { break };
                    if line.trim().is_empty() {
                        continue;
                    }
                    if let Ok(mut kept) = complaints.lock() {
                        if kept.len() == COMPLAINTS {
                            kept.pop_front();
                        }
                        kept.push_back(line);
                    }
                }
            });
        }
        // The greeting comes before anything else the plugin is told: the
        // app's version and the projects open on this machine. The sessions
        // running already follow it, each as it would have started. The
        // sessions stay locked until the process is listed, so one starting
        // meanwhile is told in the list or by the broadcast that follows.
        let projects = self.projects.lock().expect("plugins lock").clone();
        let hello = serde_json::json!({
            "type": "hello",
            "app": env!("CARGO_PKG_VERSION"),
            "projects": projects,
        });
        let ptys = self.ptys.lock().expect("plugins lock");
        if let Ok(mut pipe) = stdin.lock() {
            let _ = writeln!(pipe, "{hello}");
            for line in ptys.values().filter_map(|pty| session_line("started", pty)) {
                let _ = writeln!(pipe, "{line}");
            }
            let _ = pipe.flush();
        }
        {
            let mut running = self.running.lock().expect("plugins lock");
            let displaced = running.insert(
                key.clone(),
                Running {
                    child,
                    launch,
                    stdin,
                    state: State::Starting,
                    detail: None,
                    hello: None,
                    failures,
                    complaints,
                    complained,
                    commands: declared.commands.clone(),
                    palette: declared.palette.clone(),
                    tells: declared.tells.is_some(),
                },
            );
            // A process that is still going when the next one takes its
            // place is asked to stop already; it is ended and collected
            // here, since the stop waiting on it only follows its own launch.
            if let Some(old) = displaced {
                reap(old.child);
            }
        }
        drop(ptys);
        self.tell(&source.id, name, State::Starting, None, None);

        // The reader: the greeting first, then whatever the plugin says,
        // until its output ends, which is the process going.
        let plugins = Arc::clone(self);
        let source_id = source.id.clone();
        let plugin = name.to_string();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            let mut greeted = false;
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if !plugins.heard(&source_id, &plugin, launch, &mut greeted, &line) {
                    break;
                }
            }
            plugins.exited(&source_id, &plugin, launch, greeted);
        });
    }

    /// One line a plugin's process wrote, as its reader takes it: the
    /// greeting, an answer, or something the plugin says of its own accord.
    /// A reader speaks only for the process it reads. Once another process
    /// is under the key, what the earlier one wrote is nobody's news, and
    /// false tells its reader to stop. An answer is the exception: it goes
    /// to whoever asked, whichever process was asked, but only while the
    /// reader is reading: a stale line ahead of it ends the reader, and an
    /// answer behind that line is not taken.
    ///
    /// While stop waits for the process to go, its state is off and its
    /// lines are not kept: the sections and views it was asked to forget stay
    /// forgotten. The reader keeps reading so the process can finish.
    fn heard(
        self: &Arc<Self>,
        source_id: &str,
        name: &str,
        launch: u64,
        greeted: &mut bool,
        line: &str,
    ) -> bool {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            return true;
        };
        let key: Key = (source_id.to_string(), name.to_string());
        let kind = message.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if kind == "result" {
            self.answered(source_id, name, &message);
            return true;
        }
        if kind == "hello" && !*greeted {
            *greeted = true;
            let hello: Option<Hello> = serde_json::from_value(message.clone()).ok();
            {
                let mut running = self.running.lock().expect("plugins lock");
                let Some(live) = running.get_mut(&key).filter(|live| live.launch == launch) else {
                    return false;
                };
                if live.state == State::Off {
                    return true;
                }
                live.state = State::Running;
                live.failures = 0;
                live.hello = hello.clone();
                live.detail = None;
            }
            self.publish();
            self.tell(source_id, name, State::Running, None, hello);
            return true;
        }
        let mine = self
            .running
            .lock()
            .expect("plugins lock")
            .get(&key)
            .map(|live| (live.launch == launch, live.state != State::Off));
        match mine {
            Some((true, true)) => {
                self.said(source_id, name, kind, &message);
                true
            }
            Some((true, false)) => true,
            _ => false,
        }
    }

    /// The process is gone: said so, and started again after a pause when
    /// it is still on and nothing here asked it to go. A process stop ended
    /// is marked off before it is told, and whoever stopped it starts the
    /// next one, so the reader does not start one of its own as well.
    ///
    /// Stop can see the process end, and the next one start, before the
    /// reader gets here. The reader then finds that next process under the
    /// key, which is not the one it read, and leaves it alone.
    fn exited(self: &Arc<Self>, source_id: &str, name: &str, launch: u64, greeted: bool) {
        let key: Key = (source_id.to_string(), name.to_string());
        let enabled = {
            let stored = self.stored.lock().expect("plugins lock");
            stored
                .sources
                .iter()
                .any(|s| s.id == source_id && s.enabled.iter().any(|n| n == name))
        };
        let (still_on, failures, detail) = {
            let mut running = self.running.lock().expect("plugins lock");
            let Some(live) = running.get_mut(&key).filter(|live| live.launch == launch) else {
                return;
            };
            let still_on = enabled && live.state != State::Off;
            // Its output has ended, which is as gone as a plugin gets: a
            // process that closed its output and stayed is ended here, or
            // the wait would hold the lock for as long as it lived.
            let _ = live.child.kill();
            let code = live.child.wait().ok().and_then(|status| status.code());
            // Its output ending says nothing of whether its last complaint
            // has been read yet.
            let _ = live.complained.recv_timeout(LAST_WORDS);
            live.failures = if greeted { 0 } else { live.failures + 1 };
            let complaint = live
                .complaints
                .lock()
                .ok()
                .and_then(|kept| kept.back().cloned());
            live.detail = match (code, complaint) {
                (Some(0) | None, _) => None,
                (Some(code), None) => Some(format!("exited with code {code}")),
                (Some(code), Some(line)) => Some(format!("exited with code {code}: {line}")),
            };
            live.hello = None;
            let gave_up = !greeted && live.failures >= TRIES;
            if gave_up {
                live.state = State::Failed;
                live.detail = Some(match live.detail.take() {
                    Some(why) => format!("stopped after {TRIES} tries: {why}"),
                    None => format!("stopped after {TRIES} tries"),
                });
            } else {
                live.state = if still_on { State::Stopped } else { State::Off };
            }
            let out = (still_on, live.failures, live.detail.clone());
            if !still_on {
                running.remove(&key);
            }
            self.forget_asked(&key);
            out
        };
        self.drop_picks(&key, "stopped before it answered");
        self.publish();
        self.forget_sections(source_id, name);
        self.forget_views(source_id, name);
        self.forget_palettes(source_id, name);
        if !still_on {
            self.tell(source_id, name, State::Off, None, None);
            return;
        }
        if !greeted && failures >= TRIES {
            self.tell(source_id, name, State::Failed, detail, None);
            return;
        }
        self.tell(source_id, name, State::Stopped, detail, None);
        // A growing pause between tries, capped: a plugin that dies at once
        // is not started a hundred times a second.
        let pause = self.restart_pause * 2u32.pow(failures.min(6));
        let plugins = Arc::clone(self);
        let source_id = source_id.to_string();
        let name = name.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(pause);
            if let Ok(source) = plugins.stored_source(&source_id) {
                if source.enabled.contains(&name) {
                    plugins.start(&source, &name);
                }
            }
        });
    }

    /// Asks the process to stop, and ends it when it has not gone in time.
    ///
    /// Only the process that was running when this began is waited for and
    /// ended. When it is slow to go and the plugin is turned on again, the
    /// next process is under the key and is left alone.
    fn stop(&self, source_id: &str, name: &str) {
        let key: Key = (source_id.to_string(), name.to_string());
        self.building.lock().expect("plugins lock").remove(&key);
        let (launch, stdin) = {
            let mut running = self.running.lock().expect("plugins lock");
            let Some(live) = running.get_mut(&key) else {
                return;
            };
            live.state = State::Off;
            (live.launch, Arc::clone(&live.stdin))
        };
        self.publish();
        self.forget_sections(source_id, name);
        self.forget_views(source_id, name);
        self.forget_palettes(source_id, name);
        self.drop_picks(&key, "was turned off before it answered");
        if let Ok(mut stdin) = stdin.lock() {
            let _ = writeln!(stdin, r#"{{"type":"stop"}}"#);
            let _ = stdin.flush();
        }
        for tries in 0..20 {
            if tries > 0 {
                std::thread::sleep(Duration::from_millis(100));
            }
            let mut running = self.running.lock().expect("plugins lock");
            match running.get_mut(&key).filter(|live| live.launch == launch) {
                Some(live) => {
                    if let Ok(Some(_)) = live.child.try_wait() {
                        running.remove(&key);
                        self.forget_asked(&key);
                        return;
                    }
                }
                None => return,
            }
        }
        let mut running = self.running.lock().expect("plugins lock");
        if running.get(&key).is_some_and(|live| live.launch == launch) {
            if let Some(mut live) = running.remove(&key) {
                let _ = live.child.kill();
                let _ = live.child.wait();
            }
            self.forget_asked(&key);
        }
    }

    /// Forgets what the user did that went to a plugin whose process is
    /// gone, and the lines it sent: no one answers them now, and the next
    /// process under its name answers nothing meant for this one. Stop and
    /// the reader can each be first to find the process gone. Whichever is
    /// calls this before it lets go of the lock on what is running, so
    /// whoever finds the process gone finds these gone with it.
    fn forget_asked(&self, plugin: &Key) {
        self.pending
            .lock()
            .expect("plugins lock")
            .retain(|_, asked| asked != plugin);
        self.acts
            .lock()
            .expect("plugins lock")
            .retain(|_, act| &act.plugin != plugin);
        self.sending
            .lock()
            .expect("plugins lock")
            .retain(|_, sending| &sending.plugin != plugin);
    }

    /// The tools of the plugins that are running, in a fixed order so the
    /// agent sees the same list twice running.
    fn tools(&self) -> Vec<PublishedTool> {
        let running = self.running.lock().expect("plugins lock");
        let mut tools = Vec::new();
        for ((source, plugin), live) in running.iter() {
            if live.state != State::Running {
                continue;
            }
            let Some(hello) = &live.hello else {
                continue;
            };
            for declared in &hello.tools {
                let Some(tool) = declared.get("name").and_then(|name| name.as_str()) else {
                    continue;
                };
                if tool.is_empty() {
                    continue;
                }
                tools.push(PublishedTool {
                    name: format!("{plugin}_{tool}"),
                    description: declared
                        .get("description")
                        .and_then(|text| text.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    input_schema: declared
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(any_object),
                    source: source.clone(),
                    plugin: plugin.clone(),
                    tool: tool.to_string(),
                    read_only: declared.get("readOnly") == Some(&serde_json::Value::Bool(true)),
                });
            }
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        tools
    }

    /// Writes the tools out for the tool server, which reads the file as
    /// the agent asks. Written whole and moved into place, so a reader
    /// sees one list or the other and never half of one. Says too whether
    /// an enabled plugin listens for commands, for the hooks.
    fn publish(&self) {
        let _publishing = self.publishing.lock().expect("plugins lock");
        let hears = self
            .running
            .lock()
            .expect("plugins lock")
            .values()
            .any(|live| live.state != State::Off && !live.commands.is_empty());
        if crate::hook::set_hears_commands(&self.home, hears) {
            crate::events::emit(
                &self.sink,
                PLUGIN_HEARS,
                &serde_json::json!({ "hears": hears }),
            );
        }
        let Ok(text) = serde_json::to_string(&self.tools()) else {
            return;
        };
        let path = tools_path(&self.home);
        let Some(parent) = path.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let temporary = path.with_extension("json.tmp");
        if std::fs::write(&temporary, text).is_err() {
            return;
        }
        if std::fs::rename(&temporary, &path).is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
    }

    fn call(&self, request: ToolRequest) {
        // A call for a source this core has never heard of belongs to
        // another core reading the same log, an app and a daemon sharing a
        // home above all: theirs to answer, and nothing to say here.
        if !self.knows(&request.source) {
            return;
        }
        // The tool server names the calling session by its token. A plugin
        // knows sessions by the agent's own id, which the session events
        // carry, so the call names that, or none where it is not known.
        let session = request
            .session
            .as_deref()
            .and_then(|token| self.session_of(token));
        if let Some(session) = &session {
            let key: Key = (request.source.clone(), request.plugin.clone());
            if let Some((_, project)) = self.place_of(session) {
                self.hear_from_if_told(&key, session, &project);
            }
        }
        let message = serde_json::json!({
            "type": "tool",
            "id": request.id,
            "name": request.tool,
            "arguments": request.arguments,
            "project": request.cwd,
            "session": session,
        });
        if let Err(error) = self.send(&request.source, &request.plugin, &message) {
            let _ = crate::show::write_answer(
                &self.home,
                &request.id,
                &Answer {
                    content: None,
                    error: Some(error),
                },
            );
        }
    }

    /// Whether a source is one of this core's own.
    fn knows(&self, source_id: &str) -> bool {
        self.stored
            .lock()
            .expect("plugins lock")
            .sources
            .iter()
            .any(|source| source.id == source_id)
    }

    /// A plugin's answer to a call, written where the tool server waits.
    /// An action's answer is not a tool's: the window hears what went
    /// wrong and nothing else, since an action that has something to show
    /// shows it as rows, a place, a diff, media or a line.
    fn answered(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let Some(id) = message.get("id").and_then(|id| id.as_str()) else {
            return;
        };
        // Content of any shape reaches the agent as text: a string as it
        // is, anything else as the JSON the plugin wrote.
        let text = |value: &serde_json::Value| match value.as_str() {
            Some(text) => text.to_string(),
            None => serde_json::to_string(value).unwrap_or_default(),
        };
        let error = message.get("error").filter(|error| !error.is_null());
        if id.starts_with(PICK_ID) {
            let key: Key = (source_id.to_string(), name.to_string());
            if let (Some(label), Some(error)) = (self.end_pick(id, &key), error) {
                crate::events::emit(
                    &self.sink,
                    PLUGIN_NOTICE,
                    &Notice {
                        source: source_id.to_string(),
                        plugin: name.to_string(),
                        text: crate::show::one_line(&text(error)),
                        command: Some(label),
                    },
                );
            }
            return;
        }
        if self
            .pending
            .lock()
            .expect("plugins lock")
            .remove(id)
            .is_some()
        {
            if let Some(error) = error {
                crate::events::emit(
                    &self.sink,
                    PLUGIN_NOTICE,
                    &Notice {
                        source: source_id.to_string(),
                        plugin: name.to_string(),
                        text: crate::show::one_line(&text(error)),
                        command: None,
                    },
                );
            }
            return;
        }
        let content = match message.get("content") {
            Some(content) if !content.is_null() => text(content),
            _ => String::new(),
        };
        let answer = match message.get("error") {
            Some(error) if !error.is_null() => Answer {
                content: None,
                error: Some(text(error)),
            },
            _ => Answer {
                content: Some(content),
                error: None,
            },
        };
        let _ = crate::show::write_answer(&self.home, id, &answer);
    }

    /// A line from a plugin that is neither its greeting nor an answer:
    /// rows for a section, or one of the asks the agent's own tools make.
    /// A kind nobody knows is left alone.
    fn said(&self, source_id: &str, name: &str, kind: &str, message: &serde_json::Value) {
        match kind {
            "section" => {
                // Rows for a session name it by the agent's id; the window
                // knows it by its token, and rows for a session not running
                // here are for no row the window has.
                let agent_id = message
                    .get("session")
                    .and_then(|session| session.as_str())
                    .map(str::trim)
                    .filter(|session| !session.is_empty());
                let token = match agent_id {
                    Some(id) => match self.token_of(id) {
                        Some(token) => Some(token),
                        None => return,
                    },
                    None => None,
                };
                let hello = self.greeting(source_id, name);
                let Some(section) =
                    checked_section(source_id, name, message, hello.as_ref(), token)
                else {
                    return;
                };
                let key: SectionKey = (
                    source_id.to_string(),
                    name.to_string(),
                    section.section.clone(),
                    section.project.clone(),
                    agent_id.unwrap_or_default().to_string(),
                );
                self.sections
                    .lock()
                    .expect("plugins lock")
                    .insert(key, section.clone());
                self.tell_section(&section);
            }
            "view" => self.viewed(source_id, name, message),
            "palette" => self.paletted(source_id, name, message),
            "view_data" => self.view_data(source_id, name, message),
            "notify"
                if message
                    .get("session")
                    .is_none_or(|session| session.is_null()) =>
            {
                self.notify_asked(source_id, name, message)
            }
            "open" | "diff" | "present" | "notify" => self.requested(kind, message),
            "mark" => self.marked(source_id, name, message),
            "open_url" => self.open_url(source_id, name, message),
            "start" => self.start_asked(source_id, name, message),
            "send" => self.send_asked(source_id, name, message),
            "tell" => self.tell_asked(source_id, name, message),
            _ => {}
        }
    }

    /// One `mark` line from a plugin: its mark on a session's row, or the
    /// mark gone when the line has no icon. A mark on a session not running
    /// here is for no row and is dropped.
    fn marked(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let text = |key: &str| {
            message
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        // The session's own project, whatever the message names, so a
        // session carries one mark of a plugin's.
        let Some(session) = text("session") else {
            return;
        };
        let Some((token, project)) = self.place_of(&session) else {
            return;
        };
        let icon = text("icon").map(|icon| {
            if ICONS.contains(&icon.as_str()) {
                icon
            } else {
                "dot".to_string()
            }
        });
        let key: MarkKey = (
            source_id.to_string(),
            name.to_string(),
            project.clone(),
            session,
        );
        let mark = MarkEvent {
            source: source_id.to_string(),
            plugin: name.to_string(),
            project,
            session: token,
            count: icon.as_ref().and_then(|_| {
                message
                    .get("count")
                    .and_then(|count| count.as_u64())
                    .filter(|count| *count > 0)
                    .map(|count| u32::try_from(count).unwrap_or(u32::MAX))
            }),
            state: icon
                .as_ref()
                .and_then(|_| text("state").filter(|state| STATES.contains(&state.as_str()))),
            label: icon
                .as_ref()
                .and_then(|_| text("label"))
                .map(|label| crate::show::one_line(&label)),
            word: icon
                .as_ref()
                .and_then(|_| short_line(text("word"), WORD_MOST)),
            icon,
        };
        {
            let mut marks = self.marks.lock().expect("plugins lock");
            if mark.icon.is_some() {
                marks.insert(key, mark.clone());
            } else if marks.remove(&key).is_none() {
                return;
            }
        }
        crate::events::emit(&self.sink, PLUGIN_MARK, &mark);
    }

    /// The marks a plugin left go with it, or the marks on a session that
    /// ended: each is told gone and forgotten.
    fn forget_marks(&self, gone: impl Fn(&MarkKey) -> bool) {
        let cleared: Vec<MarkEvent> = {
            let mut marks = self.marks.lock().expect("plugins lock");
            let keys: Vec<MarkKey> = marks.keys().filter(|key| gone(key)).cloned().collect();
            keys.iter().filter_map(|key| marks.remove(key)).collect()
        };
        for mark in cleared {
            crate::events::emit(
                &self.sink,
                PLUGIN_MARK,
                &MarkEvent {
                    icon: None,
                    count: None,
                    state: None,
                    label: None,
                    word: None,
                    ..mark
                },
            );
        }
    }

    /// Spend one answer and keep its destination across the plugin's
    /// asynchronous reply. Only actions, picks and page gestures have ids.
    fn spend(&self, id: &str, plugin: &Key, reply: Reply) -> Option<Destination> {
        let mut acts = self.acts.lock().expect("plugins lock");
        match acts.get_mut(id) {
            Some(act) if act.may(plugin, reply, Instant::now()) => {
                act.spent.push(reply);
                Some(Destination(act.origin.clone()))
            }
            _ => None,
        }
    }

    /// Keeps what the user did that went to a plugin, under its id, and
    /// forgets what is too old to answer.
    fn acted(&self, id: &str, plugin: Key) {
        let mut acts = self.acts.lock().expect("plugins lock");
        let now = Instant::now();
        acts.retain(|_, act| now.duration_since(act.sent) < OPEN_WINDOW);
        let mut act = Act::new(plugin);
        if id.starts_with(PICK_ID) {
            if let Some(origin) = &mut act.origin {
                origin.until = act.sent + self.pick_wait;
            }
        }
        acts.insert(id.to_string(), act);
    }

    fn expect_delivery(&self, plugin: &str, project: &str, target: Target, text: String) -> String {
        let message = uuid::Uuid::new_v4().to_string();
        let mut deliveries = self.deliveries.lock().expect("plugins lock");
        while deliveries.len() >= 2000
            || deliveries
                .front()
                .is_some_and(|d| d.at.elapsed() >= HELD_MOST)
        {
            deliveries.pop_front();
        }
        deliveries.push_back(Delivery {
            message: message.clone(),
            plugin: plugin.into(),
            project: project.into(),
            target,
            text,
            at: Instant::now(),
        });
        message
    }

    /// One `open_url` line from a plugin: a web address for the user's
    /// browser, in answer to something the user did, named by `answers`: an
    /// action, or a message from the plugin's page that came of a click or
    /// a key. Only http and https open, one for each, for 30 seconds at
    /// most after it was sent, so the browser opens when the user asked
    /// something of the plugin and at no other time. A line that names an
    /// action by `action` opens only while that action waits for its
    /// result.
    fn open_url(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let text = |key: &str| {
            message
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let (Some(project), Some(url)) = (text("project"), text("url")) else {
            return;
        };
        if !web_address(url) {
            return;
        }
        let key: Key = (source_id.to_string(), name.to_string());
        let id = match (text("answers"), text("action")) {
            (Some(answers), _) => answers,
            (None, Some(action)) => {
                if self.pending.lock().expect("plugins lock").get(action) != Some(&key) {
                    return;
                }
                action
            }
            (None, None) => return,
        };
        let Some(Destination(origin)) = self.spend(id, &key, Reply::Open) else {
            return;
        };
        self.sink.plugin_reply(
            origin.as_ref(),
            PLUGIN_OPEN_URL,
            serde_json::json!(OpenUrl {
                source: source_id.to_string(),
                plugin: name.to_string(),
                project: project.to_string(),
                url: url.to_string(),
            }),
        );
    }

    /// One `start` line from a plugin: a session it asks to start in an
    /// open project, in answer to something the user did, once for each
    /// and for 30 seconds at most. Nothing starts here: the window asks
    /// the user, and the start it makes on a yes names the request, which
    /// makes the session the plugin's. A prompt, a name or a ref over its
    /// size, or a project not open here, asks nothing.
    fn start_asked(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let text = |key: &str| {
            message
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let (Some(answers), Some(project), Some(prompt)) =
            (text("answers"), text("project"), text("prompt"))
        else {
            return;
        };
        if prompt.len() > PROMPT_MOST {
            return;
        }
        if !self
            .projects
            .lock()
            .expect("plugins lock")
            .iter()
            .any(|open| open == project)
        {
            return;
        }
        let reference = match message.get("ref") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(reference)) if reference.len() <= REF_MOST => {
                Some(reference.clone())
            }
            Some(_) => return,
        };
        let worktree = match message.get("worktree") {
            None | Some(serde_json::Value::Null) => false,
            Some(serde_json::Value::Bool(worktree)) => *worktree,
            Some(_) => return,
        };
        let named = text("name")
            .map(crate::show::one_line)
            .map(|named| named.chars().take(NAME_MOST).collect::<String>())
            .filter(|named| !named.is_empty());
        let purpose = text("purpose")
            .filter(|purpose| PURPOSES.contains(purpose))
            .map(str::to_string);
        let agent = text("agent")
            .filter(|agent| agent.len() <= REF_MOST)
            .map(crate::show::one_line)
            .filter(|agent| !agent.is_empty());
        let key: Key = (source_id.to_string(), name.to_string());
        let Some(Destination(origin)) = self.spend(answers, &key, Reply::Start) else {
            return;
        };
        let request = uuid::Uuid::new_v4().to_string();
        self.owned.lock().expect("plugins lock").insert(
            request.clone(),
            Owned {
                plugin: key,
                project: project.to_string(),
                reference,
                ids: Vec::new(),
                at: epoch_ms(),
            },
        );
        let message = self.expect_delivery(
            name,
            project,
            Target::Started(request.clone()),
            prompt.into(),
        );
        self.sink.plugin_reply(
            origin.as_ref(),
            PLUGIN_START,
            serde_json::json!(StartAsk {
                message,
                source: source_id.to_string(),
                plugin: name.to_string(),
                project: project.to_string(),
                request,
                prompt: prompt.to_string(),
                name: named,
                worktree,
                purpose,
                agent,
            }),
        );
    }

    /// One `send` line from a plugin: a line for a session it started, by
    /// any agent id the session ran under, in answer to something the user
    /// did, once for each and for 30 seconds at most. A session another
    /// started, or the user, or one the plugin's start has not started yet,
    /// is sent nothing, and the plugin hears it as `gone`, as it would of a
    /// session of its own that ended: it learns nothing it did not know. A
    /// line over its size is sent nothing either. The window delivers the
    /// rest, and the plugin hears what came of each as a `sent` line.
    fn send_asked(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let text = |key: &str| {
            message
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let (Some(answers), Some(session), Some(line)) =
            (text("answers"), text("session"), text("text"))
        else {
            return;
        };
        if line.len() > LINE_MOST {
            return;
        }
        let key: Key = (source_id.to_string(), name.to_string());
        let found = self
            .owned
            .lock()
            .expect("plugins lock")
            .iter()
            .find(|(_, owned)| owned.plugin == key && owned.ids.iter().any(|id| id == session))
            .map(|(started, owned)| (started.clone(), owned.project.clone()));
        let Some(Destination(origin)) = self.spend(answers, &key, Reply::Send) else {
            return;
        };
        let Some((started, project)) = found else {
            let _ = self.send(
                source_id,
                name,
                &serde_json::json!({
                    "type": "sent",
                    "answers": answers,
                    "session": session,
                    "outcome": "gone",
                }),
            );
            return;
        };
        let request = uuid::Uuid::new_v4().to_string();
        {
            let mut sending = self.sending.lock().expect("plugins lock");
            let now = Instant::now();
            sending.retain(|_, waiting| now.duration_since(waiting.sent) < SENDING_MOST);
            sending.insert(
                request.clone(),
                Sending {
                    plugin: key,
                    answers: answers.to_string(),
                    session: session.to_string(),
                    sent: now,
                },
            );
        }
        let message = self.expect_delivery(
            name,
            &project,
            Target::Started(started.clone()),
            line.into(),
        );
        self.sink.plugin_reply(
            origin.as_ref(),
            PLUGIN_SEND,
            serde_json::json!(SendAsk {
                message,
                source: source_id.to_string(),
                plugin: name.to_string(),
                project,
                request,
                started,
                session: session.to_string(),
                text: line.to_string(),
            }),
        );
    }

    fn sent(&self, request: &str, outcome: &str) {
        if !SENT.contains(&outcome) {
            return;
        }
        let Some(sending) = self.sending.lock().expect("plugins lock").remove(request) else {
            return;
        };
        let (source_id, name) = &sending.plugin;
        let _ = self.send(
            source_id,
            name,
            &serde_json::json!({
                "type": "sent",
                "answers": sending.answers,
                "session": sending.session,
                "outcome": outcome,
            }),
        );
    }

    /// The plugin heard from a session: kept among its `HEARD_MOST`, on
    /// disk, as the one heard from last, and told to the window, which
    /// keeps a record of its own.
    fn hear_from(&self, plugin: &Key, session: &str, project: &str) {
        if session.is_empty() || session.len() > REF_MOST || !Path::new(project).is_absolute() {
            return;
        }
        let mut heard = self.heard_from.lock().expect("plugins lock");
        let sessions = heard.entry(plugin.clone()).or_default();
        sessions.retain(|one| one.id != session);
        sessions.push(Heard {
            id: session.to_string(),
            project: project.to_string(),
            at: epoch_ms(),
        });
        keep_heard(sessions);
        write_heard(&self.root, &heard);
        drop(heard);
        crate::events::emit(
            &self.sink,
            PLUGIN_HEARD,
            &HeardEvent {
                source: plugin.0.clone(),
                plugin: plugin.1.clone(),
                project: project.to_string(),
                session: session.to_string(),
            },
        );
    }

    /// The same, for a plugin running now that declares `tells`: a plugin
    /// without it keeps no record of who called it.
    fn hear_from_if_told(&self, plugin: &Key, session: &str, project: &str) {
        let tells = self
            .running
            .lock()
            .expect("plugins lock")
            .get(plugin)
            .is_some_and(|live| live.tells);
        if tells {
            self.hear_from(plugin, session, project);
        }
    }

    /// A source removed or added afresh: its plugins heard from no one.
    fn forget_heard(&self, source_id: &str) {
        let mut heard = self.heard_from.lock().expect("plugins lock");
        let had = heard.len();
        heard.retain(|plugin, _| plugin.0 != source_id);
        if heard.len() != had {
            write_heard(&self.root, &heard);
        }
        drop(heard);
        self.told_at
            .lock()
            .expect("plugins lock")
            .retain(|(plugin, _), _| plugin.0 != source_id);
    }

    /// Whether a plugin may tell a session a line now, by `TELL_MOST` and
    /// `TELL_GAP`, and if it may, counts it.
    fn may_tell(&self, plugin: &Key, session: &str, now: Instant) -> bool {
        let mut told_at = self.told_at.lock().expect("plugins lock");
        told_at.retain(|_, times| {
            while times
                .front()
                .is_some_and(|at| now.duration_since(*at) >= TELL_SPAN)
            {
                times.pop_front();
            }
            !times.is_empty()
        });
        let times = told_at
            .entry((plugin.clone(), session.to_string()))
            .or_default();
        if times.len() >= TELL_MOST
            || times
                .back()
                .is_some_and(|at| now.duration_since(*at) < TELL_GAP)
        {
            return false;
        }
        times.push_back(now);
        true
    }

    /// One `tell` line from a plugin: a line for a session it heard from,
    /// unasked. Only a plugin whose manifest declares `tells`, which the
    /// user allowed by turning it on, tells anything, and only a session in
    /// its record of the ones it heard from; any other is answered `gone`,
    /// so the plugin learns nothing it did not know. A line that is empty,
    /// over its size or begins as a command is `refused`, and so is one
    /// past `TELL_MOST` in `TELL_SPAN` or within `TELL_GAP` of the last.
    /// The window delivers the rest, and the plugin hears what came of
    /// each as a `told` line under the id it gave.
    fn tell_asked(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let text = |key: &str| {
            message
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let (Some(id), Some(session)) = (text("id"), text("session")) else {
            return;
        };
        if id.len() > TELL_ID_MOST || session.len() > REF_MOST {
            return;
        }
        let key: Key = (source_id.to_string(), name.to_string());
        let answer = |outcome: &str| {
            let _ = self.send(
                source_id,
                name,
                &serde_json::json!({
                    "type": "told",
                    "id": id,
                    "session": session,
                    "outcome": outcome,
                }),
            );
        };
        let tells = self
            .running
            .lock()
            .expect("plugins lock")
            .get(&key)
            .is_some_and(|live| live.tells);
        let project = tells
            .then(|| {
                self.heard_from
                    .lock()
                    .expect("plugins lock")
                    .get(&key)
                    .and_then(|sessions| sessions.iter().find(|one| one.id == session))
                    .map(|one| one.project.clone())
            })
            .flatten();
        let Some(project) = project else {
            answer("gone");
            return;
        };
        let line = match text("text") {
            Some(line)
                if line.len() <= LINE_MOST && !line.starts_with('/') && !line.starts_with('!') =>
            {
                line
            }
            _ => {
                answer("refused");
                return;
            }
        };
        let now = Instant::now();
        if !self.may_tell(&key, session, now) {
            answer("refused");
            return;
        }
        let request = uuid::Uuid::new_v4().to_string();
        {
            let mut telling = self.telling.lock().expect("plugins lock");
            telling.retain(|_, waiting| {
                now.duration_since(waiting.sent)
                    < if waiting.held {
                        HELD_MOST
                    } else {
                        SENDING_MOST
                    }
            });
            telling.insert(
                request.clone(),
                Telling {
                    plugin: key,
                    id: id.to_string(),
                    session: session.to_string(),
                    sent: now,
                    held: false,
                },
            );
        }
        let message = self.expect_delivery(
            name,
            &project,
            Target::Heard(session.into()),
            format!("From the {name} plugin, not the user: {line}"),
        );
        crate::events::emit(
            &self.sink,
            PLUGIN_TELL,
            &TellAsk {
                message,
                source: source_id.to_string(),
                plugin: name.to_string(),
                project,
                request,
                session: session.to_string(),
                text: line.to_string(),
            },
        );
    }

    /// What came of a plugin's tell, as the window says it. `held` keeps
    /// the request for the word that follows it; any other is the last.
    fn told(&self, request: &str, outcome: &str) {
        if !TOLD.contains(&outcome) {
            return;
        }
        let said = {
            let mut telling = self.telling.lock().expect("plugins lock");
            if outcome == "held" {
                telling.get_mut(request).map(|waiting| {
                    waiting.held = true;
                    waiting.sent = Instant::now();
                    (
                        waiting.plugin.clone(),
                        waiting.id.clone(),
                        waiting.session.clone(),
                    )
                })
            } else {
                telling
                    .remove(request)
                    .map(|waiting| (waiting.plugin, waiting.id, waiting.session))
            }
        };
        let Some(((source_id, name), id, session)) = said else {
            return;
        };
        let _ = self.send(
            &source_id,
            &name,
            &serde_json::json!({
                "type": "told",
                "id": id,
                "session": session,
                "outcome": outcome,
            }),
        );
    }

    /// A start that began a session takes its place among its plugin's
    /// `OWNED_MOST`; one that began none, or whose row was closed for
    /// good, is the plugin's no longer.
    fn start_settled(&self, request: &str, started: bool) {
        let mut owned = self.owned.lock().expect("plugins lock");
        let changed = if started {
            let plugin = owned.get(request).map(|entry| entry.plugin.clone());
            plugin.is_some_and(|plugin| make_room(&mut owned, &plugin, request))
        } else {
            owned.remove(request).is_some()
        };
        if changed {
            write_owned(&self.root, &owned);
        }
    }

    fn view_message(
        &self,
        source_id: &str,
        name: &str,
        project: &str,
        payload: &serde_json::Value,
        acted: bool,
    ) -> Result<(), String> {
        let mut message = serde_json::json!({
            "type": "view_message",
            "project": project,
            "payload": payload,
        });
        let id = acted.then(|| uuid::Uuid::new_v4().to_string());
        if let Some(id) = &id {
            message["id"] = serde_json::json!(id);
            self.acted(id, (source_id.to_string(), name.to_string()));
        }
        let sent = self.send(source_id, name, &message);
        if let (Err(_), Some(id)) = (&sent, &id) {
            self.acts.lock().expect("plugins lock").remove(id);
        }
        sent
    }

    /// The room a plugin's view asks for and the directory its pages come
    /// from, or None when the manifest declares no view.
    fn declared_view(&self, source_id: &str, name: &str) -> Option<(PathBuf, String)> {
        let source = self.stored_source(source_id).ok()?;
        let dir = self.dir_of(&source);
        let declared = read_manifest(&dir, &Self::vars())
            .ok()?
            .into_iter()
            .find(|declared| declared.name == name)?;
        let width = match declared.view.as_deref() {
            Some("full") => "full",
            Some(_) => "wide",
            None => return None,
        };
        Some((dir.join(&declared.path), width.to_string()))
    }

    /// One `view` line from a plugin: the page for one project, inline or
    /// from a file of the plugin's own directory. The latest page per
    /// project is kept, so what the plugin leaves in the viewer goes with
    /// it.
    fn viewed(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let text = |key: &str| {
            message
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let Some(project) = text("project") else {
            return;
        };
        let Some((dir, width)) = self.declared_view(source_id, name) else {
            return;
        };
        let html = match message.get("html").and_then(|value| value.as_str()) {
            Some(html) => html.to_string(),
            None => {
                let Some(path) = text("path").and_then(|path| page_path(&dir, path)) else {
                    return;
                };
                let Ok(html) = std::fs::read_to_string(path) else {
                    return;
                };
                html
            }
        };
        let view = ViewEvent {
            source: source_id.to_string(),
            plugin: name.to_string(),
            project: project.to_string(),
            width,
            html,
            open: message
                .get("open")
                .and_then(|value| value.as_bool())
                .unwrap_or(false),
        };
        let key: ViewKey = (
            source_id.to_string(),
            name.to_string(),
            view.project.clone(),
        );
        self.views
            .lock()
            .expect("plugins lock")
            .insert(key, view.clone());
        crate::events::emit(&self.sink, PLUGIN_VIEW, &view);
    }

    /// One `view_data` line from a plugin: a message for the page it has
    /// for a project, which is of use while the page is open and is kept
    /// nowhere.
    fn view_data(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let project = message
            .get("project")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .unwrap_or_default();
        if project.is_empty() {
            return;
        }
        crate::events::emit(
            &self.sink,
            PLUGIN_VIEW_DATA,
            &ViewData {
                source: source_id.to_string(),
                plugin: name.to_string(),
                project: project.to_string(),
                data: message
                    .get("data")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null),
            },
        );
    }

    /// The page a plugin left in the viewer goes with it: every project it
    /// had one for is told of an empty page and forgotten.
    fn forget_views(&self, source_id: &str, name: &str) {
        let gone: Vec<ViewEvent> = {
            let mut views = self.views.lock().expect("plugins lock");
            let keys: Vec<ViewKey> = views
                .keys()
                .filter(|(source, plugin, _)| source == source_id && plugin == name)
                .cloned()
                .collect();
            keys.iter().filter_map(|key| views.remove(key)).collect()
        };
        for view in gone {
            crate::events::emit(
                &self.sink,
                PLUGIN_VIEW,
                &ViewEvent {
                    html: String::new(),
                    open: false,
                    ..view
                },
            );
        }
    }

    /// One `palette` line from a plugin: its whole list of commands for the
    /// palette in one project, which takes the place of the last. A command
    /// the manifest does not declare, or with no label fit to show, is
    /// dropped, and so is one whose label another of the plugin's took
    /// first. The app's own commands are kept from imitation by the window,
    /// which knows them.
    fn paletted(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let Some(project) = message
            .get("project")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|project| !project.is_empty())
        else {
            return;
        };
        let key: Key = (source_id.to_string(), name.to_string());
        let Some(declared) = self
            .running
            .lock()
            .expect("plugins lock")
            .get(&key)
            .map(|live| live.palette.clone())
        else {
            return;
        };
        let mut commands: Vec<PaletteCommand> = Vec::new();
        for command in message
            .get("commands")
            .and_then(|commands| commands.as_array())
            .into_iter()
            .flatten()
        {
            let id = command
                .get("id")
                .and_then(|id| id.as_str())
                .unwrap_or_default();
            if !declared.iter().any(|known| known == id) {
                continue;
            }
            let Some(label) = command
                .get("label")
                .and_then(|label| label.as_str())
                .and_then(palette_label)
            else {
                continue;
            };
            let taken = commands
                .iter()
                .any(|kept| kept.id == id || kept.label.to_lowercase() == label.to_lowercase());
            if !taken && commands.len() < PALETTE_MOST {
                commands.push(PaletteCommand {
                    id: id.to_string(),
                    label,
                });
            }
        }
        let event = PaletteEvent {
            source: source_id.to_string(),
            plugin: name.to_string(),
            project: project.to_string(),
            commands,
        };
        let place: ViewKey = (key.0, key.1, event.project.clone());
        {
            // Checked under the palettes' lock, so a project closed while
            // this line is read has its commands taken away after it.
            let mut palettes = self.palettes.lock().expect("plugins lock");
            if !self
                .projects
                .lock()
                .expect("plugins lock")
                .iter()
                .any(|open| open == project)
            {
                return;
            }
            if palettes.get(&place) == Some(&event) {
                return;
            }
            if event.commands.is_empty() {
                if palettes.remove(&place).is_none() {
                    return;
                }
            } else {
                palettes.insert(place, event.clone());
            }
        }
        crate::events::emit(&self.sink, PLUGIN_PALETTE, &event);
    }

    /// The commands a plugin left in the palette go with it: every project
    /// it had some for is told of none and forgotten.
    fn forget_palettes(&self, source_id: &str, name: &str) {
        self.forget_palettes_where(|(source, plugin, _)| source == source_id && plugin == name);
    }

    /// The commands plugins left in the palette for a project that closed
    /// go with it.
    fn forget_palettes_in(&self, project: &str) {
        self.forget_palettes_where(|(_, _, open)| open == project);
    }

    /// Every palette whose place `gone` names is told of no commands and
    /// forgotten.
    fn forget_palettes_where(&self, gone: impl Fn(&ViewKey) -> bool) {
        let gone: Vec<PaletteEvent> = {
            let mut palettes = self.palettes.lock().expect("plugins lock");
            let keys: Vec<ViewKey> = palettes.keys().filter(|key| gone(key)).cloned().collect();
            keys.iter().filter_map(|key| palettes.remove(key)).collect()
        };
        for palette in gone {
            crate::events::emit(
                &self.sink,
                PLUGIN_PALETTE,
                &PaletteEvent {
                    commands: Vec::new(),
                    ..palette
                },
            );
        }
    }

    /// The palette commands of `plugin` still waiting for a result are
    /// answered by no one now: each is forgotten, and the window told why.
    fn drop_picks(&self, plugin: &Key, why: &str) {
        let dropped: Vec<String> = {
            let mut picks = self.picks.lock().expect("plugins lock");
            let ids: Vec<String> = picks
                .iter()
                .filter(|(_, (key, _))| key == plugin)
                .map(|(id, _)| id.clone())
                .collect();
            ids.iter()
                .filter_map(|id| self.forget_pick(&mut picks, id))
                .map(|(_, label)| label)
                .collect()
        };
        for label in dropped {
            self.tell_pick(plugin, label, why);
        }
    }

    /// Ends the pick `id` of `plugin` with its result, and gives its label
    /// if it was still waiting. Once its result is in, the plugin can no
    /// longer act on the pick. A result that comes for a pick already over,
    /// or from another plugin, ends nothing.
    fn end_pick(&self, id: &str, plugin: &Key) -> Option<String> {
        let mut picks = self.picks.lock().expect("plugins lock");
        if picks.get(id).is_none_or(|(key, _)| key != plugin) {
            return None;
        }
        self.forget_pick(&mut picks, id).map(|(_, label)| label)
    }

    /// Forgets the pick `id` with what it may still do: nothing waits for
    /// its result, and the plugin can no longer act on it.
    fn forget_pick(
        &self,
        picks: &mut HashMap<String, (Key, String)>,
        id: &str,
    ) -> Option<(Key, String)> {
        let pick = picks.remove(id)?;
        self.pending.lock().expect("plugins lock").remove(id);
        self.acts.lock().expect("plugins lock").remove(id);
        Some(pick)
    }

    fn tell_pick(&self, plugin: &Key, label: String, why: &str) {
        crate::events::emit(
            &self.sink,
            PLUGIN_NOTICE,
            &Notice {
                source: plugin.0.clone(),
                plugin: plugin.1.clone(),
                text: format!("the {} plugin {why}", plugin.1),
                command: Some(label),
            },
        );
    }

    /// What a running plugin said of itself as it came up, which is where
    /// the order of its sections is written down.
    fn greeting(&self, source_id: &str, name: &str) -> Option<Hello> {
        self.running
            .lock()
            .expect("plugins lock")
            .get(&(source_id.to_string(), name.to_string()))
            .and_then(|live| live.hello.clone())
    }

    fn tell_section(&self, section: &SectionEvent) {
        crate::events::emit(&self.sink, PLUGIN_SECTION, section);
    }

    /// The rows a plugin left on the tree go with it: every section it had
    /// is told empty and forgotten.
    fn forget_sections(&self, source_id: &str, name: &str) {
        self.forget_marks(|(source, plugin, _, _)| source == source_id && plugin == name);
        self.drop_sections(|(source, plugin, _, _, _)| source == source_id && plugin == name);
    }

    /// Tells each kept section the test picks empty, and forgets it.
    fn drop_sections(&self, gone: impl Fn(&SectionKey) -> bool) {
        let gone: Vec<SectionEvent> = {
            let mut sections = self.sections.lock().expect("plugins lock");
            let keys: Vec<SectionKey> = sections.keys().filter(|key| gone(key)).cloned().collect();
            keys.iter().filter_map(|key| sections.remove(key)).collect()
        };
        for section in gone {
            self.tell_section(&SectionEvent {
                rows: Vec::new(),
                actions: Vec::new(),
                detail: None,
                ..section
            });
        }
    }

    /// One `notify` line that names no session: the plugin's own
    /// notification, for a project open here. Its text is one line of
    /// 120 characters at most, with no character that shows nothing or
    /// moves others (`unseen`), and a text left empty asks for none; a
    /// target over its size is none. Past `NOTIFY_MOST` in `NOTIFY_SPAN` a
    /// plugin's line is dropped.
    fn notify_asked(&self, source_id: &str, name: &str, message: &serde_json::Value) {
        let text = |key: &str| {
            message
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let (Some(project), Some(said)) = (text("project"), text("text")) else {
            return;
        };
        // Whitespace stays for `one_line` to make single spaces of.
        let seen: String = said
            .chars()
            .filter(|c| c.is_whitespace() || !unseen(*c))
            .collect();
        let line = crate::show::one_line(&seen);
        if line.is_empty() {
            return;
        }
        if !self
            .projects
            .lock()
            .expect("plugins lock")
            .iter()
            .any(|open| open == project)
        {
            return;
        }
        let target = text("target")
            .filter(|target| target.len() <= TARGET_MOST)
            .map(str::to_string);
        {
            let now = Instant::now();
            let mut notifying = self.notifying.lock().expect("plugins lock");
            let times = notifying
                .entry((source_id.to_string(), name.to_string()))
                .or_default();
            while times
                .front()
                .is_some_and(|at| now.duration_since(*at) >= NOTIFY_SPAN)
            {
                times.pop_front();
            }
            if times.len() >= NOTIFY_MOST {
                return;
            }
            times.push_back(now);
        }
        crate::events::emit(
            &self.sink,
            PLUGIN_NOTIFY,
            &Notified {
                source: source_id.to_string(),
                plugin: name.to_string(),
                project: project.to_string(),
                text: line,
                target,
            },
        );
    }

    /// What the agent's own tools ask for, asked for by a plugin: a place
    /// to open, a file's diff, media, or a line for a session's row. A
    /// path is taken from the project, which is where the plugin looks.
    fn requested(&self, kind: &str, message: &serde_json::Value) {
        let text = |key: &str| {
            message
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        let Some(project) = text("project") else {
            return;
        };
        let root = PathBuf::from(&project);
        let absolute = |path: &str| {
            crate::show::resolve(&root, path)
                .to_string_lossy()
                .to_string()
        };
        match kind {
            "open" => {
                let Some(path) = text("path") else {
                    return;
                };
                let line = |key: &str, fallback: u64| {
                    message
                        .get(key)
                        .and_then(|value| value.as_u64())
                        .unwrap_or(fallback)
                        .clamp(1, u32::MAX as u64) as u32
                };
                let from = line("from", 1);
                crate::events::emit(
                    &self.sink,
                    SHOW_REQUEST,
                    &ShowRequest {
                        path: absolute(&path),
                        from,
                        to: line("to", from as u64).max(from),
                        note: text("note"),
                        cwd: project,
                        session: None,
                        root: None,
                    },
                );
            }
            "diff" => {
                let Some(path) = text("path") else {
                    return;
                };
                crate::events::emit(
                    &self.sink,
                    DIFF_REQUEST,
                    &DiffRequest {
                        path: absolute(&path),
                        note: text("note"),
                        cwd: project,
                        session: None,
                        root: None,
                        commit: None,
                    },
                );
            }
            "present" => {
                let files: Vec<String> = message
                    .get("files")
                    .and_then(|files| files.as_array())
                    .map(|files| {
                        files
                            .iter()
                            .filter_map(|file| file.as_str())
                            .map(str::trim)
                            .filter(|file| !file.is_empty())
                            .map(absolute)
                            .collect()
                    })
                    .unwrap_or_default();
                if files.is_empty() {
                    return;
                }
                crate::events::emit(
                    &self.sink,
                    PRESENT_REQUEST,
                    &PresentRequest {
                        files,
                        caption: text("caption"),
                        cwd: project,
                        session: None,
                    },
                );
            }
            "notify" => {
                let Some(said) = text("text") else {
                    return;
                };
                let line = crate::show::one_line(&said);
                if line.is_empty() {
                    return;
                }
                // The plugin names the session by the agent's own id, as
                // the session events give it; the window knows a session
                // only by its token, so the line names that, or none.
                crate::events::emit(
                    &self.sink,
                    NOTIFY_REQUEST,
                    &NotifyRequest {
                        text: line,
                        cwd: project,
                        session: text("session").and_then(|id| self.token_of(&id)),
                    },
                );
            }
            _ => {}
        }
    }

    /// Hands an action to the plugin and comes back: the answer, if it is
    /// an error, reaches the window as a notice.
    #[allow(clippy::too_many_arguments)]
    fn action(
        &self,
        source_id: &str,
        name: &str,
        section: &str,
        action: &str,
        row: Option<&str>,
        input: &serde_json::Value,
        project: &str,
        session: Option<&str>,
    ) -> Result<(), String> {
        let id = uuid::Uuid::new_v4().to_string();
        let mut message = serde_json::json!({
            "type": "action",
            "id": id,
            "section": section,
            "action": action,
            "row": row,
            "input": input,
            "project": project,
        });
        // The window names a session by its token; the plugin hears the
        // agent's id, as its session lines give it.
        let key: Key = (source_id.to_string(), name.to_string());
        if let Some(session) = session.and_then(|token| self.session_of(token)) {
            self.hear_from_if_told(&key, &session, project);
            message["session"] = serde_json::Value::String(session);
        }
        self.pending
            .lock()
            .expect("plugins lock")
            .insert(id.clone(), key.clone());
        self.acted(&id, key);
        if let Err(error) = self.send(source_id, name, &message) {
            self.pending.lock().expect("plugins lock").remove(&id);
            self.acts.lock().expect("plugins lock").remove(&id);
            return Err(error);
        }
        Ok(())
    }

    /// Tells the plugin a command of its was picked in the palette, and
    /// comes back: the plugin answers it as it answers an action, and may
    /// open a web address, ask to start a session or open its page for it.
    /// A command the plugin does not have in the project, or a plugin that
    /// is not running, is an error at once; a result that has not come in
    /// `PICK_WAIT` is told as the plugin's silence, and one with an error
    /// as what the plugin said.
    fn pick(
        self: &Arc<Self>,
        source_id: &str,
        name: &str,
        command: &str,
        project: &str,
        session: Option<&str>,
    ) -> Result<(), String> {
        let key: Key = (source_id.to_string(), name.to_string());
        let not_running = || format!("the {name} plugin is not running");
        if !self
            .running
            .lock()
            .expect("plugins lock")
            .contains_key(&key)
        {
            return Err(not_running());
        }
        let label = self
            .palettes
            .lock()
            .expect("plugins lock")
            .get(&(key.0.clone(), key.1.clone(), project.to_string()))
            .and_then(|palette| palette.commands.iter().find(|c| c.id == command))
            .map(|c| c.label.clone())
            .ok_or_else(|| format!("the {name} plugin has no such command here"))?;
        let id = format!("{PICK_ID}{}", uuid::Uuid::new_v4().simple());
        let mut message = serde_json::json!({
            "type": "pick",
            "id": id,
            "command": command,
            "project": project,
        });
        if let Some(session) = session.and_then(|token| self.session_of(token)) {
            message["session"] = serde_json::Value::String(session);
        }
        {
            let mut picks = self.picks.lock().expect("plugins lock");
            picks.insert(id.clone(), (key.clone(), label));
            self.pending
                .lock()
                .expect("plugins lock")
                .insert(id.clone(), key.clone());
            self.acted(&id, key);
        }
        // A plugin that cannot be written to has stopped, whether or not
        // its exit has been seen yet.
        if self.send(source_id, name, &message).is_err() {
            self.forget_pick(&mut self.picks.lock().expect("plugins lock"), &id);
            return Err(not_running());
        }
        let plugins = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(plugins.pick_wait);
            let silent = plugins.forget_pick(&mut plugins.picks.lock().expect("plugins lock"), &id);
            if let Some((plugin, label)) = silent {
                plugins.tell_pick(&plugin, label, "did not answer");
            }
        });
        Ok(())
    }

    fn set_projects(&self, paths: Vec<String>) {
        let changes: Vec<(&str, String)> = {
            let mut projects = self.projects.lock().expect("plugins lock");
            let mut changes = Vec::new();
            for path in &paths {
                if !projects.contains(path) {
                    changes.push(("opened", path.clone()));
                }
            }
            for path in projects.iter() {
                if !paths.contains(path) {
                    changes.push(("closed", path.clone()));
                }
            }
            *projects = paths;
            changes
        };
        for (_, path) in changes.iter().filter(|(event, _)| *event == "closed") {
            self.forget_palettes_in(path);
        }
        for (event, path) in changes {
            self.broadcast(&serde_json::json!({
                "type": "project",
                "event": event,
                "path": path,
            }));
        }
    }

    fn tree_moved(&self, root: &str) {
        let projects = self.projects.lock().expect("plugins lock").clone();
        for project in projects.into_iter().filter(|project| inside(root, project)) {
            self.broadcast(&serde_json::json!({ "type": "tree", "project": project }));
        }
    }

    /// The agent's own id for the session the tools name by this token,
    /// when a session this core started has both.
    fn session_of(&self, token: &str) -> Option<String> {
        self.ptys
            .lock()
            .expect("plugins lock")
            .values()
            .find(|pty| pty.token.as_deref() == Some(token))
            .and_then(|pty| pty.session.clone())
    }

    /// The token the tools of the session with this agent id name it by,
    /// when a session this core started has both. An id two running
    /// sessions were given different tokens under names neither.
    fn token_of(&self, session: &str) -> Option<String> {
        let ptys = self.ptys.lock().expect("plugins lock");
        let mut tokens = ptys
            .values()
            .filter(|pty| pty.session.as_deref() == Some(session))
            .filter_map(|pty| pty.token.clone());
        let token = tokens.next()?;
        tokens.all(|other| other == token).then_some(token)
    }

    /// The token and the project of the session with this agent id, by the
    /// same rule as `token_of`.
    fn place_of(&self, session: &str) -> Option<(String, String)> {
        let ptys = self.ptys.lock().expect("plugins lock");
        let mut places = ptys
            .values()
            .filter(|pty| pty.session.as_deref() == Some(session))
            .filter_map(|pty| Some((pty.token.clone()?, pty.project.clone())));
        let place = places.next()?;
        places.all(|other| other == place).then_some(place)
    }

    fn session_started(&self, pty_id: &str, started: Started) {
        let pty = Pty {
            session: started.session.map(str::to_string),
            token: started.token.map(str::to_string),
            project: started.project.to_string(),
            cwd: started.cwd.to_string(),
            name: name_told(started.name),
            starter: started.starter.map(str::to_string),
            continues: other_session(started.continues, started.session),
            worktree: started.worktree,
            branch: started
                .branch
                .filter(|branch| started.worktree && !branch.is_empty())
                .map(str::to_string),
            by: started
                .by
                .filter(|request| self.owns(request, started.project))
                .map(str::to_string),
        };
        let line = session_line("started", &pty);
        if let (Some(request), Some(session)) = (&pty.by, &pty.session) {
            self.own(request, session);
        }
        let by = pty.by.clone();
        let _lining = self.lining.lock().expect("plugins lock");
        self.ptys
            .lock()
            .expect("plugins lock")
            .insert(pty_id.to_string(), pty);
        if let Some(line) = line {
            self.tell_session(&line, by.as_deref());
        }
    }

    /// Whether `request` is a plugin's start the user may have allowed, in
    /// this project.
    fn owns(&self, request: &str, project: &str) -> bool {
        self.owned
            .lock()
            .expect("plugins lock")
            .get(request)
            .is_some_and(|owned| owned.project == project)
    }

    /// The session runs under this id for the plugin whose start it is, so
    /// a line the plugin sends by it reaches it, after a restart as well.
    fn own(&self, request: &str, session: &str) {
        if session.is_empty() {
            return;
        }
        let mut owned = self.owned.lock().expect("plugins lock");
        let Some(entry) = owned.get_mut(request) else {
            return;
        };
        entry.ids.retain(|id| id != session);
        entry.ids.push(session.to_string());
        keep_last(&mut entry.ids);
        entry.at = epoch_ms();
        write_owned(&self.root, &owned);
    }

    /// Tells every plugin a line about a session. The plugin the session
    /// is a start of hears it with the ref it gave that start, which no
    /// other plugin is shown.
    fn tell_session(&self, line: &serde_json::Value, by: Option<&str>) {
        let owner = by.and_then(|request| {
            let owned = self.owned.lock().expect("plugins lock");
            let owned = owned.get(request)?;
            let reference = owned.reference.clone()?;
            Some((owned.plugin.clone(), reference))
        });
        let Some((plugin, reference)) = owner else {
            self.broadcast(line);
            return;
        };
        let stdins: Vec<(bool, Arc<Mutex<ChildStdin>>)> = {
            let running = self.running.lock().expect("plugins lock");
            running
                .iter()
                .filter(|(_, live)| matches!(live.state, State::Starting | State::Running))
                .map(|(key, live)| (key == &plugin, Arc::clone(&live.stdin)))
                .collect()
        };
        let mut theirs = line.clone();
        theirs["ref"] = serde_json::json!(reference);
        for (own, stdin) in stdins {
            if let Ok(mut stdin) = stdin.lock() {
                let _ = writeln!(stdin, "{}", if own { &theirs } else { line });
                let _ = stdin.flush();
            }
        }
    }

    fn session_told(&self, project: &str, news: &SessionNews, branch: Option<&str>) -> Vec<String> {
        if news.id.is_empty() {
            return Vec::new();
        }
        let name = name_told(news.name.as_deref());
        let starter = news
            .starter
            .clone()
            .filter(|starter| !starter.trim().is_empty());
        let continues = other_session(news.continues.as_deref(), Some(&news.id));
        let _lining = self.lining.lock().expect("plugins lock");
        let mut on = Vec::new();
        let mut lines = Vec::new();
        {
            let mut ptys = self.ptys.lock().expect("plugins lock");
            for (pty_id, pty) in ptys.iter_mut() {
                if pty.session.as_deref() != Some(news.id.as_str()) {
                    continue;
                }
                on.push(pty_id.clone());
                let renamed = pty.name != name;
                let moved = starter.is_some() && pty.starter != starter;
                let went_on = continues.is_some() && pty.continues != continues;
                if renamed {
                    pty.name.clone_from(&name);
                }
                if moved {
                    pty.starter.clone_from(&starter);
                }
                if went_on {
                    pty.continues.clone_from(&continues);
                }
                if renamed || moved || went_on {
                    lines.extend(session_line("started", pty).map(|line| (line, pty.by.clone())));
                }
            }
        }
        if let Some(ended) = news.ended.as_ref().filter(|_| on.is_empty()) {
            let pty = Pty {
                session: Some(news.id.clone()),
                token: None,
                project: project.to_string(),
                cwd: ended.cwd.clone(),
                name,
                starter,
                continues,
                worktree: branch.is_some(),
                branch: branch.map(str::to_string),
                by: None,
            };
            lines.extend(session_line("ended", &pty).map(|line| (line, None)));
        }
        for (line, by) in lines {
            self.tell_session(&line, by.as_deref());
        }
        on
    }

    fn session_identified(&self, pty_id: &str, session: &str) {
        let _lining = self.lining.lock().expect("plugins lock");
        let line = {
            let mut ptys = self.ptys.lock().expect("plugins lock");
            let Some(pty) = ptys.get_mut(pty_id) else {
                return;
            };
            if pty.session.is_some() {
                return;
            }
            pty.session = Some(session.to_string());
            (session_line("started", pty), pty.by.clone())
        };
        let (line, by) = line;
        if let Some(request) = &by {
            self.own(request, session);
        }
        if let Some(line) = line {
            self.tell_session(&line, by.as_deref());
        }
    }

    /// A pty ended: the plugins hear the session ended, and what they put
    /// on it, its sections and its marks, goes with it unless another pty
    /// still runs the session.
    fn session_ended(&self, pty_id: &str) {
        let _lining = self.lining.lock().expect("plugins lock");
        let (gone, still) = {
            let mut ptys = self.ptys.lock().expect("plugins lock");
            let gone = ptys.remove(pty_id);
            let still = gone
                .as_ref()
                .and_then(|pty| pty.session.as_ref())
                .is_some_and(|id| {
                    ptys.values()
                        .any(|other| other.session.as_ref() == Some(id))
                });
            (gone, still)
        };
        let Some(pty) = gone else {
            return;
        };
        let Some(line) = session_line("ended", &pty) else {
            return;
        };
        self.tell_session(&line, pty.by.as_deref());
        if still {
            return;
        }
        let Some(id) = pty.session.filter(|id| !id.is_empty()) else {
            return;
        };
        self.drop_sections(|(_, _, _, _, session)| session == &id);
        self.forget_marks(|(_, _, _, session)| session == &id);
    }

    fn command_ran(&self, ran: Ran) {
        let (session, project, cwd) = {
            let ptys = self.ptys.lock().expect("plugins lock");
            let pty = match ran.pty {
                Some(id) => ptys.get(id),
                None => ran.session.and_then(|session| {
                    ptys.values()
                        .find(|pty| pty.session.as_deref() == Some(session))
                }),
            };
            let Some(pty) = pty else {
                return;
            };
            let Some(session) = pty.session.clone().filter(|id| !id.is_empty()) else {
                return;
            };
            let cwd = ran
                .cwd
                .filter(|cwd| !cwd.is_empty())
                .map_or_else(|| pty.cwd.clone(), str::to_string);
            (session, pty.project.clone(), cwd)
        };
        let parts = command_parts(ran.command);
        let listening: Vec<Listener> = {
            let running = self.running.lock().expect("plugins lock");
            running
                .iter()
                .filter(|(_, live)| matches!(live.state, State::Starting | State::Running))
                .filter_map(|(key, live)| {
                    let heard: Vec<usize> = (0..parts.len())
                        .filter(|at| runs(&parts[*at], &live.commands))
                        .collect();
                    (!heard.is_empty())
                        .then(|| (key.clone(), live.tells, Arc::clone(&live.stdin), heard))
                })
                .collect()
        };
        if listening.is_empty() {
            return;
        }
        if !ran.call.is_empty() {
            let mut told = self.told.lock().expect("plugins lock");
            let key = (session.clone(), ran.call.to_string());
            if told.contains(&key) {
                return;
            }
            if told.len() == COMMANDS_TOLD {
                told.pop_front();
            }
            told.push_back(key);
        }
        for (key, tells, stdin, heard) in listening {
            if tells {
                self.hear_from(&key, &session, &project);
            }
            for at in heard {
                let output = output_of(&parts, at, ran.output).map(output_end);
                let message = serde_json::json!({
                    "type": "command",
                    "project": project,
                    "session": session,
                    "cwd": cwd,
                    "command": parts[at].text,
                    "ok": ran.ok,
                    "output": output.map(|(output, _)| output),
                    "truncated": output.is_some_and(|(_, cut)| cut || ran.truncated),
                    "withheld": output.is_none(),
                });
                if let Ok(mut stdin) = stdin.lock() {
                    let _ = writeln!(stdin, "{message}");
                    let _ = stdin.flush();
                }
            }
        }
    }

    /// Writes a line to every plugin whose process is up.
    fn broadcast(&self, message: &serde_json::Value) {
        let stdins: Vec<Arc<Mutex<ChildStdin>>> = {
            let running = self.running.lock().expect("plugins lock");
            running
                .values()
                .filter(|live| matches!(live.state, State::Starting | State::Running))
                .map(|live| Arc::clone(&live.stdin))
                .collect()
        };
        for stdin in stdins {
            if let Ok(mut stdin) = stdin.lock() {
                let _ = writeln!(stdin, "{message}");
                let _ = stdin.flush();
            }
        }
    }

    fn send(&self, source_id: &str, name: &str, message: &serde_json::Value) -> Result<(), String> {
        let stdin = {
            let running = self.running.lock().expect("plugins lock");
            let live = running
                .get(&(source_id.to_string(), name.to_string()))
                .ok_or("the plugin is not running")?;
            Arc::clone(&live.stdin)
        };
        let mut stdin = stdin.lock().map_err(|_| "the plugin's input is poisoned")?;
        writeln!(stdin, "{message}").map_err(|e| format!("could not write to the plugin: {e}"))?;
        stdin.flush().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    // The fixtures that run a shell script are unix only, and so are the
    // tests that use them; what only they use is unused on Windows.
    #![allow(dead_code)]
    use super::*;
    use crate::events::testing::Recorder;
    use crate::scratch::Scratch;

    /// A session starting in its project's own folder, started by no one.
    fn started<'a>(
        session: Option<&'a str>,
        token: Option<&'a str>,
        project: &'a str,
    ) -> Started<'a> {
        Started {
            session,
            token,
            project,
            cwd: project,
            name: None,
            starter: None,
            continues: None,
            worktree: false,
            branch: None,
            by: None,
        }
    }

    fn vars() -> HashMap<String, String> {
        HashMap::from([(
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_default(),
        )])
    }

    /// A core with no source offered out of the box, so a test sees the
    /// sources it adds and nothing else.
    fn plugins_at(home: &Path, sink: Arc<dyn Sink>) -> Plugins {
        Plugins::with_known(home, sink, Vec::new())
    }

    fn source_with(manifest: &str, name: &str) -> Scratch {
        let dir = Scratch::new(&format!("plugins-{name}"));
        std::fs::create_dir_all(dir.join("github")).unwrap();
        std::fs::write(dir.join("github/main.sh"), "#!/bin/sh\n").unwrap();
        std::fs::write(dir.join(MANIFEST), manifest).unwrap();
        dir
    }

    /// A plugin that says its rows, points at a place, leaves a line, and
    /// answers an action with what went wrong.
    #[cfg(unix)]
    const SECTIONS: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"board","version":"1.0.0","sections":[{"id":"checks"},{"id":"pull-request"}]}'
echo '{"type":"section","id":"pull-request","title":"Pull request","detail":"main, 2 ahead","folded":true,"project":"PROJECT","rows":[{"id":"lint","label":"lint","detail":"3 of 4","state":"ok","actions":[{"id":"open","label":"Open"}],"default":"open"},{"id":"","label":"nothing"}],"actions":[{"id":"refresh","label":"Refresh","input":[{"id":"branch","label":"Branch","kind":"text"}]}]}'
echo '{"type":"open","project":"PROJECT","path":"github/main.sh","from":3,"to":5,"note":"here"}'
echo '{"type":"notify","project":"PROJECT","session":"s-1","text":"   needs   a   key   "}'
echo '{"type":"whatever","project":"PROJECT"}'
while IFS= read -r line; do
  case "$line" in
    *'"type":"stop"'*) exit 0;;
    *'"type":"action"'*)
      id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
      printf '{"type":"result","id":"%s","error":"gh is not logged in"}\n' "$id"
      ;;
  esac
done
"#;

    /// A plugin that puts commands in the palette, some of them not fit
    /// to show, writes down every line it hears, and answers a pick by
    /// opening a web address, with what went wrong, or not at all.
    #[cfg(unix)]
    const PALETTE: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"board","version":"1.0.0"}'
echo '{"type":"palette","commands":[{"id":"overview","label":"No project"}]}'
printf '%s\n' '{"type":"palette","project":"PROJECT","commands":[{"id":"overview","label":"  Pull\trequest   overview "},{"id":"checks","label":"Checks"},{"id":"refresh","label":"Refresh\u202e checks"},{"id":"long","label":"LONG"},{"id":"lower","label":"lowercase"},{"id":"other","label":"Not declared"},{"id":"checks","label":"Checks again"},{"id":"twin","label":"CHECKS"}]}'
while IFS= read -r line; do
  printf '%s\n' "$line" >> received.txt
  case "$line" in
    *'"type":"stop"'*) exit 0;;
    *'"type":"pick"'*)
      id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
      case "$line" in
        *'"command":"overview"'*)
          printf '{"type":"open_url","project":"PROJECT","answers":"%s","url":"https://example.com/pulls"}\n' "$id"
          printf '{"type":"result","id":"%s"}\n' "$id"
          ;;
        *'"command":"checks"'*)
          printf '{"type":"result","id":"%s","error":"gh is not\\nlogged in"}\n' "$id"
          ;;
      esac
      ;;
  esac
done
"#;

    /// A plugin that puts commands in the palette for an open project and
    /// for one that is not, then answers a pick late, both at once in the
    /// other order, or by stopping, or answers one and acts on it after.
    #[cfg(unix)]
    const PICKS: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"board","version":"1.0.0"}'
echo '{"type":"palette","project":"/not/open","commands":[{"id":"first","label":"First"}]}'
echo '{"type":"palette","project":"PROJECT","commands":[{"id":"slow","label":"Slow"},{"id":"first","label":"First"},{"id":"second","label":"Second"},{"id":"crash","label":"Crash"},{"id":"after","label":"After"}]}'
first=""
slow=""
# A palette that differs by one label, to say all written before it is out.
heard() {
  printf '{"type":"palette","project":"PROJECT","commands":[{"id":"slow","label":"Heard %s"},{"id":"first","label":"First"},{"id":"second","label":"Second"},{"id":"crash","label":"Crash"},{"id":"after","label":"After"}]}\n' "$1"
}
while IFS= read -r line; do
  case "$line" in
    *'"type":"stop"'*) exit 0;;
    *'"type":"pick"'*)
      id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
      case "$line" in
        *'"command":"slow"'*) slow=$id;;
        *'"command":"first"'*)
          first=$id
          if [ -n "$slow" ]; then
            printf '{"type":"open_url","project":"PROJECT","answers":"%s","url":"https://example.com/late"}\n' "$slow"
            printf '{"type":"result","id":"%s","error":"too late"}\n' "$slow"
            heard 1
          fi
          ;;
        *'"command":"second"'*)
          printf '{"type":"result","id":"%s","error":"second went wrong"}\n' "$id"
          printf '{"type":"result","id":"%s"}\n' "$first"
          heard 2
          ;;
        *'"command":"crash"'*) exit 3;;
        *'"command":"after"'*)
          printf '{"type":"result","id":"%s"}\n' "$id"
          printf '{"type":"open_url","project":"PROJECT","answers":"%s","url":"https://example.com/after"}\n' "$id"
          heard 3
          ;;
      esac
      ;;
  esac
done
"#;

    /// A plugin with a view: a page of its own, inline and from a file,
    /// one from outside its directory, data for the page, and whatever the
    /// page sends back.
    #[cfg(unix)]
    const PAGES: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"pages","version":"1.0.0"}'
echo '{"type":"view","project":"PROJECT","html":"<h1>Board</h1>","open":true}'
echo '{"type":"view_data","project":"PROJECT","data":{"rows":2}}'
echo '{"type":"view","project":"PROJECT","path":"view.html"}'
echo '{"type":"view","project":"PROJECT","path":"../escape.html"}'
echo '{"type":"view","project":"PROJECT","html":"<p>last</p>"}'
while IFS= read -r line; do
  case "$line" in
    *'"type":"stop"'*) exit 0;;
    *'"type":"view_message"'*)
      echo '{"type":"view_data","project":"PROJECT","data":{"got":"pong"}}'
      ;;
  esac
done
"#;

    /// A plugin whose manifest declares no view, and which sends a page
    /// anyway before saying something that is heard.
    #[cfg(unix)]
    const UNSEEN: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"quiet","version":"1.0.0"}'
echo '{"type":"view","project":"PROJECT","html":"<h1>Nothing</h1>","open":true}'
echo '{"type":"notify","project":"PROJECT","session":"s-unknown","text":"no view here"}'
while IFS= read -r line; do
  case "$line" in
    *'"type":"stop"'*) exit 0;;
  esac
done
"#;

    /// A plugin that writes down every line it is told, and answers `stop`.
    #[cfg(unix)]
    const RECORDS: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"ears","version":"1.0.0"}'
while IFS= read -r line; do
  printf '%s\n' "$line" >> received.txt
  case "$line" in
    *'"type":"stop"'*) exit 0;;
  esac
done
"#;

    /// A plugin that puts rows and a mark on the session it is told of,
    /// writes down every line it hears, and asks to open web addresses for
    /// an action, for none, and for one it was sent before it restarted.
    #[cfg(unix)]
    const SESSIONS: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"board","version":"1.0.0","sections":[{"id":"checks"}]}'
echo '{"type":"open_url","project":"PROJECT","url":"https://example.com/early"}'
if [ -f held.txt ]; then
  printf '{"type":"open_url","project":"PROJECT","action":"%s","url":"https://example.com/after-restart"}\n' "$(cat held.txt)"
fi
echo '{"type":"section","id":"checks","project":"PROJECT","session":"s-9","rows":[{"id":"stray","label":"Stray"}]}'
echo '{"type":"mark","project":"PROJECT","session":"s-9","icon":"branch"}'
while IFS= read -r line; do
  printf '%s\n' "$line" >> received.txt
  case "$line" in
    *'"type":"stop"'*) exit 0;;
    *'"event":"started"'*'"id":"s-1"'*)
      echo '{"type":"section","id":"checks","project":"PROJECT","session":"s-1","rows":[{"id":"ci","label":"CI","state":"failed","facts":[{"label":"lint","text":"2 errors","state":"failed"},{"label":"test","state":"ok"}]}]}'
      echo '{"type":"mark","project":"PROJECT","session":"s-1","icon":"pull-request","count":2,"state":"failed","label":"  2   failing  ","extra":true}'
      ;;
    *'"event":"started"'*'"id":"s-2"'*)
      echo '{"type":"mark","project":"/elsewhere","session":"s-2","icon":"rocket","count":0,"state":"odd"}'
      ;;
    *'"action":"hold"'*)
      printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/' > held.txt
      exit 1
      ;;
    *'"type":"action"'*)
      id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
      echo '{"type":"open_url","project":"PROJECT","url":"https://example.com/unnamed"}'
      echo '{"type":"open_url","project":"PROJECT","action":"not-sent","url":"https://example.com/wrong"}'
      printf '{"type":"open_url","project":"PROJECT","action":"%s","url":"file:///etc/passwd"}\n' "$id"
      printf '{"type":"open_url","project":"PROJECT","action":"%s","url":"https://example.com/pull/1"}\n' "$id"
      printf '{"type":"open_url","project":"PROJECT","action":"%s","url":"https://example.com/pull/2"}\n' "$id"
      printf '{"type":"result","id":"%s"}\n' "$id"
      ;;
  esac
done
"#;

    /// A plugin that asks to start a session and to send lines to one,
    /// with nothing the user did behind it, for a session not its own, over
    /// the sizes, twice for one act, and once as it should, and writes down
    /// every line it hears.
    #[cfg(unix)]
    const STARTS: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"board","version":"1.0.0"}'
echo '{"type":"start","answers":"made-up","project":"PROJECT","prompt":"Nothing asked for this"}'
long=$(printf '%9000s' '' | tr ' ' x)
while IFS= read -r line; do
  printf '%s\n' "$line" >> received.txt
  case "$line" in
    *'"type":"stop"'*) exit 0;;
    *'"type":"action"'*)
      id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
      printf '{"type":"start","answers":"%s","project":"/not-open","prompt":"Elsewhere"}\n' "$id"
      printf '{"type":"start","answers":"%s","project":"PROJECT","prompt":"   "}\n' "$id"
      printf '{"type":"start","answers":"%s","project":"PROJECT","prompt":"%s"}\n' "$id" "$long"
      printf '{"type":"start","answers":"%s","project":"PROJECT","prompt":"Bad ref","ref":{"pr":7}}\n' "$id"
      printf '{"type":"start","answers":"%s","project":"PROJECT","prompt":"Bad worktree","worktree":"yes"}\n' "$id"
      printf '{"type":"send","answers":"%s","session":"s-1","text":"not its session"}\n' "$id"
      printf '{"type":"start","answers":"%s","project":"PROJECT","prompt":"Review pull request 7","name":"Review   pull request 7, a title that goes on and on past what a row fits","ref":"pr-7","worktree":true}\n' "$id"
      printf '{"type":"start","answers":"%s","project":"PROJECT","prompt":"A second start"}\n' "$id"
      printf '{"type":"result","id":"%s"}\n' "$id"
      echo '{"type":"view_data","project":"PROJECT","data":{"done":"action"}}'
      ;;
    *'"type":"view_message"'*)
      case "$line" in
        *'"id":"'*)
          id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
          printf '{"type":"send","answers":"%s","session":"s-own","text":"%s"}\n' "$id" "$long"
          printf '{"type":"send","answers":"%s","session":"s-own","text":"Address the review"}\n' "$id"
          printf '{"type":"send","answers":"%s","session":"s-own","text":"A second line"}\n' "$id"
          printf '{"type":"open_url","project":"PROJECT","answers":"%s","url":"https://example.com/pull/7"}\n' "$id"
          printf '{"type":"open_url","project":"PROJECT","answers":"%s","url":"https://example.com/pull/8"}\n' "$id"
          echo '{"type":"view_data","project":"PROJECT","data":{"done":"click"}}'
          ;;
      esac
      ;;
  esac
done
"#;

    const GOOD: &str = r#"
[[plugin]]
name = "github"
path = "github"
description = "Pull requests."
version = "0.2.0"
run = ["sh", "main.sh"]
tools = ["pr", "checks"]
sections = ["Pull request"]
view = "wide"
"#;

    #[test]
    fn reads_a_manifest_and_refuses_what_is_wrong_with_one() {
        let dir = source_with(GOOD, "good");
        let declared = read_manifest(&dir, &vars()).unwrap();
        assert_eq!(declared.len(), 1);
        assert_eq!(declared[0].name, "github");
        assert_eq!(declared[0].run, ["sh", "main.sh"]);
        assert_eq!(declared[0].tools, ["pr", "checks"]);
        assert_eq!(declared[0].view.as_deref(), Some("wide"));
        assert!(declared[0].build.is_empty());

        // The script a build writes is not in the source yet, and the
        // manifest stands all the same.
        let built = source_with(
            "[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\", \"dist/main.sh\"]\nbuild = [\"sh\", \"build.sh\"]\n",
            "declares-a-build",
        );
        let declared = read_manifest(&built, &vars()).unwrap();
        assert_eq!(declared[0].run, ["sh", "dist/main.sh"]);
        assert_eq!(declared[0].build, ["sh", "build.sh"]);

        let wrong = [
            ("", "no [[plugin]] entries"),
            ("[[plugin]]\nname = \"GitHub\"\npath = \"github\"\nrun = [\"sh\"]\n", "must be lowercase"),
            ("[[plugin]]\nname = \"github\"\npath = \"../x\"\nrun = [\"sh\"]\n", "stay under the source"),
            ("[[plugin]]\nname = \"github\"\npath = \"nowhere\"\nrun = [\"sh\"]\n", "no directory"),
            ("[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"no-such-runtime-xyz\"]\n", "not on the PATH"),
            ("[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\", \"missing.sh\"]\n", "not in its directory"),
            ("[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\", \"dist/main.sh\"]\nbuild = [\"no-such-builder-xyz\", \"run\"]\n", "the build needs no-such-builder-xyz"),
            ("[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\"]\ntools = [\"Bad Tool\"]\n", "plain identifier"),
            ("[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\"]\nview = \"huge\"\n", "wide or full"),
            ("[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\"]\n[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\"]\n", "used twice"),
            ("this is not toml =", "manifest invalid"),
        ];
        for (manifest, expected) in wrong {
            let dir = source_with(manifest, "wrong");
            let error = read_manifest(&dir, &vars()).unwrap_err();
            assert!(error.contains(expected), "{manifest:?} gave {error:?}");
        }
        let nothing = Scratch::absent("plugins-nothing");
        let error = read_manifest(&nothing, &vars()).unwrap_err();
        assert!(error.contains("no workbench-plugins.toml"));
    }

    #[test]
    fn a_source_id_is_readable_and_stable() {
        let a = source_id("https://github.com/elva-labs/workbench-plugins.git");
        assert!(a.starts_with("workbench-plugins-"), "{a}");
        assert_eq!(
            a,
            source_id("https://github.com/elva-labs/workbench-plugins.git")
        );
        assert_ne!(
            a,
            source_id("https://github.com/other/workbench-plugins.git")
        );
    }

    #[cfg(unix)]
    #[test]
    fn adds_a_directory_runs_a_plugin_and_stops_it() {
        let home = Scratch::absent("plugins-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "echo"
path = "github"
description = "Says hello."
version = "1.0.0"
run = ["sh", "main.sh"]
tools = ["ping"]
"#,
            "runs",
        );
        std::fs::write(
            dir.join("github/main.sh"),
            "#!/bin/sh\necho '{\"type\":\"hello\",\"name\":\"echo\",\"version\":\"1.0.0\",\"tools\":[{\"name\":\"ping\"}]}'\nwhile IFS= read -r line; do case \"$line\" in *stop*) exit 0;; esac; done\n",
        )
        .unwrap();
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        assert_eq!(added.kind, "dir");
        assert_eq!(added.plugins.len(), 1);
        assert!(!added.plugins[0].enabled);
        assert_eq!(added.plugins[0].state, State::Off);
        assert!(plugins.add(dir.to_string_lossy().as_ref(), None).is_err());

        let on = plugins.enable(&added.id, "echo", true).unwrap();
        assert!(on.plugins[0].enabled);
        // The greeting arrives on the reader thread.
        let mut running = false;
        for _ in 0..600 {
            std::thread::sleep(Duration::from_millis(100));
            let listed = plugins.list();
            if listed[0].plugins[0].state == State::Running {
                running = true;
                assert_eq!(listed[0].plugins[0].hello.as_ref().unwrap().tools.len(), 1);
                break;
            }
        }
        assert!(running, "{:?}", plugins.list());
        // The listing turns to running before the event goes out, so the
        // event is waited for too.
        let announced = || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .any(|(event, payload)| event == PLUGIN_STATE && payload["state"] == "running")
        };
        for _ in 0..600 {
            if announced() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(announced());

        let off = plugins.enable(&added.id, "echo", false).unwrap();
        assert!(!off.plugins[0].enabled);
        assert_eq!(off.plugins[0].state, State::Off);

        // The state survives a new core, and a removed source is gone.
        let again = plugins_at(&home, recorder.clone());
        assert_eq!(again.list().len(), 1);
        again.remove(&added.id).unwrap();
        assert!(again.list().is_empty());
        assert!(plugins_at(&home, recorder).list().is_empty());
    }

    // Off and on again can end one process and start the next before the
    // first one's reader has read to the end of it. What that reader does
    // then must not touch the process that took its place.
    #[cfg(unix)]
    #[test]
    fn the_reader_of_a_process_that_was_replaced_leaves_the_next_one_alone() {
        let home = Scratch::absent("plugins-replaced-home");
        let dir = source_with(
            "[[plugin]]\nname = \"echo\"\npath = \"github\"\nrun = [\"sh\", \"main.sh\"]\n",
            "replaced",
        );
        std::fs::write(
            dir.join("github/main.sh"),
            "#!/bin/sh\necho '{\"type\":\"hello\",\"name\":\"echo\",\"version\":\"1.0.0\"}'\nwhile IFS= read -r line; do case \"$line\" in *stop*) exit 0;; esac; done\n",
        )
        .unwrap();
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        let key: Key = (added.id.clone(), "echo".to_string());
        let launch = || {
            let running = plugins.inner.running.lock().unwrap();
            running.get(&key).map(|live| live.launch)
        };
        let came_up = || {
            for _ in 0..600 {
                if plugins.list()[0].plugins[0].state == State::Running {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            false
        };

        plugins.enable(&added.id, "echo", true).unwrap();
        assert!(came_up(), "{:?}", plugins.list());
        let first = launch().unwrap();
        plugins.enable(&added.id, "echo", false).unwrap();
        plugins.enable(&added.id, "echo", true).unwrap();
        assert!(came_up(), "{:?}", plugins.list());
        let second = launch().unwrap();
        assert_ne!(first, second);

        // The first process's reader, getting to what it wrote only now: a
        // greeting and a section are not the second process's, and tell the
        // reader to stop.
        let mut greeted = false;
        assert!(!plugins.inner.heard(
            &added.id,
            "echo",
            first,
            &mut greeted,
            r#"{"type":"hello","name":"echo","version":"0.0.1"}"#,
        ));
        assert!(!plugins.inner.heard(
            &added.id,
            "echo",
            first,
            &mut greeted,
            r#"{"type":"section","id":"checks","title":"Checks","project":"/tmp","rows":[]}"#,
        ));
        let hello = plugins.inner.greeting(&added.id, "echo").unwrap();
        assert_eq!(hello.version, "1.0.0");
        assert!(plugins.inner.sections.lock().unwrap().is_empty());

        // And getting to its end.
        plugins.inner.exited(&added.id, "echo", first, true);
        assert_eq!(launch(), Some(second));
        assert_eq!(plugins.list()[0].plugins[0].state, State::Running);
        assert!(!recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|(event, payload)| event == PLUGIN_STATE && payload["state"] == "stopped"));
        plugins.enable(&added.id, "echo", false).unwrap();
    }

    /// A plugin that greets, and on `stop` waits for the gate file before it
    /// exits, so a test decides when the process goes. Each process writes
    /// its pid to `pids`.
    #[cfg(unix)]
    struct Gated {
        plugins: Plugins,
        source: String,
        key: Key,
        gate: PathBuf,
        pids: PathBuf,
        _home: Scratch,
        _dir: Scratch,
        _gates: Scratch,
    }

    #[cfg(unix)]
    impl Gated {
        fn new(label: &str) -> Gated {
            let home = Scratch::absent(&format!("{label}-home"));
            let gates = Scratch::new(&format!("{label}-gates"));
            let gate = gates.join("gate");
            let pids = gates.join("pids");
            let dir = source_with(
                "[[plugin]]\nname = \"echo\"\npath = \"github\"\nrun = [\"sh\", \"main.sh\"]\n",
                label,
            );
            std::fs::write(
                dir.join("github/main.sh"),
                format!(
                    "#!/bin/sh\necho $$ >> '{pids}'\necho '{{\"type\":\"hello\",\"name\":\"echo\",\"version\":\"1.0.0\"}}'\nwhile IFS= read -r line; do case \"$line\" in *stop*) while [ ! -e '{gate}' ]; do sleep 0.05; done; exit 0;; esac; done\n",
                    pids = pids.display(),
                    gate = gate.display(),
                ),
            )
            .unwrap();
            let plugins = plugins_at(&home, Arc::new(Recorder::default()));
            let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
            Gated {
                key: (added.id.clone(), "echo".to_string()),
                source: added.id,
                plugins,
                gate,
                pids,
                _home: home,
                _dir: dir,
                _gates: gates,
            }
        }

        fn state(&self) -> Option<(u64, State)> {
            let running = self.plugins.inner.running.lock().unwrap();
            running
                .get(&self.key)
                .map(|live| (live.launch, live.state.clone()))
        }

        fn wait_for(&self, wanted: State) -> u64 {
            for _ in 0..600 {
                if let Some((launch, state)) = self.state() {
                    if state == wanted {
                        return launch;
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("never {wanted:?}: {:?}", self.plugins.list());
        }

        fn pids(&self) -> Vec<String> {
            std::fs::read_to_string(&self.pids)
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect()
        }
    }

    #[cfg(unix)]
    fn alive(pid: &str) -> bool {
        Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    // Off, then on again before the process has gone: the stop that is still
    // waiting must not end the process that was started after it.
    #[cfg(unix)]
    #[test]
    fn a_stop_that_is_still_waiting_leaves_the_next_process_alone() {
        let plugin = Gated::new("plugins-stop-replaced");
        plugin.plugins.enable(&plugin.source, "echo", true).unwrap();
        let first = plugin.wait_for(State::Running);

        let stopping = {
            let plugins = plugin.plugins.clone();
            let source = plugin.source.clone();
            std::thread::spawn(move || plugins.enable(&source, "echo", false).unwrap())
        };
        plugin.wait_for(State::Off);
        plugin.plugins.enable(&plugin.source, "echo", true).unwrap();
        let second = plugin.wait_for(State::Running);
        assert_ne!(first, second);

        // The stop, which kept polling for a process that has been replaced,
        // is over without having touched the next one, which is still the
        // one running.
        stopping.join().unwrap();
        assert_eq!(plugin.state(), Some((second, State::Running)));
        assert_eq!(plugin.plugins.list()[0].plugins[0].state, State::Running);

        // The first process is ended and collected all the same.
        let pids = plugin.pids();
        assert_eq!(pids.len(), 2);
        for _ in 0..200 {
            if !alive(&pids[0]) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!alive(&pids[0]), "the first process is still there");
        assert_eq!(plugin.state(), Some((second, State::Running)));

        std::fs::write(&plugin.gate, "").unwrap();
        plugin
            .plugins
            .enable(&plugin.source, "echo", false)
            .unwrap();
    }

    // While stop waits for a process to go, what it says is not kept, and its
    // reader goes on reading.
    #[cfg(unix)]
    #[test]
    fn what_a_plugin_says_while_it_is_being_stopped_is_not_kept() {
        let plugin = Gated::new("plugins-said-while-stopping");
        plugin.plugins.enable(&plugin.source, "echo", true).unwrap();
        let launch = plugin.wait_for(State::Running);

        let stopping = {
            let plugins = plugin.plugins.clone();
            let source = plugin.source.clone();
            std::thread::spawn(move || plugins.enable(&source, "echo", false).unwrap())
        };
        plugin.wait_for(State::Off);

        let mut greeted = false;
        assert!(plugin.plugins.inner.heard(
            &plugin.source,
            "echo",
            launch,
            &mut greeted,
            r#"{"type":"section","id":"checks","title":"Checks","project":"/tmp","rows":[]}"#,
        ));
        assert!(plugin.plugins.inner.heard(
            &plugin.source,
            "echo",
            launch,
            &mut greeted,
            r#"{"type":"hello","name":"echo","version":"9.9.9"}"#,
        ));
        assert!(plugin.plugins.inner.sections.lock().unwrap().is_empty());
        assert_eq!(plugin.state(), Some((launch, State::Off)));

        std::fs::write(&plugin.gate, "").unwrap();
        stopping.join().unwrap();
        assert_eq!(plugin.state(), None);
    }

    #[test]
    #[cfg(unix)]
    fn a_plugin_that_dies_before_greeting_says_why_and_is_left_alone_in_time() {
        let home = Scratch::absent("plugins-home-dies");
        let dir = source_with(
            r#"
[[plugin]]
name = "brief"
path = "github"
description = "Dies at once."
version = "1.0.0"
run = ["sh", "main.sh"]
"#,
            "dies",
        );
        std::fs::write(
            dir.join("github/main.sh"),
            "#!/bin/sh\necho 'Error: cannot find module ./board' >&2\nexit 3\n",
        )
        .unwrap();
        let recorder = Arc::new(Recorder::default());
        let plugins =
            plugins_at(&home, recorder.clone()).restarting_after(Duration::from_millis(10));
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        plugins.enable(&added.id, "brief", true).unwrap();

        // Each death is told with the code and the last line it wrote, and
        // after the fifth the row reads failed and nothing starts it again.
        let mut failed = None;
        for _ in 0..600 {
            std::thread::sleep(Duration::from_millis(100));
            let listed = plugins.list();
            if listed[0].plugins[0].state == State::Failed {
                failed = listed[0].plugins[0].detail.clone();
                break;
            }
        }
        let failed = failed.expect("gave up");
        assert!(
            failed.starts_with(
                "stopped after 5 tries: exited with code 3: Error: cannot find module ./board"
            ),
            "{failed}"
        );
        let events = recorder.events.lock().unwrap();
        let stopped = events
            .iter()
            .filter(|(event, payload)| event == PLUGIN_STATE && payload["state"] == "stopped")
            .count();
        assert_eq!(stopped, 4, "four stops, then failed");
        assert!(events.iter().any(|(event, payload)| event == PLUGIN_STATE
            && payload["state"] == "stopped"
            && payload["detail"] == "exited with code 3: Error: cannot find module ./board"));
        drop(events);

        // Off and on again is a fresh start.
        plugins.enable(&added.id, "brief", false).unwrap();
        let on = plugins.enable(&added.id, "brief", true).unwrap();
        assert!(matches!(
            on.plugins[0].state,
            State::Starting | State::Stopped | State::Running
        ));
        plugins.enable(&added.id, "brief", false).unwrap();
    }

    #[test]
    fn leaves_a_call_for_a_source_it_has_never_heard_of_alone() {
        // An app and a daemon can share a home, and both tail the log. A
        // core answers only for the sources it holds, so the one that has
        // the plugin is the one that answers.
        let home = Scratch::absent("plugins-other-home");
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let request = crate::show::ToolRequest {
            id: "call-1".into(),
            source: "someone-elses-source".into(),
            plugin: "echo".into(),
            tool: "ping".into(),
            arguments: serde_json::json!({}),
            cwd: "/p".into(),
            session: None,
        };
        plugins.call(request);
        assert!(!crate::show::answer_path(&home, "call-1").exists());
    }

    /// A tool the greeting says only reads is published as one, and the
    /// word goes no further: any other value, or none, is a tool that may
    /// change things, and the plugin runs either way.
    #[cfg(unix)]
    #[test]
    fn publishes_whether_a_plugin_s_tool_only_reads() {
        let home = Scratch::absent("plugins-reads-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "echo"
path = "github"
description = "Says hello."
version = "1.0.0"
run = ["sh", "main.sh"]
tools = ["look", "poke", "peek"]
"#,
            "reads",
        );
        std::fs::write(
            dir.join("github/main.sh"),
            r#"#!/bin/sh
echo '{"type":"hello","name":"echo","version":"1.0.0","tools":[{"name":"look","readOnly":true},{"name":"poke"},{"name":"peek","readOnly":"yes","later":{"x":1}}]}'
while IFS= read -r line; do
  case "$line" in *'"type":"stop"'*) exit 0;; esac
done
"#,
        )
        .unwrap();
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        plugins.enable(&added.id, "echo", true).unwrap();
        let mut listed = Vec::new();
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(100));
            listed = published(&home);
            if listed.len() == 3 {
                break;
            }
        }
        let reads: Vec<(&str, bool)> = listed
            .iter()
            .map(|tool| (tool.name.as_str(), tool.read_only))
            .collect();
        assert_eq!(
            reads,
            [
                ("echo_look", true),
                ("echo_peek", false),
                ("echo_poke", false)
            ]
        );
        let text = std::fs::read_to_string(tools_path(&home)).unwrap();
        assert_eq!(text.matches("readOnly").count(), 1, "{text}");
        assert!(reading_tool(&home, "echo_look"));
        assert!(!reading_tool(&home, "echo_poke"));
        plugins.enable(&added.id, "echo", false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn publishes_a_running_plugin_s_tools_and_carries_a_call_to_it() {
        let home = Scratch::absent("plugins-tools-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "echo"
path = "github"
description = "Says hello."
version = "1.0.0"
run = ["sh", "main.sh"]
tools = ["ping"]
"#,
            "tools",
        );
        std::fs::write(
            dir.join("github/main.sh"),
            r#"#!/bin/sh
echo '{"type":"hello","name":"echo","version":"1.0.0","tools":[{"name":"ping","description":"Answers.","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}'
while IFS= read -r line; do
  case "$line" in
    *'"type":"stop"'*) exit 0;;
    *'"type":"tool"'*)
      id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
      session=$(printf '%s' "$line" | sed -n 's/.*"session":"\([^"]*\)".*/\1/p')
      printf '{"type":"result","id":"%s","content":"pong%s"}\n' "$id" "${session:+ $session}"
      ;;
  esac
done
"#,
        )
        .unwrap();
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        plugins.enable(&added.id, "echo", true).unwrap();

        let published = || -> Vec<PublishedTool> {
            let text = std::fs::read_to_string(tools_path(&home)).unwrap_or_default();
            serde_json::from_str(&text).unwrap_or_default()
        };
        let mut listed = Vec::new();
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(100));
            listed = published();
            if !listed.is_empty() {
                break;
            }
        }
        assert_eq!(listed.len(), 1, "{:?}", plugins.list());
        assert_eq!(listed[0].name, "echo_ping");
        assert_eq!(listed[0].description, "Answers.");
        assert_eq!(
            listed[0].input_schema["properties"]["text"]["type"],
            "string"
        );
        assert_eq!(listed[0].source, added.id);
        assert_eq!(listed[0].plugin, "echo");
        assert_eq!(listed[0].tool, "ping");
        assert_eq!(plugins.tools(), listed);

        // The calling session's tools name it by its token; the plugin
        // hears the agent's own id, as the session events give it.
        plugins.session_started("pty-1", started(Some("s-1"), Some("t-1"), "/p"));
        let call_from = |id: &str, plugin: &str, token: &str| ToolRequest {
            id: id.to_string(),
            source: added.id.clone(),
            plugin: plugin.to_string(),
            tool: "ping".to_string(),
            arguments: serde_json::json!({ "text": "hi" }),
            cwd: "/p".to_string(),
            session: Some(token.to_string()),
        };
        let call = |id: &str, plugin: &str| call_from(id, plugin, "t-1");
        plugins.call(call("call-1", "echo"));
        let answer = |id: &str| -> Option<Answer> {
            for _ in 0..50 {
                if let Ok(text) = std::fs::read_to_string(crate::show::answer_path(&home, id)) {
                    return serde_json::from_str(&text).ok();
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            None
        };
        let answered = answer("call-1").expect("the plugin answered");
        assert_eq!(answered.content.as_deref(), Some("pong s-1"));
        assert_eq!(answered.error, None);
        // A token no session here was given names no session at all.
        plugins.call(call_from("call-3", "echo", "t-unknown"));
        let unnamed = answer("call-3").expect("the plugin answered");
        assert_eq!(unnamed.content.as_deref(), Some("pong"));

        // A plugin that is not running is answered at once.
        plugins.call(call("call-2", "missing"));
        let refused = answer("call-2").expect("an answer either way");
        assert_eq!(refused.error.as_deref(), Some("the plugin is not running"));

        // Off, and the tools go with it.
        plugins.enable(&added.id, "echo", false).unwrap();
        assert!(published().is_empty());
        assert!(plugins.tools().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn carries_a_plugin_s_rows_places_and_lines_and_takes_an_action_back() {
        let home = Scratch::absent("plugins-rows-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "board"
path = "github"
description = "Rows."
version = "1.0.0"
run = ["sh", "main.sh"]
sections = ["Pull request"]
"#,
            "rows",
        );
        let project = dunce::canonicalize(&dir).unwrap();
        let here = project.to_string_lossy().to_string();
        std::fs::write(
            dir.join("github/main.sh"),
            SECTIONS.replace("PROJECT", &here),
        )
        .unwrap();
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        // The session the plugin names in its line, by the agent's id.
        plugins.session_started("pty-1", started(Some("s-1"), Some("t-1"), &here));
        let added = plugins.add(&here, None).unwrap();
        plugins.enable(&added.id, "board", true).unwrap();

        // Everything the plugin says arrives on its reader thread.
        let wait = |event: &'static str, ok: &dyn Fn(&serde_json::Value) -> bool| {
            for _ in 0..50 {
                let found = recorder
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .rev()
                    .find(|(name, payload)| name == event && ok(payload))
                    .map(|(_, payload)| payload.clone());
                if let Some(payload) = found {
                    return payload;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("nothing said {event}");
        };
        let any = |_: &serde_json::Value| true;

        let section = wait(PLUGIN_SECTION, &|payload| {
            payload["rows"]
                .as_array()
                .is_some_and(|rows| !rows.is_empty())
        });
        assert_eq!(section["source"], added.id);
        assert_eq!(section["plugin"], "board");
        assert_eq!(section["section"], "pull-request");
        assert_eq!(section["title"], "Pull request");
        assert_eq!(section["detail"], "main, 2 ahead");
        assert_eq!(section["folded"], true);
        // Second of the two the greeting declared.
        assert_eq!(section["order"], 1);
        assert_eq!(section["project"], here);
        let rows = section["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "the row without an id is dropped: {section}");
        assert_eq!(rows[0]["id"], "lint");
        assert_eq!(rows[0]["detail"], "3 of 4");
        assert_eq!(rows[0]["state"], "ok");
        assert_eq!(rows[0]["default"], "open");
        assert_eq!(rows[0]["actions"][0]["label"], "Open");
        // A plugin that names no session and no facts has rows that are the
        // whole project's and open on nothing.
        assert!(section["session"].is_null());
        assert_eq!(rows[0]["facts"], serde_json::json!([]));
        assert_eq!(section["actions"][0]["id"], "refresh");
        assert_eq!(section["actions"][0]["input"][0]["kind"], "text");

        let show = wait(SHOW_REQUEST, &any);
        assert_eq!(
            show["path"],
            project
                .join("github")
                .join("main.sh")
                .to_string_lossy()
                .as_ref()
        );
        assert_eq!(show["cwd"], here);
        assert_eq!(show["from"], 3);
        assert_eq!(show["to"], 5);
        assert_eq!(show["note"], "here");
        assert_eq!(show["session"], serde_json::Value::Null);

        // The window is given the session's token, never the agent's id.
        let notify = wait(NOTIFY_REQUEST, &any);
        assert_eq!(notify["text"], "needs a key");
        assert_eq!(notify["cwd"], here);
        assert_eq!(notify["session"], "t-1");

        plugins
            .action(
                &added.id,
                "board",
                "pull-request",
                "open",
                Some("lint"),
                &serde_json::json!({}),
                &here,
                None,
            )
            .unwrap();
        let notice = wait(PLUGIN_NOTICE, &any);
        assert_eq!(notice["source"], added.id);
        assert_eq!(notice["plugin"], "board");
        assert_eq!(notice["text"], "gh is not logged in");
        // The action's answer is the window's alone: nothing was left for
        // the tool server.
        assert!(!crate::show::answers_path(&home).exists());

        let refused = plugins
            .action(
                &added.id,
                "missing",
                "pull-request",
                "open",
                None,
                &serde_json::json!({}),
                &here,
                None,
            )
            .unwrap_err();
        assert_eq!(refused, "the plugin is not running");

        // Off, and the rows it left go with it.
        plugins.enable(&added.id, "board", false).unwrap();
        let gone = wait(PLUGIN_SECTION, &|payload| {
            payload["rows"]
                .as_array()
                .is_some_and(|rows| rows.is_empty())
        });
        assert_eq!(gone["section"], "pull-request");
        assert_eq!(gone["project"], here);
        assert!(gone["actions"].as_array().unwrap().is_empty());
        assert!(gone["detail"].is_null());
    }

    #[test]
    fn a_palette_label_is_one_short_line_that_never_starts_in_lowercase() {
        assert_eq!(
            palette_label("  Pull\trequest \n overview ").as_deref(),
            Some("Pull request overview")
        );
        assert_eq!(
            palette_label("Open\u{202e}\u{200b} board").as_deref(),
            Some("Open board")
        );
        assert_eq!(palette_label("Ärenden").as_deref(), Some("Ärenden"));
        assert_eq!(palette_label("   "), None);
        assert_eq!(palette_label("lowercase"), None);
        assert_eq!(palette_label("2FA codes").as_deref(), Some("2FA codes"));
        assert_eq!(
            palette_label("日本語のコマンド").as_deref(),
            Some("日本語のコマンド")
        );
        assert_eq!(palette_label("فتح الطلب").as_deref(), Some("فتح الطلب"));
        assert_eq!(palette_label("ärenden"), None);
        assert_eq!(palette_label("> Go to file"), None);
        let most = format!("A{}", "b".repeat(LABEL_MOST - 1));
        assert_eq!(palette_label(&most).as_deref(), Some(most.as_str()));
        assert_eq!(palette_label(&format!("{most}b")), None);
    }

    #[test]
    fn reads_the_palette_commands_a_manifest_declares() {
        let dir = source_with(
            "[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\", \"main.sh\"]\ncommands = [\"gh pr create\"]\npalette = [\"overview\", \"checks\"]\n",
            "palette",
        );
        let declared = read_manifest(&dir, &vars()).unwrap();
        assert_eq!(declared[0].palette, ["overview", "checks"]);
        assert_eq!(declared[0].commands, ["gh pr create"]);

        let none = source_with(GOOD, "palette-none");
        assert!(read_manifest(&none, &vars()).unwrap()[0].palette.is_empty());

        let many = (0..=PALETTE_MOST)
            .map(|at| format!("\"c{at}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let wrong = [
            ("[\"Pull request\"]".to_string(), "plain identifier"),
            ("[\"overview\", \"overview\"]".to_string(), "named twice"),
            (format!("[{many}]"), "at most 8 palette commands"),
            ("\"overview\"".to_string(), "palette"),
        ];
        for (palette, expected) in wrong {
            let manifest = format!(
                "[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\", \"main.sh\"]\npalette = {palette}\n"
            );
            let dir = source_with(&manifest, "palette-wrong");
            let error = read_manifest(&dir, &vars()).unwrap_err();
            assert!(error.contains(expected), "{palette} gave {error:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn puts_a_plugin_s_commands_in_the_palette_and_tells_it_of_a_pick() {
        let home = Scratch::absent("plugins-palette-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "board"
path = "github"
run = ["sh", "main.sh"]
palette = ["overview", "checks", "refresh", "long", "lower", "twin"]
"#,
            "palette-runs",
        );
        let here = dunce::canonicalize(&dir)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let long = format!("A{}", "b".repeat(LABEL_MOST));
        std::fs::write(
            dir.join("github/main.sh"),
            PALETTE.replace("PROJECT", &here).replace("LONG", &long),
        )
        .unwrap();
        let received = dir.join("github/received.txt");
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        plugins.set_projects(vec![here.clone()]);
        plugins.session_started("pty-1", started(Some("s-1"), Some("t-1"), &here));
        let added = plugins.add(&here, None).unwrap();
        plugins.enable(&added.id, "board", true).unwrap();

        let wait = |event: &'static str, ok: &dyn Fn(&serde_json::Value) -> bool| {
            for _ in 0..50 {
                let found = recorder
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .rev()
                    .find(|(name, payload)| name == event && ok(payload))
                    .map(|(_, payload)| payload.clone());
                if let Some(payload) = found {
                    return payload;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("nothing said {event}");
        };
        let heard = |what: &str| {
            for _ in 0..50 {
                let lines = std::fs::read_to_string(&received).unwrap_or_default();
                if let Some(line) = lines.lines().find(|line| line.contains(what)) {
                    return serde_json::from_str::<serde_json::Value>(line).unwrap();
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("the plugin never heard {what}");
        };

        // Only the declared commands with labels fit to show, once each by
        // id and by label, and none for a line that names no project.
        let palette = wait(PLUGIN_PALETTE, &|payload| {
            payload["commands"]
                .as_array()
                .is_some_and(|commands| !commands.is_empty())
        });
        assert_eq!(palette["source"], added.id);
        assert_eq!(palette["plugin"], "board");
        assert_eq!(palette["project"], here);
        assert_eq!(
            palette["commands"],
            serde_json::json!([
                { "id": "overview", "label": "Pull request overview" },
                { "id": "checks", "label": "Checks" },
                { "id": "refresh", "label": "Refresh checks" },
            ])
        );
        let told = recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == PLUGIN_PALETTE)
            .count();
        assert_eq!(told, 1, "a line with no project tells nothing");

        // A pick reaches the plugin with the session's id, and is an act of
        // the user's that the plugin may open a web address for.
        plugins
            .palette_pick(&added.id, "board", "overview", &here, Some("t-1"))
            .unwrap();
        let pick = heard("\"command\":\"overview\"");
        assert_eq!(pick["type"], "pick");
        assert_eq!(pick["project"], here);
        assert_eq!(pick["session"], "s-1");
        assert!(pick["id"].as_str().is_some_and(|id| !id.is_empty()));
        let opened = wait(PLUGIN_OPEN_URL, &|_| true);
        assert_eq!(opened["url"], "https://example.com/pulls");
        assert_eq!(opened["project"], here);

        // What went wrong is the plugin's notice, named by the command.
        plugins
            .palette_pick(&added.id, "board", "checks", &here, None)
            .unwrap();
        assert!(heard("\"command\":\"checks\"").get("session").is_none());
        let notice = wait(PLUGIN_NOTICE, &|payload| payload.get("command").is_some());
        assert_eq!(notice["command"], "Checks");
        assert_eq!(notice["text"], "gh is not logged in");

        let refused = plugins
            .palette_pick(&added.id, "board", "lower", &here, None)
            .unwrap_err();
        assert_eq!(refused, "the board plugin has no such command here");
        let elsewhere = plugins
            .palette_pick(&added.id, "board", "overview", "/elsewhere", None)
            .unwrap_err();
        assert_eq!(elsewhere, "the board plugin has no such command here");
        let missing = plugins
            .palette_pick(&added.id, "missing", "overview", &here, None)
            .unwrap_err();
        assert_eq!(missing, "the missing plugin is not running");

        // A pick the plugin is still sitting on when it is turned off is
        // told as such, and its commands leave the palette with it.
        plugins
            .palette_pick(&added.id, "board", "refresh", &here, None)
            .unwrap();
        heard("\"command\":\"refresh\"");
        plugins.enable(&added.id, "board", false).unwrap();
        let dropped = wait(PLUGIN_NOTICE, &|payload| {
            payload["command"] == "Refresh checks"
        });
        assert_eq!(
            dropped["text"],
            "the board plugin was turned off before it answered"
        );
        let gone = wait(PLUGIN_PALETTE, &|payload| {
            payload["commands"]
                .as_array()
                .is_some_and(|commands| commands.is_empty())
        });
        assert_eq!(gone["project"], here);
        let after = plugins
            .palette_pick(&added.id, "board", "overview", &here, None)
            .unwrap_err();
        assert_eq!(after, "the board plugin is not running");
    }

    /// A core running `PICKS`, the project it runs in, the id of its source
    /// and what it said. A pick there waits `wait` for its result.
    #[cfg(unix)]
    fn picking(tag: &str, wait: Duration) -> (Plugins, String, String, Arc<Recorder>, Scratch) {
        let home = Scratch::absent(&format!("plugins-{tag}-home"));
        let dir = source_with(
            r#"
[[plugin]]
name = "board"
path = "github"
run = ["sh", "main.sh"]
palette = ["slow", "first", "second", "crash", "after"]
"#,
            tag,
        );
        let here = dunce::canonicalize(&dir)
            .unwrap()
            .to_string_lossy()
            .to_string();
        std::fs::write(dir.join("github/main.sh"), PICKS.replace("PROJECT", &here)).unwrap();
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone()).waiting_for_picks(wait);
        plugins.set_projects(vec![here.clone()]);
        let added = plugins.add(&here, None).unwrap();
        plugins.enable(&added.id, "board", true).unwrap();
        said_once(&recorder, PLUGIN_PALETTE, |payload| {
            payload["project"] == here
        });
        (plugins, here, added.id, recorder, home)
    }

    #[cfg(unix)]
    fn said(recorder: &Recorder, event: &str) -> Vec<serde_json::Value> {
        recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == event)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    /// The first `event` said that is `ok`, waited for.
    #[cfg(unix)]
    fn said_once(
        recorder: &Recorder,
        event: &str,
        ok: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(payload) = said(recorder, event).into_iter().find(&ok) {
                return payload;
            }
            assert!(std::time::Instant::now() < deadline, "nothing said {event}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Waits until every line `PICKS` wrote before its `heard` mark of this
    /// number has been read.
    #[cfg(unix)]
    fn heard(recorder: &Recorder, number: u32) {
        let label = format!("Heard {number}");
        said_once(recorder, PLUGIN_PALETTE, |payload| {
            payload["commands"]
                .as_array()
                .is_some_and(|commands| commands.iter().any(|c| c["label"] == label))
        });
    }

    #[cfg(unix)]
    fn notices(recorder: &Recorder, label: &str) -> Vec<String> {
        said(recorder, PLUGIN_NOTICE)
            .into_iter()
            .filter(|notice| notice["command"] == label)
            .map(|notice| notice["text"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn a_pick_not_answered_in_time_is_over_for_what_comes_later() {
        let (plugins, here, id, recorder, home) =
            picking("palette-silent", Duration::from_millis(300));

        // Commands for a project not open here go nowhere.
        assert!(said(&recorder, PLUGIN_PALETTE)
            .iter()
            .all(|payload| payload["project"] == here));

        // No result in time is the plugin's silence, and what it sends for
        // the pick after that opens nothing, is said nowhere and is
        // written for no tool call. The plugin sends it on the next pick.
        plugins
            .palette_pick(&id, "board", "slow", &here, None)
            .unwrap();
        said_once(&recorder, PLUGIN_NOTICE, |payload| {
            payload["command"] == "Slow"
        });
        plugins
            .palette_pick(&id, "board", "first", &here, None)
            .unwrap();
        heard(&recorder, 1);
        assert!(
            said(&recorder, PLUGIN_OPEN_URL).is_empty(),
            "a pick that is over opens nothing"
        );
        assert_eq!(
            notices(&recorder, "Slow"),
            ["the board plugin did not answer"]
        );
        let written = std::fs::read_dir(crate::show::answers_path(&home))
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(written, 0, "a pick's result is no tool call's answer");
    }

    #[cfg(unix)]
    #[test]
    fn a_pick_ends_once_whether_answered_together_or_never() {
        // A wait no run reaches: a pick here ends by what the plugin does.
        let (plugins, here, id, recorder, _home) =
            picking("palette-picks", Duration::from_secs(600));
        let pick = |command: &str| {
            plugins
                .palette_pick(&id, "board", command, &here, None)
                .unwrap()
        };
        let waiting = || plugins.inner.picks.lock().unwrap().len();

        // Two picks at once: each is ended by its own result.
        pick("first");
        pick("second");
        heard(&recorder, 2);
        assert_eq!(waiting(), 0, "both picks were answered");
        assert!(notices(&recorder, "First").is_empty());
        assert_eq!(notices(&recorder, "Second"), ["second went wrong"]);

        // Once its result is in, the plugin can no longer act on the pick.
        pick("after");
        heard(&recorder, 3);
        assert_eq!(waiting(), 0, "the pick was answered");
        assert!(
            said(&recorder, PLUGIN_OPEN_URL).is_empty(),
            "a pick that has its result opens nothing"
        );
        assert!(notices(&recorder, "After").is_empty());

        // A plugin that stops on a pick is told as stopped, once: nothing
        // is left waiting to be told of again.
        pick("crash");
        said_once(&recorder, PLUGIN_NOTICE, |payload| {
            payload["command"] == "Crash"
        });
        assert_eq!(waiting(), 0);
        assert_eq!(
            notices(&recorder, "Crash"),
            ["the board plugin stopped before it answered"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_project_that_closes_takes_its_palette_commands_with_it() {
        let home = Scratch::absent("plugins-palette-closed-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "board"
path = "github"
run = ["sh", "main.sh"]
palette = ["slow", "first", "second", "crash"]
"#,
            "palette-closed",
        );
        let here = dunce::canonicalize(&dir)
            .unwrap()
            .to_string_lossy()
            .to_string();
        std::fs::write(dir.join("github/main.sh"), PICKS.replace("PROJECT", &here)).unwrap();
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        plugins.set_projects(vec![here.clone()]);
        let added = plugins.add(&here, None).unwrap();
        plugins.enable(&added.id, "board", true).unwrap();
        let commands = || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, _)| name == PLUGIN_PALETTE)
                .map(|(_, payload)| payload["commands"].as_array().map_or(0, Vec::len))
                .collect::<Vec<_>>()
        };
        for _ in 0..50 {
            if !commands().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(commands(), [4]);
        plugins.set_projects(Vec::new());
        assert_eq!(commands(), [4, 0]);
        let refused = plugins
            .palette_pick(&added.id, "board", "first", &here, None)
            .unwrap_err();
        assert_eq!(refused, "the board plugin has no such command here");
    }

    #[cfg(unix)]
    #[test]
    fn shows_a_plugin_s_page_and_carries_what_goes_either_way() {
        let home = Scratch::absent("plugins-view-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "pages"
path = "github"
description = "A page."
version = "1.0.0"
run = ["sh", "main.sh"]
view = "full"

[[plugin]]
name = "quiet"
path = "quiet"
description = "No page."
version = "1.0.0"
run = ["sh", "main.sh"]
"#,
            "view",
        );
        std::fs::create_dir_all(dir.join("quiet")).unwrap();
        let project = dunce::canonicalize(&dir).unwrap();
        let here = project.to_string_lossy().to_string();
        std::fs::write(dir.join("github/main.sh"), PAGES.replace("PROJECT", &here)).unwrap();
        std::fs::write(dir.join("quiet/main.sh"), UNSEEN.replace("PROJECT", &here)).unwrap();
        std::fs::write(dir.join("github/view.html"), "<p>from disk</p>").unwrap();
        std::fs::write(dir.join("escape.html"), "<p>escaped</p>").unwrap();

        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        let added = plugins.add(&here, None).unwrap();
        plugins.enable(&added.id, "pages", true).unwrap();
        plugins.enable(&added.id, "quiet", true).unwrap();

        let wait = |event: &'static str, ok: &dyn Fn(&serde_json::Value) -> bool| {
            for _ in 0..50 {
                let found = recorder
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .rev()
                    .find(|(name, payload)| name == event && ok(payload))
                    .map(|(_, payload)| payload.clone());
                if let Some(payload) = found {
                    return payload;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("nothing said {event}");
        };
        let pages = || -> Vec<serde_json::Value> {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, payload)| name == PLUGIN_VIEW && payload["plugin"] == "pages")
                .map(|(_, payload)| payload.clone())
                .collect()
        };

        // The page it sent as it came up, in the room its manifest asks
        // for, and shown at once.
        let first = wait(PLUGIN_VIEW, &|payload| payload["open"] == true);
        assert_eq!(first["source"], added.id);
        assert_eq!(first["plugin"], "pages");
        assert_eq!(first["project"], here);
        assert_eq!(first["width"], "full");
        assert_eq!(first["html"], "<h1>Board</h1>");

        // Data for the page, which is kept nowhere.
        let data = wait(PLUGIN_VIEW_DATA, &|payload| {
            !payload["data"]["rows"].is_null()
        });
        assert_eq!(data["source"], added.id);
        assert_eq!(data["plugin"], "pages");
        assert_eq!(data["project"], here);
        assert_eq!(data["data"]["rows"], 2);

        // The last page it sent, once the one from a file and the one from
        // outside its directory have both been through.
        let last = wait(PLUGIN_VIEW, &|payload| payload["html"] == "<p>last</p>");
        assert_eq!(last["open"], false);
        let sent = pages();
        assert_eq!(
            sent.len(),
            3,
            "the page outside the directory is no page: {sent:?}"
        );
        assert_eq!(sent[1]["html"], "<p>from disk</p>");
        assert_eq!(sent[1]["width"], "full");
        assert!(
            !sent.iter().any(|page| page["html"] == "<p>escaped</p>"),
            "{sent:?}"
        );

        // A plugin whose manifest declares no view has no page, whatever
        // it sends; what it says otherwise is heard.
        let notify = wait(NOTIFY_REQUEST, &|payload| payload["text"] == "no view here");
        assert_eq!(notify["cwd"], here);
        assert!(
            !recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .any(|(name, payload)| name == PLUGIN_VIEW && payload["plugin"] == "quiet"),
            "a plugin with no view in its manifest shows no page"
        );

        // A message from the page reaches the plugin, which answers the
        // page.
        plugins
            .view_message(
                &added.id,
                "pages",
                &here,
                &serde_json::json!({ "want": "rows" }),
                false,
            )
            .unwrap();
        let answer = wait(PLUGIN_VIEW_DATA, &|payload| {
            payload["data"]["got"] == "pong"
        });
        assert_eq!(answer["plugin"], "pages");
        // A click for a plugin that is not there leaves nothing it could
        // answer later.
        let refused = plugins
            .view_message(&added.id, "missing", &here, &serde_json::json!({}), true)
            .unwrap_err();
        assert_eq!(refused, "the plugin is not running");
        assert!(plugins.inner.acts.lock().unwrap().is_empty());

        // Off, and the page it left goes with it.
        plugins.enable(&added.id, "pages", false).unwrap();
        let gone = wait(PLUGIN_VIEW, &|payload| payload["html"] == "");
        assert_eq!(gone["plugin"], "pages");
        assert_eq!(gone["project"], here);
        assert_eq!(gone["width"], "full");
        assert_eq!(gone["open"], false);
        // Nothing is left to say a second time.
        let count = pages().len();
        plugins.enable(&added.id, "pages", false).unwrap();
        assert_eq!(pages().len(), count);

        plugins.enable(&added.id, "quiet", false).unwrap();
    }

    #[test]
    fn takes_a_section_apart_and_drops_what_is_not_a_row() {
        let message = serde_json::json!({
            "type": "section",
            "id": "pull-request",
            "title": "Pull request",
            "detail": "main, 2 ahead",
            "folded": true,
            "project": "/p",
            "rows": [
                {
                    "id": "a",
                    "label": "A",
                    "state": "waiting",
                    "actions": [{ "id": "open", "label": "Open" }, { "id": "", "label": "No" }],
                    "default": "nowhere"
                },
                { "id": "b", "label": "B", "state": "unsure" },
                { "id": "c" },
                "not a row",
                {
                    "id": "d",
                    "label": "D",
                    "actions": [{
                        "id": "run",
                        "label": "Run",
                        "input": [
                            { "id": "m", "label": "M", "kind": "choice", "options": [{ "id": "x", "label": "X" }] },
                            { "id": "n", "label": "N", "kind": "odd" }
                        ]
                    }],
                    "default": "run",
                    "facts": [
                        { "label": "CI", "text": "3 of 4 passed", "state": "busy" },
                        { "label": "Review", "text": "" },
                        { "label": "", "text": "nameless" },
                        { "label": "Odd", "state": "unsure" },
                        "not a fact",
                        { "label": 4 }
                    ]
                }
            ],
            "actions": [{ "id": "refresh", "label": "Refresh" }, { "id": "nameless" }]
        });
        let greeting = Hello {
            name: "board".to_string(),
            version: "1.0.0".to_string(),
            tools: Vec::new(),
            sections: vec![
                serde_json::json!({ "id": "checks" }),
                serde_json::json!({ "id": "pull-request" }),
            ],
            view: None,
        };
        let section = checked_section("src-1", "board", &message, Some(&greeting), None).unwrap();
        assert_eq!(section.source, "src-1");
        assert_eq!(section.plugin, "board");
        assert_eq!(section.section, "pull-request");
        assert_eq!(
            section
                .rows
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "d"]
        );
        assert_eq!(section.rows[0].state.as_deref(), Some("waiting"));
        assert_eq!(section.rows[0].actions.as_ref().unwrap().len(), 1);
        assert_eq!(section.rows[0].default, None);
        assert_eq!(section.rows[1].default.as_deref(), Some("run"));
        // A row says nothing when opened unless it names facts, and a fact
        // that is not one is dropped without its row.
        assert!(section.rows[0].facts.is_empty());
        assert_eq!(
            section.rows[1].facts,
            [
                Fact {
                    label: "CI".to_string(),
                    text: Some("3 of 4 passed".to_string()),
                    state: Some("busy".to_string()),
                },
                Fact {
                    label: "Review".to_string(),
                    text: None,
                    state: None,
                },
            ]
        );
        let many = serde_json::json!({
            "id": "checks",
            "project": "/p",
            "rows": [{
                "id": "a",
                "label": "A",
                "facts": (0..12).map(|n| serde_json::json!({ "label": format!("f{n}") })).collect::<Vec<_>>()
            }, { "id": "b", "label": "B", "facts": "not a list" }]
        });
        let many = checked_section("src-1", "board", &many, None, None).unwrap();
        assert_eq!(many.rows[0].facts.len(), FACTS);
        assert!(many.rows[1].facts.is_empty());
        // Rows with no session are the whole project's.
        assert_eq!(many.session, None);
        let fields = section.rows[1].actions.as_ref().unwrap()[0]
            .input
            .as_ref()
            .unwrap();
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].options.as_ref().unwrap()[0].id, "x");
        assert_eq!(section.actions.len(), 1);
        assert_eq!(section.actions[0].id, "refresh");
        assert_eq!(section.detail.as_deref(), Some("main, 2 ahead"));
        assert!(section.folded);
        // Second of the two the greeting declared.
        assert_eq!(section.order, 1);
        // Without the greeting it stands after every section that is named
        // in one.
        assert_eq!(
            checked_section("src-1", "board", &message, None, None)
                .unwrap()
                .order,
            u32::MAX
        );

        // A section is named as a tool is, and is for one project.
        let named = |id: &str| serde_json::json!({ "id": id, "project": "/p", "rows": [] });
        assert!(checked_section("src-1", "board", &named("Pull request"), None, None).is_none());
        assert!(checked_section("src-1", "board", &named(""), None, None).is_none());
        assert!(checked_section("src-1", "board", &named("pull-request"), None, None).is_some());
        assert!(checked_section(
            "src-1",
            "board",
            &serde_json::json!({ "id": "checks" }),
            None,
            None
        )
        .is_none());

        // A section that says nothing else is itself, empty, open, and last.
        let untitled = checked_section(
            "src-1",
            "board",
            &serde_json::json!({ "id": "checks", "project": "/p", "detail": "" }),
            Some(&greeting),
            None,
        )
        .unwrap();
        assert_eq!(untitled.title, "checks");
        assert!(untitled.rows.is_empty());
        assert!(untitled.actions.is_empty());
        assert_eq!(untitled.detail, None);
        assert!(!untitled.folded);
        assert_eq!(untitled.order, 0);
    }

    #[test]
    fn refuses_a_location_or_a_ref_that_git_would_read_as_an_option() {
        let home = Scratch::absent("plugins-arguments-home");
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let root = home.join(".chord").join("plugins");

        let smuggled = "--upload-pack=touch /tmp/workbench-never-written";
        let refused = plugins.add(smuggled, None).unwrap_err();
        assert!(refused.contains("may not start with a dash"), "{refused}");
        assert!(!root.join(source_id(smuggled)).exists(), "nothing was run");

        let url = "file:///srv/plugins.git";
        assert_eq!(
            plugins.add(url, Some("-x")).unwrap_err(),
            "the ref may hold letters, digits, dot, slash, dash and underscore"
        );
        let refused = plugins.add(url, Some("main;touch x")).unwrap_err();
        assert!(refused.contains("the ref may hold"), "{refused}");
        assert!(!root.join(source_id(url)).exists(), "nothing was cloned");
        assert!(plugins.list().is_empty());

        assert!(plain_reference("release/1.2.x"));
        assert!(!plain_reference("--upload-pack=x"));
        assert!(!plain_reference(""));
    }

    /// A repository with the manifest given in it, committed on main, for
    /// a source to be cloned from.
    fn upstream_with(manifest: &str, name: &str) -> Scratch {
        let dir = source_with(manifest, name);
        let g = |args: &[&str]| git(&dir, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "start"]);
        dir
    }

    #[test]
    #[cfg(unix)]
    fn offers_the_sources_it_knows_and_fetches_one_when_asked() {
        let home = Scratch::absent("plugins-known-home");
        let upstream = upstream_with(GOOD, "known-upstream");
        let list = format!(
            "[[source]]\nid = \"labs\"\nrepository = \"file://{}\"\nref = \"main\"\n\n\
             [[source.plugin]]\nname = \"github\"\ndescription = \"Pull requests.\"\n",
            upstream.display()
        );
        let known = crate::known::known_from(&list).unwrap();
        let plugins = Plugins::with_known(&home, Arc::new(Recorder::default()), known);

        // Offered before anything is fetched: the list's word, every
        // plugin off, and nothing to check or update.
        let listed = plugins.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "known-labs");
        assert!(listed[0].known);
        assert_eq!(listed[0].commit, None);
        assert_eq!(listed[0].reference.as_deref(), Some("main"));
        assert_eq!(listed[0].plugins.len(), 1);
        assert_eq!(listed[0].plugins[0].declared.name, "github");
        assert_eq!(listed[0].plugins[0].declared.description, "Pull requests.");
        assert!(listed[0].plugins[0].declared.run.is_empty());
        assert!(!listed[0].plugins[0].enabled);
        assert_eq!(listed[0].plugins[0].state, State::Off);

        // Nothing runs from a source that is not there.
        assert_eq!(
            plugins.enable("known-labs", "github", true).unwrap_err(),
            "fetch the source first"
        );
        assert_eq!(
            plugins.fetch("src-1").unwrap_err(),
            "that source is not one the app offers"
        );

        // Fetched: the manifest's word, under the id the list gives.
        let fetched = plugins.fetch("known-labs").unwrap();
        assert_eq!(fetched.id, "known-labs");
        assert!(fetched.known);
        assert!(fetched.commit.is_some());
        assert_eq!(fetched.plugins[0].declared.run, ["sh", "main.sh"]);
        assert_eq!(fetched.plugins[0].declared.tools, ["pr", "checks"]);
        let listed = plugins.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "known-labs");
        assert!(listed[0].known);
        assert!(listed[0].commit.is_some());
        assert_eq!(
            plugins.fetch("known-labs").unwrap_err(),
            "that source is fetched already"
        );

        // Removed, it is offered again, and unfetched.
        plugins.remove("known-labs").unwrap();
        let listed = plugins.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "known-labs");
        assert!(listed[0].known);
        assert_eq!(listed[0].commit, None);
        assert_eq!(listed[0].plugins[0].declared.description, "Pull requests.");
    }

    /// A list naming one source, `labs`, at `repository`, with `former`
    /// addresses.
    fn labs_list(repository: &str, former: &[&str]) -> Vec<KnownSource> {
        let former: Vec<String> = former.iter().map(|f| format!("\"{f}\"")).collect();
        let list = format!(
            "[[source]]\nid = \"labs\"\nrepository = \"{repository}\"\nformer = [{}]\nref = \"main\"\n\n\
             [[source.plugin]]\nname = \"github\"\ndescription = \"Pull requests.\"\n",
            former.join(", ")
        );
        crate::known::known_from(&list).unwrap()
    }

    /// The state file of a home, read back.
    fn state_of(home: &Path) -> serde_json::Value {
        let text =
            std::fs::read_to_string(crate::home::dir(home).join("plugins/state.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// A home with `known-labs` fetched from `old`, with a plugin enabled
    /// and a build remembered, and the commit it was built at.
    #[cfg(unix)]
    fn home_fetched_from(old: &str, name: &str) -> (Scratch, String) {
        let home = Scratch::absent(name);
        let plugins =
            Plugins::with_known(&home, Arc::new(Recorder::default()), labs_list(old, &[]));
        let fetched = plugins.fetch("known-labs").unwrap();
        let commit = fetched.commit.unwrap();
        let path = crate::home::dir(&home).join("plugins/state.json");
        let mut state = state_of(&home);
        state["sources"][0]["enabled"] = serde_json::json!(["github"]);
        state["sources"][0]["built"] = serde_json::json!({ "github": commit });
        std::fs::write(&path, state.to_string()).unwrap();
        (home, commit)
    }

    #[cfg(unix)]
    fn remote_of(home: &Path) -> String {
        let repo = crate::home::dir(home).join("plugins/known-labs/repo");
        git(&repo, &["remote", "get-url", "origin"]).unwrap()
    }

    #[test]
    #[cfg(unix)]
    fn a_source_stored_under_a_former_address_moves_to_the_current_one() {
        let old_upstream = upstream_with(GOOD, "moves-old");
        let new_upstream = upstream_with(GOOD, "moves-new");
        let old = format!("file://{}", old_upstream.display());
        let new = format!("file://{}", new_upstream.display());
        let (home, commit) = home_fetched_from(&old, "plugins-moves-home");
        assert_eq!(remote_of(&home), old);

        let plugins = Plugins::with_known(
            &home,
            Arc::new(Recorder::default()),
            labs_list(&new, &[&old]),
        );
        let state = state_of(&home);
        assert_eq!(state["sources"].as_array().unwrap().len(), 1);
        assert_eq!(state["sources"][0]["id"], "known-labs");
        assert_eq!(state["sources"][0]["location"], new);
        assert_eq!(
            state["sources"][0]["enabled"],
            serde_json::json!(["github"])
        );
        assert_eq!(state["sources"][0]["built"]["github"], commit);
        assert_eq!(remote_of(&home), new);
        let listed = plugins.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].location, new);
        assert!(listed[0].plugins[0].enabled);
    }

    #[test]
    #[cfg(unix)]
    fn a_source_already_on_the_current_address_is_left_alone() {
        let old_upstream = upstream_with(GOOD, "stays-old");
        let new_upstream = upstream_with(GOOD, "stays-new");
        let old = format!("file://{}", old_upstream.display());
        let new = format!("file://{}", new_upstream.display());
        let (home, _) = home_fetched_from(&new, "plugins-stays-home");
        let path = crate::home::dir(&home).join("plugins/state.json");
        let before = std::fs::read_to_string(&path).unwrap();
        Plugins::with_known(
            &home,
            Arc::new(Recorder::default()),
            labs_list(&new, &[&old]),
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert_eq!(remote_of(&home), new);
        // An address the list does not name as a former one is left too.
        let other = format!("{new}-other");
        let (home, _) = home_fetched_from(&old, "plugins-stays-other-home");
        Plugins::with_known(&home, Arc::new(Recorder::default()), labs_list(&other, &[]));
        assert_eq!(state_of(&home)["sources"][0]["location"], old);
        assert_eq!(remote_of(&home), old);
    }

    #[test]
    #[cfg(unix)]
    fn a_move_that_fails_leaves_the_source_on_its_old_address() {
        let old_upstream = upstream_with(GOOD, "fails-old");
        let old = format!("file://{}", old_upstream.display());
        let new = "file:///nowhere/new".to_string();

        // The checkout is gone, so its remote cannot be changed.
        let (home, commit) = home_fetched_from(&old, "plugins-fails-home");
        std::fs::remove_dir_all(crate::home::dir(&home).join("plugins/known-labs/repo")).unwrap();
        Plugins::with_known(
            &home,
            Arc::new(Recorder::default()),
            labs_list(&new, &[&old]),
        );
        let state = state_of(&home);
        assert_eq!(state["sources"][0]["location"], old);
        assert_eq!(
            state["sources"][0]["enabled"],
            serde_json::json!(["github"])
        );
        assert_eq!(state["sources"][0]["built"]["github"], commit);

        // The state cannot be written, so the remote goes back.
        let (home, _) = home_fetched_from(&old, "plugins-fails-write-home");
        let folder = crate::home::dir(&home).join("plugins");
        let set_mode = |bits| {
            let mut mode = std::fs::metadata(&folder).unwrap().permissions();
            std::os::unix::fs::PermissionsExt::set_mode(&mut mode, bits);
            std::fs::set_permissions(&folder, mode).unwrap();
        };
        set_mode(0o555);
        let readonly = std::fs::File::create(folder.join("probe")).is_err();
        Plugins::with_known(
            &home,
            Arc::new(Recorder::default()),
            labs_list(&new, &[&old]),
        );
        set_mode(0o755);
        if readonly {
            assert_eq!(state_of(&home)["sources"][0]["location"], old);
            assert_eq!(remote_of(&home), old);
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_source_of_the_user_s_own_is_listed_beside_the_ones_offered() {
        let home = Scratch::absent("plugins-known-own-home");
        let upstream = upstream_with(GOOD, "known-own-upstream");
        let list = "[[source]]\nid = \"labs\"\nrepository = \"https://example.com/labs.git\"\n\
                    ref = \"main\"\n[[source.plugin]]\nname = \"github\"\ndescription = \"Pull requests.\"\n";
        let known = crate::known::known_from(list).unwrap();
        let plugins = Plugins::with_known(&home, Arc::new(Recorder::default()), known);
        let added = plugins
            .add(&format!("file://{}", upstream.display()), Some("main"))
            .unwrap();
        assert!(!added.known);
        let listed = plugins.list();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, added.id);
        assert!(!listed[0].known);
        assert_eq!(listed[1].id, "known-labs");
        assert!(listed[1].known);
    }

    #[test]
    #[cfg(unix)]
    fn adds_a_repository_by_cloning_it_and_checks_for_a_newer_commit() {
        let home = Scratch::absent("plugins-clone-home");
        let upstream = source_with(GOOD, "upstream");
        let g = |args: &[&str]| git(&upstream, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "start"]);
        let first = g(&["rev-parse", "HEAD"]);
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let added = plugins
            .add(&format!("file://{}", upstream.display()), Some("main"))
            .unwrap();
        assert_eq!(added.kind, "git");
        assert_eq!(added.commit.as_deref(), Some(first.as_str()));
        assert_eq!(added.plugins[0].declared.name, "github");
        assert_eq!(plugins.check(&added.id).unwrap(), None);

        std::fs::write(upstream.join("github/extra.txt"), "x").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "more"]);
        let second = g(&["rev-parse", "HEAD"]);
        assert_eq!(
            plugins.check(&added.id).unwrap().as_deref(),
            Some(second.as_str())
        );
        assert_eq!(plugins.list()[0].newer.as_deref(), Some(second.as_str()));
        let updated = plugins.update(&added.id).unwrap();
        assert_eq!(updated.commit.as_deref(), Some(second.as_str()));
        assert_eq!(updated.newer, None);

        // A repository whose manifest is wrong adds nothing.
        let bad = source_with(
            "[[plugin]]\nname = \"x\"\npath = \"nowhere\"\nrun = [\"sh\"]\n",
            "bad-upstream",
        );
        let b = |args: &[&str]| git(&bad, args).unwrap();
        b(&["init", "-q", "-b", "main"]);
        b(&["config", "user.email", "t@example.com"]);
        b(&["config", "user.name", "T"]);
        b(&["add", "."]);
        b(&["commit", "-q", "-m", "start"]);
        let error = plugins
            .add(&format!("file://{}", bad.display()), None)
            .unwrap_err();
        assert!(error.contains("no directory"), "{error}");
        assert_eq!(plugins.list().len(), 1);
    }

    /// A plugin whose script its build writes, and which greets once it is
    /// run.
    #[cfg(unix)]
    const GREETER: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"made","version":"1.0.0"}'
while IFS= read -r line; do
  case "$line" in
    *'"type":"stop"'*) exit 0;;
  esac
done
"#;

    #[cfg(unix)]
    const BUILDS: &str = r#"
[[plugin]]
name = "made"
path = "github"
description = "Built before it runs."
version = "1.0.0"
run = ["sh", "made.sh"]
build = ["sh", "build.sh"]
"#;

    #[cfg(unix)]
    #[test]
    fn builds_a_plugin_before_it_runs_and_builds_it_again_when_the_source_moves() {
        let home = Scratch::absent("plugins-build-home");
        let counter_dir = Scratch::new("plugins-builds");
        let counter = counter_dir.join("builds.txt");
        let upstream = source_with(BUILDS, "builds");
        std::fs::write(upstream.join("github/greeter"), GREETER).unwrap();
        std::fs::write(
            upstream.join("github/build.sh"),
            format!(
                "#!/bin/sh\necho built >> {}\ncp greeter made.sh\n",
                counter.display()
            ),
        )
        .unwrap();
        let g = |args: &[&str]| git(&upstream, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.email", "t@example.com"]);
        g(&["config", "user.name", "T"]);
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "start"]);

        // The script the plugin runs is not in the source: the manifest
        // stands because a build is what writes it.
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        let added = plugins
            .add(&format!("file://{}", upstream.display()), Some("main"))
            .unwrap();
        assert_eq!(added.plugins[0].declared.build, ["sh", "build.sh"]);

        let builds = || -> usize {
            std::fs::read_to_string(&counter)
                .unwrap_or_default()
                .lines()
                .count()
        };
        let came_up = || {
            for _ in 0..600 {
                std::thread::sleep(Duration::from_millis(100));
                if plugins.list()[0].plugins[0].state == State::Running {
                    return true;
                }
            }
            false
        };
        plugins.enable(&added.id, "made", true).unwrap();
        assert!(came_up(), "{:?}", plugins.list());
        assert_eq!(builds(), 1);
        assert!(recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|(event, payload)| event == PLUGIN_STATE && payload["state"] == "building"));

        // Off and on again is the same commit, so the build is not run a
        // second time.
        plugins.enable(&added.id, "made", false).unwrap();
        plugins.enable(&added.id, "made", true).unwrap();
        assert!(came_up(), "{:?}", plugins.list());
        assert_eq!(builds(), 1);

        // A newer commit is a build of its own.
        std::fs::write(upstream.join("github/extra.txt"), "x").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "more"]);
        plugins.update(&added.id).unwrap();
        assert!(came_up(), "{:?}", plugins.list());
        assert_eq!(builds(), 2);
        plugins.enable(&added.id, "made", false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_fails_says_so_on_the_row_and_starts_nothing() {
        let home = Scratch::absent("plugins-build-fails-home");
        let dir = source_with(BUILDS, "build-fails");
        std::fs::write(
            dir.join("github/build.sh"),
            "#!/bin/sh\necho 'src/main.ts(3,1): error TS1005' >&2\nexit 2\n",
        )
        .unwrap();
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();

        let settled = || -> PluginInfo {
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(100));
                let plugin = plugins.list().swap_remove(0).plugins.swap_remove(0);
                if plugin.state == State::Failed {
                    return plugin;
                }
            }
            plugins.list().swap_remove(0).plugins.swap_remove(0)
        };
        plugins.enable(&added.id, "made", true).unwrap();
        let failed = settled();
        assert_eq!(failed.state, State::Failed);
        assert_eq!(
            failed.detail.as_deref(),
            Some("build failed: src/main.ts(3,1): error TS1005")
        );
        assert!(plugins.tools().is_empty());

        // A build that goes through and writes nothing is no better: the
        // script it was for is still not there.
        plugins.enable(&added.id, "made", false).unwrap();
        std::fs::write(dir.join("github/build.sh"), "#!/bin/sh\nexit 0\n").unwrap();
        plugins.enable(&added.id, "made", true).unwrap();
        let failed = settled();
        assert_eq!(
            failed.detail.as_deref(),
            Some("made.sh is not in its directory")
        );
        plugins.enable(&added.id, "made", false).unwrap();
    }

    #[test]
    fn a_root_is_in_a_project_when_it_is_the_project_or_under_it() {
        assert!(inside("/srv/orbit", "/srv/orbit"));
        assert!(inside("/srv/orbit/", "/srv/orbit"));
        assert!(inside("/srv/orbit/src/cache", "/srv/orbit"));
        assert!(inside(r"C:\work\app\src", r"C:\work\app"));
        assert!(!inside("/srv/orbit-api", "/srv/orbit"));
        assert!(!inside("/srv", "/srv/orbit"));
    }

    #[cfg(unix)]
    #[test]
    fn tells_a_plugin_the_app_the_projects_the_sessions_and_the_tree() {
        let home = Scratch::absent("plugins-told-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "ears"
path = "github"
description = "Listens."
version = "1.0.0"
run = ["sh", "main.sh"]
"#,
            "told",
        );
        std::fs::write(dir.join("github/main.sh"), RECORDS).unwrap();
        let received = dir.join("github/received.txt");

        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        plugins.set_projects(vec!["/one".to_string(), "/two".to_string()]);
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        plugins.enable(&added.id, "ears", true).unwrap();

        let told = || -> Vec<serde_json::Value> {
            std::fs::read_to_string(&received)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        };
        // The plugin writes each line down on its own time.
        let wait = |count: usize| -> Vec<serde_json::Value> {
            for _ in 0..50 {
                let lines = told();
                if lines.len() >= count {
                    return lines;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            told()
        };

        // The greeting comes first, with the app and the projects open.
        let greeting = wait(1);
        assert_eq!(greeting.len(), 1, "{greeting:?}");
        assert_eq!(greeting[0]["type"], "hello");
        assert_eq!(greeting[0]["app"], env!("CARGO_PKG_VERSION"));
        assert_eq!(greeting[0]["projects"][0], "/one");
        assert_eq!(greeting[0]["projects"][1], "/two");

        // One project opened, one closed, and nothing of the one that
        // stayed open.
        plugins.set_projects(vec!["/two".to_string(), "/three".to_string()]);
        let projects = wait(3);
        assert_eq!(projects.len(), 3, "{projects:?}");
        assert_eq!(projects[1]["type"], "project");
        assert_eq!(projects[1]["event"], "opened");
        assert_eq!(projects[1]["path"], "/three");
        assert_eq!(projects[2]["event"], "closed");
        assert_eq!(projects[2]["path"], "/one");

        // The tree moved under an open project, and then somewhere no
        // project is.
        plugins.tree_moved("/two/src");
        plugins.tree_moved("/elsewhere");
        let tree = wait(4);
        assert_eq!(tree[3]["type"], "tree");
        assert_eq!(tree[3]["project"], "/two");

        // A session whose id is known at the spawn, one whose agent minted
        // its own, and a shell, which is no session at all.
        plugins.session_started("pty-1", started(Some("s-1"), Some("t-1"), "/two"));
        plugins.session_ended("pty-1");
        plugins.session_started("pty-2", started(None, Some("t-2"), "/three"));
        plugins.session_identified("pty-2", "s-2");
        plugins.session_ended("pty-3");
        let sessions = wait(7);
        // Seven lines in all: nothing was said of the tree outside the
        // projects, of the pty that had no session, or of the project that
        // stayed open.
        assert_eq!(sessions.len(), 7, "{sessions:?}");
        assert_eq!(sessions[4]["type"], "session");
        assert_eq!(sessions[4]["event"], "started");
        assert_eq!(sessions[4]["id"], "s-1");
        assert_eq!(sessions[4]["project"], "/two");
        assert_eq!(sessions[4]["cwd"], "/two");
        assert!(sessions[4].get("startedBy").is_none());
        assert_eq!(sessions[4]["worktree"], false);
        assert!(sessions[4].get("branch").is_none());
        assert_eq!(sessions[5]["event"], "ended");
        assert_eq!(sessions[5]["id"], "s-1");
        assert_eq!(sessions[5]["project"], "/two");
        assert_eq!(sessions[6]["event"], "started");
        assert_eq!(sessions[6]["id"], "s-2");
        assert_eq!(sessions[6]["project"], "/three");

        plugins.enable(&added.id, "ears", false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn tells_a_session_again_as_its_name_or_its_starter_s_id_changes() {
        let home = Scratch::absent("plugins-renamed-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "ears"
path = "github"
description = "Listens."
version = "1.0.0"
run = ["sh", "main.sh"]
"#,
            "renamed",
        );
        std::fs::write(dir.join("github/main.sh"), RECORDS).unwrap();
        let received = dir.join("github/received.txt");
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        plugins.enable(&added.id, "ears", true).unwrap();
        // The lines heard after the greeting, once there are `count`.
        let wait = |count: usize| -> Vec<serde_json::Value> {
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                let lines: Vec<serde_json::Value> = std::fs::read_to_string(&received)
                    .unwrap_or_default()
                    .lines()
                    .skip(1)
                    .filter_map(|line| serde_json::from_str(line).ok())
                    .collect();
                if lines.len() >= count || Instant::now() > until {
                    assert_eq!(lines.len(), count, "{lines:?}");
                    return lines;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let news =
            |value: serde_json::Value| -> SessionNews { serde_json::from_value(value).unwrap() };

        // Nothing names the first; the second starts with a name.
        plugins.session_started("pty-1", started(Some("lead-1"), Some("t-1"), "/two"));
        plugins.session_started(
            "pty-2",
            Started {
                name: Some(" Author: jitter "),
                starter: Some("lead-1"),
                ..started(Some("kid-1"), Some("t-2"), "/two")
            },
        );
        let lines = wait(2);
        assert!(lines[0].as_object().unwrap().contains_key("name"));
        assert!(lines[0]["name"].is_null());
        assert_eq!(lines[1]["name"], "Author: jitter");
        assert_eq!(lines[1]["startedBy"], "lead-1");

        // Said again as it is, or with no starter, it is not told again.
        for same in [
            serde_json::json!({ "id": "kid-1", "name": "Author: jitter", "starter": "lead-1" }),
            serde_json::json!({ "id": "kid-1", "name": " Author: jitter " }),
            serde_json::json!({ "id": "kid-1", "name": "Author: jitter", "starter": "" }),
        ] {
            assert_eq!(plugins.session_told("/two", &news(same), None), ["pty-2"]);
        }
        // A new name is told at once, and leaves the starter as it was.
        plugins.session_told(
            "/two",
            &news(serde_json::json!({ "id": "kid-1", "name": "Jitter" })),
            None,
        );
        let lines = wait(3);
        assert_eq!(lines[2]["event"], "started");
        assert_eq!(lines[2]["id"], "kid-1");
        assert_eq!(lines[2]["name"], "Jitter");
        assert_eq!(lines[2]["startedBy"], "lead-1");

        // The starter goes by a new id: the running session is told again
        // under it, and so is one that has ended, as ended.
        plugins.session_told(
            "/two",
            &news(serde_json::json!({ "id": "kid-1", "name": "Jitter", "starter": "lead-2" })),
            None,
        );
        let over = news(serde_json::json!({
            "id": "kid-0",
            "name": "Docs",
            "starter": "lead-2",
            "ended": { "cwd": "/two/.claude/worktrees/docs", "madeWorktree": true },
        }));
        assert!(plugins.session_told("/two", &over, Some("docs")).is_empty());
        let lines = wait(5);
        assert_eq!(lines[3]["event"], "started");
        assert_eq!(lines[3]["startedBy"], "lead-2");
        assert_eq!(lines[3]["name"], "Jitter");
        assert_eq!(
            lines[4],
            serde_json::json!({
                "type": "session",
                "event": "ended",
                "id": "kid-0",
                "project": "/two",
                "cwd": "/two/.claude/worktrees/docs",
                "name": "Docs",
                "worktree": true,
                "branch": "docs",
                "startedBy": "lead-2",
            })
        );

        // The starter's own line names the session it goes on from, as it
        // starts and as it ends, and is told again only where that changes.
        plugins.session_started(
            "pty-3",
            Started {
                continues: Some("lead-1"),
                ..started(None, Some("t-1"), "/two")
            },
        );
        plugins.session_identified("pty-3", "lead-2");
        for same in [
            serde_json::json!({ "id": "lead-2", "continues": "lead-1" }),
            serde_json::json!({ "id": "lead-2" }),
            serde_json::json!({ "id": "lead-2", "continues": "lead-2" }),
        ] {
            assert_eq!(plugins.session_told("/two", &news(same), None), ["pty-3"]);
        }
        let lines = wait(6);
        assert_eq!(lines[5]["id"], "lead-2");
        assert_eq!(lines[5]["continues"], "lead-1");
        assert!(lines[..5]
            .iter()
            .all(|line| line.get("continues").is_none()));
        plugins.session_told(
            "/two",
            &news(serde_json::json!({ "id": "lead-2", "continues": "lead-0" })),
            None,
        );
        plugins.session_ended("pty-3");
        let lines = wait(8);
        assert_eq!(lines[6]["event"], "started");
        assert_eq!(lines[6]["continues"], "lead-0");
        assert_eq!(lines[7]["event"], "ended");
        assert_eq!(lines[7]["continues"], "lead-0");

        // One said to have ended that still runs is not told as ended, and
        // one not running that is not said to have ended is not told of.
        let running = news(serde_json::json!({
            "id": "kid-1", "name": "Jitter", "starter": "lead-2", "ended": { "cwd": "/two" },
        }));
        assert_eq!(plugins.session_told("/two", &running, None), ["pty-2"]);
        let unknown = news(serde_json::json!({ "id": "kid-9", "name": "Gone" }));
        assert!(plugins.session_told("/two", &unknown, None).is_empty());
        // A name that is gone is told as null, and leaves the starter.
        plugins.session_told("/two", &news(serde_json::json!({ "id": "kid-1" })), None);
        let lines = wait(9);
        assert_eq!(lines[8]["event"], "started");
        assert!(lines[8].as_object().unwrap().contains_key("name"));
        assert!(lines[8]["name"].is_null());
        assert_eq!(lines[8]["startedBy"], "lead-2");
        plugins.session_ended("pty-2");
        let lines = wait(10);
        assert_eq!(lines[9]["event"], "ended");
        assert!(lines[9]["name"].is_null());
        assert_eq!(lines[9]["startedBy"], "lead-2");

        plugins.enable(&added.id, "ears", false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn puts_a_plugin_s_rows_and_mark_on_a_session_and_opens_what_an_action_asks() {
        let home = Scratch::absent("plugins-session-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "board"
path = "github"
description = "Session rows."
version = "1.0.0"
run = ["sh", "main.sh"]
"#,
            "session-rows",
        );
        let here = dunce::canonicalize(&dir)
            .unwrap()
            .to_string_lossy()
            .to_string();
        std::fs::write(
            dir.join("github/main.sh"),
            SESSIONS.replace("PROJECT", &here),
        )
        .unwrap();
        let received = dir.join("github/received.txt");
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        // Two sessions run before the plugin starts: one in a worktree of
        // the project, and one the first started.
        let worktree = format!("{here}/.worktrees/fix");
        plugins.session_started(
            "pty-1",
            Started {
                session: Some("s-1"),
                token: Some("t-1"),
                project: &here,
                cwd: &worktree,
                name: None,
                starter: None,
                continues: None,
                worktree: true,
                branch: Some("fix"),
                by: None,
            },
        );
        plugins.session_started(
            "pty-2",
            Started {
                session: Some("s-2"),
                token: Some("t-2"),
                project: &here,
                cwd: &here,
                name: None,
                starter: Some("s-1"),
                continues: None,
                worktree: false,
                branch: Some("ignored without a worktree"),
                by: None,
            },
        );
        let added = plugins.add(&here, None).unwrap();
        plugins.enable(&added.id, "board", true).unwrap();

        let events = |event: &str| -> Vec<serde_json::Value> {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, _)| name == event)
                .map(|(_, payload)| payload.clone())
                .collect()
        };
        let wait = |event: &'static str, ok: &dyn Fn(&serde_json::Value) -> bool| {
            for _ in 0..50 {
                if let Some(payload) = events(event).into_iter().rev().find(|payload| ok(payload)) {
                    return payload;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("nothing said {event}");
        };

        // The sessions already running are told after the greeting, with
        // where each runs and who started it.
        let section = wait(PLUGIN_SECTION, &|payload| payload["session"] == "t-1");
        let mark = wait(PLUGIN_MARK, &|payload| payload["session"] == "t-1");
        let dot = wait(PLUGIN_MARK, &|payload| payload["session"] == "t-2");
        let told: Vec<serde_json::Value> = std::fs::read_to_string(&received)
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        assert_eq!(told[0]["type"], "hello");
        let s1 = told.iter().find(|line| line["id"] == "s-1").unwrap();
        assert_eq!(s1["type"], "session");
        assert_eq!(s1["event"], "started");
        assert_eq!(s1["project"], here);
        assert_eq!(s1["cwd"], worktree);
        assert!(s1.get("startedBy").is_none());
        // Made for s-1: a worktree on the branch it was made on. s-2 runs in
        // a folder the app did not make for it, and no branch is said.
        assert_eq!(s1["worktree"], true);
        assert_eq!(s1["branch"], "fix");
        let s2 = told.iter().find(|line| line["id"] == "s-2").unwrap();
        assert_eq!(s2["startedBy"], "s-1");
        assert_eq!(s2["cwd"], here);
        assert_eq!(s2["worktree"], false);
        assert!(s2.get("branch").is_none());

        // The session's rows reach the window under its token, facts and
        // all.
        assert_eq!(section["project"], here);
        assert_eq!(section["rows"][0]["id"], "ci");
        assert_eq!(section["rows"][0]["facts"][0]["label"], "lint");
        assert_eq!(section["rows"][0]["facts"][0]["text"], "2 errors");
        assert_eq!(section["rows"][0]["facts"][0]["state"], "failed");
        assert!(section["rows"][0]["facts"][1]["text"].is_null());

        // So does its mark, on one line; an icon the app has not got is a
        // dot, and a count of none or a state it does not know says nothing.
        assert_eq!(mark["source"], added.id);
        assert_eq!(mark["plugin"], "board");
        assert_eq!(mark["project"], here);
        assert_eq!(mark["icon"], "pull-request");
        assert_eq!(mark["count"], 2);
        assert_eq!(mark["state"], "failed");
        assert_eq!(mark["label"], "2 failing");
        assert!(mark.get("extra").is_none());
        // Marked under another project, it lands on the session's own.
        assert_eq!(dot["project"], here);
        assert_eq!(dot["icon"], "dot");
        assert!(dot["count"].is_null());
        assert!(dot["state"].is_null());

        // Rows and a mark for a session not running here are for nothing,
        // and a web address with no action waiting opens nothing.
        assert!(events(PLUGIN_SECTION)
            .iter()
            .all(|payload| payload["rows"][0]["id"] != "stray"));
        assert!(events(PLUGIN_MARK)
            .iter()
            .all(|payload| payload["icon"] != "branch"));
        assert!(events(PLUGIN_OPEN_URL).is_empty());

        // While an action waits, one web address that names it opens. One
        // that names no action, or one not sent, or that is not for a
        // browser, or a second for the same action, does not.
        plugins
            .action(
                &added.id,
                "board",
                "checks",
                "open",
                Some("ci"),
                &serde_json::json!({}),
                &here,
                Some("t-1"),
            )
            .unwrap();
        let opened = wait(PLUGIN_OPEN_URL, &|_| true);
        assert_eq!(opened["url"], "https://example.com/pull/1");
        assert_eq!(opened["project"], here);
        assert_eq!(opened["plugin"], "board");
        assert_eq!(events(PLUGIN_OPEN_URL).len(), 1);
        // The action on a session's row names that session by the agent's
        // id, as the session lines do.
        let action = std::fs::read_to_string(&received)
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find(|line| line["type"] == "action")
            .unwrap();
        assert_eq!(action["session"], "s-1");
        assert_eq!(action["row"], "ci");

        // The session ends, and its rows and mark go with it; the other
        // session's mark stays.
        plugins.session_ended("pty-1");
        let gone = wait(PLUGIN_SECTION, &|payload| {
            payload["session"] == "t-1" && payload["rows"] == serde_json::json!([])
        });
        assert_eq!(gone["section"], "checks");
        let cleared = wait(PLUGIN_MARK, &|payload| {
            payload["session"] == "t-1" && payload["icon"].is_null()
        });
        assert!(cleared["count"].is_null());
        assert!(events(PLUGIN_MARK)
            .iter()
            .all(|payload| payload["session"] != "t-2" || !payload["icon"].is_null()));

        // An action the plugin holds unanswered when it dies opens nothing
        // for the process that starts in its place.
        let hellos = || {
            std::fs::read_to_string(&received)
                .unwrap()
                .matches(r#""type":"hello""#)
                .count()
        };
        plugins
            .action(
                &added.id,
                "board",
                "checks",
                "hold",
                None,
                &serde_json::json!({}),
                &here,
                None,
            )
            .unwrap();
        for _ in 0..50 {
            if hellos() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(hellos(), 2, "the plugin was not started again");
        plugins
            .action(
                &added.id,
                "board",
                "checks",
                "open",
                Some("ci"),
                &serde_json::json!({}),
                &here,
                None,
            )
            .unwrap();
        wait(PLUGIN_OPEN_URL, &|payload| {
            payload["url"] == "https://example.com/pull/1" && events(PLUGIN_OPEN_URL).len() == 2
        });
        let opened: Vec<serde_json::Value> = events(PLUGIN_OPEN_URL)
            .iter()
            .map(|payload| payload["url"].clone())
            .collect();
        assert_eq!(
            opened,
            ["https://example.com/pull/1", "https://example.com/pull/1"]
        );

        // The plugin stops, and its mark on the other session goes too.
        let cleared = || {
            events(PLUGIN_MARK)
                .iter()
                .filter(|payload| payload["session"] == "t-2" && payload["icon"].is_null())
                .count()
        };
        let before = cleared();
        plugins.enable(&added.id, "board", false).unwrap();
        for _ in 0..50 {
            if cleared() > before {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(cleared() > before, "the mark stayed");
    }

    #[cfg(unix)]
    #[test]
    fn a_plugin_turned_off_before_its_output_ends_leaves_nothing_to_answer() {
        let home = Scratch::absent("plugins-held-output-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "board"
path = "github"
description = "Answers nothing."
version = "1.0.0"
run = ["sh", "main.sh"]
"#,
            "held-output",
        );
        // What it leaves running holds its output open, so its reader does
        // not see it go and stop is the first to.
        std::fs::write(
            dir.join("github/main.sh"),
            r#"sleep 10 &
echo '{"type":"hello","protocol":1,"tools":[]}'
while read -r line; do
  case "$line" in
    *'"type":"stop"'*) exit 0 ;;
  esac
done
"#,
        )
        .unwrap();
        let here = dir.to_string_lossy().to_string();
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let added = plugins.add(&here, None).unwrap();
        plugins.enable(&added.id, "board", true).unwrap();
        plugins
            .action(
                &added.id,
                "board",
                "checks",
                "open",
                None,
                &serde_json::json!({}),
                &here,
                None,
            )
            .unwrap();
        assert_eq!(plugins.inner.acts.lock().unwrap().len(), 1);
        assert_eq!(plugins.inner.pending.lock().unwrap().len(), 1);
        plugins.enable(&added.id, "board", false).unwrap();
        assert!(plugins.inner.acts.lock().unwrap().is_empty());
        assert!(plugins.inner.pending.lock().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_plugin_starts_and_sends_only_in_answer_to_the_user_and_only_to_its_own() {
        let home = Scratch::absent("plugins-starts-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "board"
path = "github"
description = "Starts sessions."
version = "1.0.0"
run = ["sh", "main.sh"]
view = "wide"

[[plugin]]
name = "ears"
path = "ears"
description = "Listens."
version = "1.0.0"
run = ["sh", "main.sh"]
"#,
            "starts",
        );
        let here = dunce::canonicalize(&dir)
            .unwrap()
            .to_string_lossy()
            .to_string();
        std::fs::write(dir.join("github/main.sh"), STARTS.replace("PROJECT", &here)).unwrap();
        std::fs::create_dir_all(dir.join("ears")).unwrap();
        std::fs::write(dir.join("ears/main.sh"), RECORDS).unwrap();
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        plugins.set_projects(vec![here.clone()]);
        plugins.session_started("pty-1", started(Some("s-1"), Some("t-1"), &here));
        let added = plugins.add(&here, None).unwrap();
        plugins.enable(&added.id, "board", true).unwrap();
        plugins.enable(&added.id, "ears", true).unwrap();

        let events = |event: &str| -> Vec<serde_json::Value> {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, _)| name == event)
                .map(|(_, payload)| payload.clone())
                .collect()
        };
        let lines = |plugin: &str| -> Vec<serde_json::Value> {
            std::fs::read_to_string(dir.join(plugin).join("received.txt"))
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        };
        let heard = |plugin: &str, ok: &dyn Fn(&serde_json::Value) -> bool| {
            let until = Instant::now() + Duration::from_secs(30);
            while Instant::now() < until {
                if let Some(line) = lines(plugin).into_iter().find(|line| ok(line)) {
                    return line;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("{plugin} heard nothing of the kind");
        };
        // The plugin says when it has said all it says to one thing, so
        // what it was refused is known to have been refused.
        let done = |what: &str| {
            let until = Instant::now() + Duration::from_secs(30);
            while Instant::now() < until {
                if events(PLUGIN_VIEW_DATA)
                    .iter()
                    .any(|payload| payload["data"]["done"] == what)
                {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("the plugin did not finish with the {what}");
        };
        heard("github", &|line| {
            line["type"] == "session" && line["id"] == "s-1"
        });
        heard("ears", &|line| {
            line["type"] == "session" && line["id"] == "s-1"
        });

        // An action is something the user did: of all the starts that
        // answer it, the one in an open project with a prompt, a ref and a
        // worktree that are what they should be asks the window, once. The
        // start the plugin sent of its own asks nothing, and the session
        // the user started is sent nothing.
        plugins
            .action(
                &added.id,
                "board",
                "checks",
                "review",
                None,
                &serde_json::json!({}),
                &here,
                None,
            )
            .unwrap();
        done("action");
        let asked = events(PLUGIN_START);
        assert_eq!(asked.len(), 1, "{asked:?}");
        let ask = &asked[0];
        assert_eq!(ask["source"], added.id);
        assert_eq!(ask["plugin"], "board");
        assert_eq!(ask["project"], here);
        assert_eq!(ask["prompt"], "Review pull request 7");
        assert_eq!(ask["worktree"], true);
        let name = ask["name"].as_str().unwrap();
        assert_eq!(name.chars().count(), NAME_MOST);
        assert!(name.starts_with("Review pull request 7, a title"), "{name}");
        assert!(ask.get("ref").is_none(), "the window is not shown the ref");
        let request = ask["request"].as_str().unwrap().to_string();
        assert!(events(PLUGIN_SEND).is_empty());
        // The line to the user's session spent the act's send, and the
        // plugin hears it as gone, as it would of one of its own that ended.
        let refused = heard("github", &|line| {
            line["type"] == "sent" && line["session"] == "s-1"
        });
        assert_eq!(refused["outcome"], "gone");
        let action = lines("github")
            .into_iter()
            .find(|line| line["type"] == "action")
            .unwrap();
        assert_eq!(refused["answers"], action["id"]);

        // A session started under a request the plugin was never given, or
        // under its request in another project, is not its own.
        plugins.session_started(
            "pty-forged",
            Started {
                by: Some("forged"),
                ..started(Some("s-forged"), Some("t-forged"), &here)
            },
        );
        plugins.session_started(
            "pty-elsewhere",
            Started {
                by: Some(&request),
                ..started(Some("s-elsewhere"), Some("t-elsewhere"), "/elsewhere")
            },
        );
        // The user's yes starts it under the request, with its id said
        // later, and it goes on under a new id: both are the plugin's, and
        // the plugin alone hears them with its ref.
        plugins.session_started(
            "pty-own",
            Started {
                by: Some(&request),
                ..started(None, Some("t-own"), &here)
            },
        );
        plugins.session_identified("pty-own", "s-own");
        plugins.session_started(
            "pty-again",
            Started {
                by: Some(&request),
                ..started(Some("s-own-2"), Some("t-own"), &here)
            },
        );
        for id in ["s-own", "s-own-2"] {
            let theirs = heard("github", &|line| {
                line["type"] == "session" && line["id"] == id
            });
            assert_eq!(theirs["ref"], "pr-7", "{id}");
            let others = heard("ears", &|line| {
                line["type"] == "session" && line["id"] == id
            });
            assert!(others.get("ref").is_none(), "{id}: {others}");
        }
        for id in ["s-forged", "s-elsewhere"] {
            let line = heard("github", &|line| {
                line["type"] == "session" && line["id"] == id
            });
            assert!(line.get("ref").is_none(), "{id}: {line}");
        }
        assert_eq!(
            plugins.inner.owned.lock().unwrap()[&request].ids,
            ["s-own", "s-own-2"]
        );

        // A message from the page that came of no click carries no id, and
        // so nothing can answer it.
        plugins
            .view_message(
                &added.id,
                "board",
                &here,
                &serde_json::json!({"want": "rows"}),
                false,
            )
            .unwrap();
        let unasked = heard("github", &|line| line["type"] == "view_message");
        assert!(unasked.get("id").is_none(), "{unasked}");

        // One that did carries one: the line to the plugin's own session
        // goes to the window once, and so does one web address. The line
        // over its size goes nowhere.
        plugins
            .view_message(
                &added.id,
                "board",
                &here,
                &serde_json::json!({"want": "send"}),
                true,
            )
            .unwrap();
        let clicked = heard("github", &|line| {
            line["type"] == "view_message" && line["payload"]["want"] == "send"
        });
        let act = clicked["id"].as_str().unwrap().to_string();
        done("click");
        let sends = events(PLUGIN_SEND);
        assert_eq!(sends.len(), 1, "{sends:?}");
        let send = &sends[0];
        assert_eq!(send["session"], "s-own");
        assert_eq!(send["started"], request.as_str());
        assert_eq!(send["text"], "Address the review");
        assert_eq!(send["project"], here);
        assert_eq!(send["plugin"], "board");
        let opened = events(PLUGIN_OPEN_URL);
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0]["url"], "https://example.com/pull/7");

        // What came of the line reaches the plugin once, with the act it
        // answered; an outcome the window has no word for says nothing.
        let sending = send["request"].as_str().unwrap();
        plugins.sent(sending, "lost");
        plugins.sent(sending, "gone");
        plugins.sent(sending, "delivered");
        let told = heard("github", &|line| {
            line["type"] == "sent" && line["session"] == "s-own"
        });
        assert_eq!(told["answers"], act);
        assert_eq!(told["session"], "s-own");
        assert_eq!(told["outcome"], "gone");
        plugins
            .view_message(
                &added.id,
                "board",
                &here,
                &serde_json::json!({"want": "last"}),
                false,
            )
            .unwrap();
        heard("github", &|line| line["payload"]["want"] == "last");
        assert_eq!(
            lines("github")
                .iter()
                .filter(|line| line["type"] == "sent" && line["session"] == "s-own")
                .count(),
            1
        );

        // Turned off, it answers nothing the user did, and still owns what
        // it started.
        plugins.enable(&added.id, "board", false).unwrap();
        plugins.enable(&added.id, "ears", false).unwrap();
        assert!(plugins.inner.acts.lock().unwrap().is_empty());
        assert!(plugins.inner.owned.lock().unwrap().contains_key(&request));

        // A new core on the same home, as after a restart, still sends the
        // plugin's line to the session it started.
        drop(plugins);
        recorder.events.lock().unwrap().clear();
        let again = plugins_at(&home, recorder.clone());
        again.set_projects(vec![here.clone()]);
        again.enable(&added.id, "board", true).unwrap();
        heard_again(&again, &added.id, &here, &events, &done);
        let sends = events(PLUGIN_SEND);
        assert_eq!(sends.len(), 1, "{sends:?}");
        assert_eq!(sends[0]["session"], "s-own");
        assert_eq!(sends[0]["started"], request.as_str());

        // A start the user said no to, or that started nothing, is not
        // kept; one that started is.
        again
            .action(
                &added.id,
                "board",
                "checks",
                "review",
                None,
                &serde_json::json!({}),
                &here,
                None,
            )
            .unwrap();
        done("action");
        let asked = events(PLUGIN_START);
        assert_eq!(asked.len(), 1, "{asked:?}");
        let refused_start = asked[0]["request"].as_str().unwrap().to_string();
        assert!(again
            .inner
            .owned
            .lock()
            .unwrap()
            .contains_key(&refused_start));
        again.start_settled(&refused_start, false);
        again.start_settled(&request, true);
        let kept = again
            .inner
            .owned
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(kept, std::slice::from_ref(&request));

        // A removed source's plugins own nothing, on disk too.
        again.remove(&added.id).unwrap();
        assert!(again.inner.owned.lock().unwrap().is_empty());
        drop(again);
        let fresh = plugins_at(&home, recorder.clone());
        assert!(fresh.inner.owned.lock().unwrap().is_empty());
    }

    /// Clicks in the plugin's page on a core made afresh, once the plugin
    /// is up again, and waits for it to answer.
    #[cfg(unix)]
    fn heard_again(
        plugins: &Plugins,
        source: &str,
        here: &str,
        events: &dyn Fn(&str) -> Vec<serde_json::Value>,
        done: &dyn Fn(&str),
    ) {
        for _ in 0..50 {
            if events(PLUGIN_STATE)
                .iter()
                .any(|payload| payload["state"] == "running")
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        plugins
            .view_message(
                source,
                "board",
                here,
                &serde_json::json!({"want": "again"}),
                true,
            )
            .unwrap();
        done("click");
    }

    #[test]
    fn a_plugin_owns_its_newest_starts_and_no_more() {
        let board: Key = ("source".into(), "board".into());
        let other: Key = ("source".into(), "other".into());
        let entry = |plugin: &Key, at: u64| Owned {
            plugin: plugin.clone(),
            project: "/p".into(),
            reference: None,
            ids: vec![format!("s-{at}")],
            at,
        };
        let mut owned: HashMap<String, Owned> = (0..OWNED_MOST as u64)
            .map(|at| (format!("r-{at}"), entry(&board, at + 10)))
            .collect();
        owned.insert("theirs".into(), entry(&other, 0));
        // The start that began a session stays, however long ago it was
        // asked.
        owned.insert("new".into(), entry(&board, 0));
        assert!(make_room(&mut owned, &board, "new"));
        assert_eq!(owned.len(), OWNED_MOST + 1);
        assert!(owned.contains_key("new"));
        assert!(!owned.contains_key("r-0"), "the oldest went");
        assert!(owned.contains_key("r-1"));
        assert!(owned.contains_key("theirs"), "another plugin's stayed");
        assert!(!make_room(&mut owned, &board, "new"));
        assert!(!make_room(&mut owned, &other, "theirs"));

        let mut ids: Vec<String> = (0..IDS_MOST + 3).map(|n| format!("s-{n}")).collect();
        keep_last(&mut ids);
        assert_eq!(ids.len(), IDS_MOST);
        assert_eq!(ids[0], "s-3");
    }

    #[test]
    fn a_plugin_s_notification_that_names_no_session_is_its_own_bounded() {
        let home = Scratch::absent("plugins-notify-home");
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        plugins.set_projects(vec!["/p".to_string()]);
        let say = |plugin: &str, line: serde_json::Value| {
            plugins.inner.said("source", plugin, "notify", &line);
        };
        let told = || -> Vec<serde_json::Value> {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(event, _)| event == PLUGIN_NOTIFY)
                .map(|(_, payload)| payload.clone())
                .collect()
        };

        say(
            "github",
            serde_json::json!({
                "type": "notify",
                "project": "/p",
                "text": "  review\nasked\u{7} of you ",
                "target": "pr/7",
            }),
        );
        assert_eq!(
            told(),
            vec![serde_json::json!({
                "source": "source",
                "plugin": "github",
                "project": "/p",
                "text": "review asked of you",
                "target": "pr/7",
            })]
        );

        // A project not open here, no text, or a session named asks for
        // none of the plugin's own.
        say(
            "github",
            serde_json::json!({"project": "/elsewhere", "text": "x"}),
        );
        say("github", serde_json::json!({"project": "/p", "text": "  "}));
        say(
            "github",
            serde_json::json!({"project": "/p", "text": "x", "session": "s-1"}),
        );
        assert_eq!(told().len(), 1);

        // The text is cut, and a target over its size is none.
        say(
            "github",
            serde_json::json!({
                "project": "/p",
                "text": "a".repeat(500),
                "target": "t".repeat(TARGET_MOST + 1),
            }),
        );
        let long = told().pop().unwrap();
        assert_eq!(long["text"].as_str().unwrap().chars().count(), 120);
        assert_eq!(long["target"], serde_json::Value::Null);

        // A character that shows nothing or reorders others is dropped, and
        // a text of only such characters asks for none.
        say(
            "bidi",
            serde_json::json!({"project": "/p", "text": "a\u{202E}b\u{200B}c\u{2028}d"}),
        );
        assert_eq!(told().pop().unwrap()["text"], "abc d");
        say(
            "bidi",
            serde_json::json!({"project": "/p", "text": "\u{202E}\u{200B}\u{FEFF}"}),
        );
        assert_eq!(told().len(), 3);

        // Past its count in the span a plugin's line is dropped; another
        // plugin's still goes.
        say(
            "github",
            serde_json::json!({"project": "/p", "text": "third"}),
        );
        say(
            "github",
            serde_json::json!({"project": "/p", "text": "fourth"}),
        );
        say(
            "other",
            serde_json::json!({"project": "/p", "text": "its own"}),
        );
        let texts: Vec<_> = told().iter().map(|told| told["text"].clone()).collect();
        assert!(texts.contains(&serde_json::json!("third")));
        assert!(!texts.contains(&serde_json::json!("fourth")));
        assert!(texts.contains(&serde_json::json!("its own")));
        assert_eq!(told().len(), NOTIFY_MOST + 2);
    }

    #[test]
    fn a_start_says_a_known_purpose_and_suggests_an_agent_by_a_title_of_its_size() {
        let home = Scratch::absent("plugins-purpose-home");
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        let project = "/projects/board".to_string();
        plugins.set_projects(vec![project.clone()]);
        let board: Key = ("source".into(), "board".into());
        let ask = |act: &str, extra: serde_json::Value| -> serde_json::Value {
            plugins
                .inner
                .acts
                .lock()
                .unwrap()
                .insert(act.to_string(), Act::new(board.clone()));
            let mut line =
                serde_json::json!({"answers": act, "project": project, "prompt": "Review it."});
            line.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            plugins.inner.start_asked("source", "board", &line);
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(name, _)| name == PLUGIN_START)
                .map(|(_, payload)| payload.clone())
                .expect("a start was asked")
        };

        let none = ask("a-1", serde_json::json!({}));
        assert!(none["purpose"].is_null());
        assert!(none["agent"].is_null());

        let review = ask(
            "a-2",
            serde_json::json!({"purpose": "review", "agent": " Code\n  reviewer "}),
        );
        assert_eq!(review["purpose"], "review");
        assert_eq!(review["agent"], "Code reviewer");

        // A purpose not known, an agent's title over its size or not a
        // string, still ask: as for no purpose and no agent.
        let unknown = ask(
            "a-3",
            serde_json::json!({"purpose": "deploy", "agent": "x".repeat(REF_MOST + 1)}),
        );
        assert!(unknown["purpose"].is_null());
        assert!(unknown["agent"].is_null());
        let odd = ask(
            "a-4",
            serde_json::json!({"purpose": 1, "agent": {"title": "Reviewer"}}),
        );
        assert!(odd["purpose"].is_null());
        assert!(odd["agent"].is_null());
    }

    #[test]
    fn a_plugin_makes_room_only_for_a_start_that_began_a_session() {
        let home = Scratch::absent("plugins-room-home");
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        let project = "/projects/board".to_string();
        plugins.set_projects(vec![project.clone()]);
        let board: Key = ("source".into(), "board".into());
        plugins
            .inner
            .owned
            .lock()
            .unwrap()
            .extend((0..OWNED_MOST as u64).map(|at| {
                let entry = Owned {
                    plugin: board.clone(),
                    project: project.clone(),
                    reference: None,
                    ids: vec![format!("s-{at}")],
                    at: at + 1,
                };
                (format!("r-{at}"), entry)
            }));
        let ask = |act: &str| -> String {
            plugins
                .inner
                .acts
                .lock()
                .unwrap()
                .insert(act.to_string(), Act::new(board.clone()));
            plugins.inner.start_asked(
                "source",
                "board",
                &serde_json::json!({"answers": act, "project": project, "prompt": "Review it."}),
            );
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(name, _)| name == PLUGIN_START)
                .and_then(|(_, payload)| payload["request"].as_str().map(str::to_string))
                .expect("a start was asked")
        };
        let owned = || plugins.inner.owned.lock().unwrap().clone();

        let refused = ask("a-1");
        assert_eq!(owned().len(), OWNED_MOST + 1);
        assert!(owned().contains_key("r-0"), "a start asked makes no room");
        plugins.start_settled(&refused, false);
        assert!(!owned().contains_key(&refused));
        assert_eq!(owned().len(), OWNED_MOST);
        assert!(owned().contains_key("r-0"), "a start refused makes none");

        let started = ask("a-2");
        plugins.start_settled(&started, true);
        let now = owned();
        assert_eq!(now.len(), OWNED_MOST);
        assert!(now.contains_key(&started));
        assert!(
            !now.contains_key("r-0"),
            "a start begun takes the oldest's place"
        );
        assert!(now.contains_key("r-1"));

        // A start keeps the ids it last ran under and no more.
        for n in 0..IDS_MOST + 2 {
            plugins.inner.own(&started, &format!("t-{n}"));
        }
        plugins.inner.own(&started, "t-2");
        let ids = owned()[&started].ids.clone();
        assert_eq!(ids.len(), IDS_MOST);
        assert_eq!(ids.first().map(String::as_str), Some("t-3"));
        assert_eq!(ids.last().map(String::as_str), Some("t-2"));

        // A start whose row was closed for good is the plugin's no longer,
        // its ids with it.
        plugins.start_settled(&started, false);
        assert!(!owned().contains_key(&started));
    }

    #[test]
    #[cfg(unix)]
    fn a_source_added_again_owns_nothing_started_under_its_id_before() {
        let home = Scratch::absent("plugins-again-home");
        let dir = source_with(GOOD, "again");
        let here = dunce::canonicalize(&dir)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let key: Key = (source_id(&here), "github".into());

        // What a source under the same id started, gone without this core
        // seeing it go, is not the new source's.
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        plugins.inner.owned.lock().unwrap().insert(
            "before".into(),
            Owned {
                plugin: key.clone(),
                project: here.clone(),
                reference: None,
                ids: vec!["s-1".into()],
                at: 1,
            },
        );
        let added = plugins.add(&here, None).unwrap();
        assert_eq!(added.id, key.0);
        assert!(plugins.inner.owned.lock().unwrap().is_empty());
    }

    #[test]
    fn a_plugin_owns_after_a_restart_only_what_its_record_may_hold() {
        let home = Scratch::absent("plugins-record-home");
        let dir = source_with(GOOD, "record");
        let here = dunce::canonicalize(&dir)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let key: Key = (source_id(&here), "github".into());
        let entry = |at: u64| Owned {
            plugin: key.clone(),
            project: here.clone(),
            reference: None,
            ids: vec![format!("s-{at}")],
            at,
        };

        let root = crate::home::dir(&home).join("plugins");
        let installed = Stored {
            sources: vec![StoredSource {
                id: key.0.clone(),
                kind: "dir".into(),
                location: here.clone(),
                reference: None,
                enabled: Vec::new(),
                built: HashMap::new(),
                tells: Vec::new(),
            }],
        };
        write_state(&root, &installed).unwrap();
        let keep = |owned: &HashMap<String, Owned>, padding: usize| {
            let text = serde_json::to_string(owned).unwrap();
            std::fs::write(
                root.join(OWNED_FILE),
                format!("{}{text}", " ".repeat(padding)),
            )
            .unwrap();
        };
        let read = || {
            let plugins = plugins_at(&home, Arc::new(Recorder::default()));
            let owned = plugins.inner.owned.lock().unwrap().clone();
            owned
        };

        let many: HashMap<String, Owned> = (0..=OWNED_MOST as u64)
            .map(|at| (format!("r-{at}"), entry(at)))
            .collect();
        keep(&many, 0);
        let owned = read();
        assert_eq!(owned.len(), OWNED_MOST, "a plugin reads as its newest");
        assert!(!owned.contains_key("r-0"));

        keep(&many, OWNED_BYTES as usize);
        assert!(read().is_empty(), "a record over its size reads as none");

        let odd: HashMap<String, Owned> = HashMap::from([
            ("fine".to_string(), entry(1)),
            (
                "long ref".to_string(),
                Owned {
                    reference: Some("r".repeat(REF_MOST + 1)),
                    ..entry(2)
                },
            ),
            (
                "relative".to_string(),
                Owned {
                    project: "work/board".into(),
                    ..entry(3)
                },
            ),
            (
                "not installed".to_string(),
                Owned {
                    plugin: ("gone".into(), "github".into()),
                    ..entry(4)
                },
            ),
            (
                "many ids".to_string(),
                Owned {
                    ids: (0..IDS_MOST + 5).map(|n| format!("s-{n}")).collect(),
                    ..entry(5)
                },
            ),
        ]);
        keep(&odd, 0);
        let owned = read();
        let mut kept: Vec<&str> = owned.keys().map(String::as_str).collect();
        kept.sort_unstable();
        assert_eq!(kept, ["fine", "many ids"]);
        assert_eq!(owned["many ids"].ids.len(), IDS_MOST);
        assert_eq!(owned["many ids"].ids[0], "s-5");
    }

    #[test]
    fn a_line_on_its_way_is_forgotten_after_60_seconds() {
        let home = Scratch::absent("plugins-sending-home");
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let board: Key = ("source".into(), "board".into());
        plugins.inner.owned.lock().unwrap().insert(
            "start".into(),
            Owned {
                plugin: board.clone(),
                project: "/projects/board".into(),
                reference: None,
                ids: vec!["s-1".into()],
                at: 1,
            },
        );
        let now = Instant::now();
        let waiting = |sent: Instant| Sending {
            plugin: board.clone(),
            answers: "a-0".into(),
            session: "s-1".into(),
            sent,
        };
        {
            let mut sending = plugins.inner.sending.lock().unwrap();
            let then = now
                .checked_sub(SENDING_MOST)
                .expect("the clock has run a minute");
            sending.insert("stale".into(), waiting(then));
            sending.insert("fresh".into(), waiting(now));
        }
        plugins
            .inner
            .acts
            .lock()
            .unwrap()
            .insert("a-1".into(), Act::new(board.clone()));
        plugins.inner.send_asked(
            "source",
            "board",
            &serde_json::json!({"answers": "a-1", "session": "s-1", "text": "Go on."}),
        );
        let sending = plugins.inner.sending.lock().unwrap();
        assert!(
            !sending.contains_key("stale"),
            "a minute on, a line waits no more"
        );
        assert!(sending.contains_key("fresh"));
        assert_eq!(sending.len(), 2, "the line just sent waits");
    }

    #[test]
    fn only_the_requested_line_to_its_session_gets_the_plugin_name_once() {
        let home = Scratch::absent("plugin-delivery");
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        let inner = &plugins.inner;
        plugins.set_projects(vec!["/p".into()]);
        inner.acted("click", ("source".into(), "board".into()));
        inner.start_asked(
            "source",
            "board",
            &serde_json::json!({"project":"/p","answers":"click","prompt":"Review"}),
        );
        let field = |event: &str, key: &str| {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .find(|(name, _)| name == event)
                .unwrap()
                .1[key]
                .as_str()
                .unwrap()
                .to_string()
        };
        let start = field(PLUGIN_START, "request");
        plugins.session_started(
            "run",
            Started {
                by: Some(&start),
                ..started(Some("s"), None, "/p")
            },
        );
        plugins.session_started("other", started(Some("other"), None, "/p"));
        let board = crate::integrated::MessageSender::Plugin {
            name: "board".into(),
        };
        assert_eq!(
            plugins.delivery_author("run", &field(PLUGIN_START, "message"), "Review"),
            Some(board.clone())
        );
        inner.send_asked(
            "source",
            "board",
            &serde_json::json!({"session":"s","answers":"click","text":"Continue"}),
        );
        let send = field(PLUGIN_SEND, "message");
        plugins.sent(&field(PLUGIN_SEND, "request"), "delivered");
        assert_eq!(
            plugins.delivery_author("run", "old-client-id", "Continue"),
            None
        );
        assert_eq!(plugins.delivery_author("other", &send, "Continue"), None);
        assert_eq!(plugins.delivery_author("run", &send, "Changed"), None);
        assert_eq!(
            plugins.delivery_author("run", &send, "Continue"),
            Some(board)
        );
        assert_eq!(plugins.delivery_author("run", &send, "Continue"), None);
    }

    #[test]
    fn replies_keep_the_connection_of_each_gesture() {
        let home = Scratch::absent("plugin-gestures");
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let key = ("source".into(), "board".into());
        for (id, connection) in [("action", 1), ("pick", 2), ("page", 3)] {
            crate::caller::connected(connection, || plugins.inner.acted(id, key.clone()));
        }
        for reply in [Reply::Start, Reply::Send, Reply::Open] {
            for (id, connection) in [("page", 3), ("action", 1), ("pick", 2)] {
                assert_eq!(
                    plugins
                        .inner
                        .spend(id, &key, reply)
                        .unwrap()
                        .0
                        .map(|origin| origin.connection),
                    Some(connection)
                );
                assert!(plugins.inner.spend(id, &key, reply).is_none());
            }
        }
        assert!(plugins.inner.spend("tool", &key, Reply::Start).is_none());
    }

    #[test]
    fn what_the_user_did_lets_its_own_plugin_answer_once_each_way_for_30_seconds() {
        let board: Key = ("source".into(), "board".into());
        let other: Key = ("source".into(), "other".into());
        let mut act = Act::new(board.clone());
        let sent = act.sent;
        for reply in [Reply::Open, Reply::Start, Reply::Send] {
            assert!(act.may(&board, reply, sent + Duration::from_secs(29)));
            assert!(!act.may(&other, reply, sent));
            assert!(!act.may(&board, reply, sent + OPEN_WINDOW));
        }
        act.spent.push(Reply::Start);
        assert!(!act.may(&board, Reply::Start, sent));
        assert!(act.may(&board, Reply::Send, sent));
        assert!(act.may(&board, Reply::Open, sent));
    }

    #[test]
    fn a_web_address_is_http_or_https_with_a_host_and_nothing_else() {
        assert!(web_address("https://github.com/elva-labs/chord/pull/1"));
        assert!(web_address("http://localhost:3000/x?y=1#z"));
        assert!(web_address("HTTPS://example.com"));
        assert!(!web_address("https://"));
        assert!(!web_address("https:///etc/passwd"));
        assert!(!web_address("file:///etc/passwd"));
        assert!(!web_address("javascript:alert(1)"));
        assert!(!web_address("ftp://example.com"));
        assert!(!web_address("https://example.com/a b"));
        assert!(!web_address("https://example.com/\n"));
        assert!(!web_address(&format!(
            "https://example.com/{}",
            "a".repeat(2048)
        )));
    }

    #[test]
    fn names_a_session_to_the_window_by_its_token_never_its_id() {
        let home = Scratch::absent("plugins-token-of-home");
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        plugins.session_started("pty-1", started(Some("s-1"), Some("t-1"), "/p"));
        plugins.session_started("pty-2", started(None, Some("t-2"), "/p"));
        assert_eq!(plugins.inner.token_of("s-1").as_deref(), Some("t-1"));
        // An id the core has not learned yet, or never ran, names none,
        // and neither does a token passed off as an id.
        assert_eq!(plugins.inner.token_of("s-2"), None);
        assert_eq!(plugins.inner.token_of("t-1"), None);
        plugins.session_identified("pty-2", "s-2");
        assert_eq!(plugins.inner.token_of("s-2").as_deref(), Some("t-2"));
        // Two running sessions found to have one id name neither.
        plugins.session_started("pty-3", started(Some("s-1"), Some("t-3"), "/p"));
        assert_eq!(plugins.inner.token_of("s-1"), None);
        plugins.session_ended("pty-3");
        assert_eq!(plugins.inner.token_of("s-1").as_deref(), Some("t-1"));
        // A session that has ended names none.
        plugins.session_ended("pty-1");
        assert_eq!(plugins.inner.token_of("s-1"), None);
    }

    /// Whether a command line runs one of the beginnings.
    fn line_runs(line: &str, beginnings: &[&str]) -> bool {
        let beginnings: Vec<String> = beginnings.iter().map(|b| b.to_string()).collect();
        command_parts(line)
            .iter()
            .any(|part| runs(part, &beginnings))
    }

    #[test]
    fn hears_a_command_wherever_it_stands_in_a_line_and_nothing_else() {
        let create = ["gh pr create"];
        for line in [
            "gh pr create",
            "gh pr create --fill --base main",
            "cd ../x && gh pr create --fill",
            "git push -u origin HEAD; gh pr create",
            "gh pr create --fill | tee out.txt",
            "git push || gh pr create",
            "(cd x && gh pr create)",
            "echo $(gh pr create --fill)",
            "echo `gh pr create`",
            "FOO=1 GH_HOST=github.com gh pr create",
            "env GH_TOKEN=x gh pr create",
            "time gh pr create",
            "/usr/local/bin/gh pr create",
            "gh   pr\tcreate",
            "gh 'pr' \"create\" --title 'A title; with | stuff'",
            "gh pr \\\n  create --fill",
            "git add -A\ngh pr create",
            "if true; then gh pr create; fi",
            "/bin/zsh -lc 'gh pr create --fill'",
            "bash -c \"cd x && gh pr create --title \\\"x\\\"\"",
            "sh -c 'sh -c \"gh pr create\"'",
        ] {
            assert!(line_runs(line, &create), "{line:?} was not heard");
        }
        for line in [
            "",
            "gh pr createx",
            "gh pr list",
            "gh pr",
            "gh issue create",
            "echo gh pr create",
            "echo \"gh pr create\"",
            "echo 'cd x && gh pr create'",
            "git commit -m 'then gh pr create'",
            "# gh pr create",
            "ls # ; gh pr create",
            "ghx pr create",
            "/usr/local/bin/ghx pr create",
            "zsh -lc",
            "grep 'gh pr create' notes.txt",
            "cat > notes.md <<EOF\ngh pr create --fill\nEOF",
            "cat > notes.md <<-'EOF'\n\tgh pr create\n\tEOF",
            "cat <<A <<\"B\"\ngh pr create\nA\ngh pr create\nB",
            "git commit -m \"$(cat <<'EOF'\nSay \"hi\"\ngh pr create\nEOF\n)\"",
            "cat <<EOF\ngh pr create, never ended",
        ] {
            assert!(!line_runs(line, &create), "{line:?} was heard");
        }
        // After a heredoc's body, the line goes on as commands.
        assert!(line_runs(
            "cat > notes.md <<EOF\nx\nEOF\ngh pr create",
            &create
        ));
        assert!(line_runs("cat <<< 'x'; gh pr create", &create));
        assert!(line_runs(
            "gh pr create --title \"x\" --body \"$(cat <<'EOF'\nSays \"hi\" twice \"\nEOF\n)\" && gh pr view",
            &create
        ));
        // A beginning that names a path matches that path only.
        assert!(line_runs("/opt/gh pr create", &["/opt/gh pr create"]));
        assert!(!line_runs("gh pr create", &["/opt/gh pr create"]));
        // Any of several beginnings will do, and none is none.
        assert!(line_runs(
            "gh pr merge 7 --squash",
            &["gh pr create", "gh pr merge"]
        ));
        assert!(!line_runs("gh pr create", &[]));
    }

    #[test]
    fn tells_a_command_s_own_words_and_its_output_only_when_no_other_command_prints() {
        let heard = |line: &str| -> Vec<(String, bool)> {
            let parts = command_parts(line);
            let create = ["gh pr create".to_string()];
            (0..parts.len())
                .filter(|at| runs(&parts[*at], &create))
                .map(|at| {
                    (
                        parts[at].text.clone(),
                        output_of(&parts, at, "out").is_some(),
                    )
                })
                .collect()
        };
        let own = |text: &str| vec![(text.to_string(), true)];
        let withheld = |text: &str| vec![(text.to_string(), false)];
        assert_eq!(heard("gh pr create --fill"), own("gh pr create --fill"));
        assert_eq!(
            heard("GH_TOKEN=x FOO=\"a b\" gh pr create --title 'A; b'"),
            own("gh pr create --title 'A; b'")
        );
        assert_eq!(heard("env GH_TOKEN=x gh pr create"), own("gh pr create"));
        assert_eq!(
            heard("bash -lc 'cd api && gh pr create --fill'"),
            own("gh pr create --fill")
        );
        assert_eq!(
            heard("cd x; export A=1 B='b c'; X=2; set -e; set -euo pipefail; set +e; gh pr create"),
            own("gh pr create")
        );
        assert_eq!(heard("gh pr create 2>&1"), own("gh pr create 2>&1"));
        assert_eq!(
            heard("gh pr create --body-file - <<'EOF'\nbody; rm -rf x\nEOF"),
            own("gh pr create --body-file -")
        );
        assert_eq!(heard("if gh pr create; then cd x; fi"), own("gh pr create"));
        for (line, text) in [
            ("git push && gh pr create", "gh pr create"),
            ("gh pr create | tail -1", "gh pr create"),
            ("export; gh pr create", "gh pr create"),
            ("set; gh pr create", "gh pr create"),
            ("export -p; gh pr create", "gh pr create"),
            ("export A=1 -p; gh pr create", "gh pr create"),
            ("export A=\"$(cat .env)\"; gh pr create", "gh pr create"),
            ("export A=$'x'; gh pr create", "gh pr create"),
            ("set -x; T=secret gh pr create", "gh pr create"),
            ("set -v; gh pr create", "gh pr create"),
            ("set -o; gh pr create", "gh pr create"),
            ("set +o; gh pr create", "gh pr create"),
            ("set -o xtrace; gh pr create", "gh pr create"),
            ("set -ex; gh pr create", "gh pr create"),
            ("pushd y; gh pr create", "gh pr create"),
            ("popd; gh pr create", "gh pr create"),
            ("cd -; gh pr create", "gh pr create"),
            ("cd \"`cat .env`\"; gh pr create", "gh pr create"),
            ("X=${B:?$TOKEN}; gh pr create", "gh pr create"),
            ("A=${B:?$TOKEN} cd x; gh pr create", "gh pr create"),
            ("export A=${B:?$TOKEN}; gh pr create", "gh pr create"),
            ("cd \"$DIR\"; gh pr create", "gh pr create"),
            ("cd <(cat .env); gh pr create", "gh pr create"),
            ("env; gh pr create", "gh pr create"),
            ("env A=1; gh pr create", "gh pr create"),
            ("time cd x; gh pr create", "gh pr create"),
            ("echo $(gh pr create)", "gh pr create"),
            ("zsh -lc 'cat .env; gh pr create'", "gh pr create"),
        ] {
            assert_eq!(heard(line), withheld(text), "{line:?}");
        }
        // Two heard in one line print beside each other.
        assert_eq!(
            heard("gh pr create -t a; gh pr create -t b"),
            vec![
                ("gh pr create -t a".to_string(), false),
                ("gh pr create -t b".to_string(), false)
            ]
        );
    }

    #[test]
    fn tells_the_end_of_a_long_output_and_never_splits_a_character() {
        let short = "https://github.com/o/r/pull/7\n";
        assert_eq!(output_end(short), (short, false));
        let exact = "a".repeat(COMMAND_OUTPUT);
        assert_eq!(output_end(&exact), (exact.as_str(), false));

        let long = format!("{}{short}", "é".repeat(COMMAND_OUTPUT));
        let (end, cut) = output_end(&long);
        assert!(cut);
        assert!(end.len() <= COMMAND_OUTPUT);
        assert!(end.len() >= COMMAND_OUTPUT - 1);
        assert!(end.ends_with(short));
        assert!(end.starts_with('é'));
    }

    #[test]
    fn reads_the_commands_a_manifest_listens_for() {
        let dir = source_with(
            "[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\", \"main.sh\"]\ncommands = [\"gh pr create\", \"  gh   pr\\tmerge \", \"gh pr create\"]\n",
            "listens",
        );
        let declared = read_manifest(&dir, &vars()).unwrap();
        assert_eq!(declared[0].commands, ["gh pr create", "gh pr merge"]);

        let none = source_with(GOOD, "listens-for-nothing");
        assert!(read_manifest(&none, &vars()).unwrap()[0]
            .commands
            .is_empty());

        let many = (0..=COMMAND_BEGINNINGS)
            .map(|at| format!("\"tool {at}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let wrong = [
            ("[\"   \"]".to_string(), "must be words"),
            (
                format!("[\"{}\"]", "a".repeat(COMMAND_BEGINNING + 1)),
                "must be words",
            ),
            ("[\"gh\\u0007 pr\"]".to_string(), "must be words"),
            (format!("[{many}]"), "at most 16 commands"),
            ("\"gh pr create\"".to_string(), "commands"),
        ];
        for (commands, expected) in wrong {
            let manifest = format!(
                "[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\", \"main.sh\"]\ncommands = {commands}\n"
            );
            let dir = source_with(&manifest, "listens-wrong");
            let error = read_manifest(&dir, &vars()).unwrap_err();
            assert!(error.contains(expected), "{commands} gave {error:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn tells_a_plugin_only_the_commands_it_listens_for_once_each() {
        let home = Scratch::absent("plugins-commands-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "ears"
path = "github"
run = ["sh", "main.sh"]
commands = ["gh pr create", "gh pr merge"]

[[plugin]]
name = "old"
path = "old"
run = ["sh", "main.sh"]
"#,
            "commands",
        );
        std::fs::create_dir_all(dir.join("old")).unwrap();
        std::fs::write(dir.join("github/main.sh"), RECORDS).unwrap();
        std::fs::write(dir.join("old/main.sh"), RECORDS).unwrap();
        let heard = |plugin: &str| -> Vec<serde_json::Value> {
            std::fs::read_to_string(dir.join(plugin).join("received.txt"))
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        };
        let wait = |plugin: &str, ok: &dyn Fn(&[serde_json::Value]) -> bool| {
            for _ in 0..50 {
                if ok(&heard(plugin)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("{plugin} heard {:?}", heard(plugin));
        };
        let commands = |plugin: &str| -> Vec<serde_json::Value> {
            heard(plugin)
                .into_iter()
                .filter(|line| line["type"] == "command")
                .collect()
        };

        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        let hears = || -> Vec<serde_json::Value> {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(event, _)| event == PLUGIN_HEARS)
                .map(|(_, payload)| payload["hears"].clone())
                .collect()
        };
        plugins.set_projects(vec!["/p".to_string()]);
        plugins.session_started(
            "pty-1",
            Started {
                session: Some("s-1"),
                token: Some("t-1"),
                project: "/p",
                cwd: "/p/.claude/worktrees/fix",
                name: None,
                starter: None,
                continues: None,
                worktree: true,
                branch: Some("fix"),
                by: None,
            },
        );
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        plugins.enable(&added.id, "ears", true).unwrap();
        plugins.enable(&added.id, "old", true).unwrap();
        for plugin in ["github", "old"] {
            wait(plugin, &|lines| {
                lines.iter().any(|line| line["type"] == "hello")
            });
        }
        assert!(crate::hook::hears_commands(&home));
        // Told once, when the first comes to listen.
        assert_eq!(hears(), vec![serde_json::json!(true)]);
        // Told once however many look at once, as plugins greeting and
        // going on threads of their own do: here with the file behind.
        std::fs::remove_file(crate::hook::hears_commands_path(&home)).unwrap();
        let together = Arc::new(std::sync::Barrier::new(8));
        let looks: Vec<_> = (0..8)
            .map(|_| {
                let inner = Arc::clone(&plugins.inner);
                let together = Arc::clone(&together);
                std::thread::spawn(move || {
                    together.wait();
                    inner.publish();
                })
            })
            .collect();
        for look in looks {
            look.join().unwrap();
        }
        assert!(crate::hook::hears_commands(&home));
        assert_eq!(hears(), vec![serde_json::json!(true); 2]);

        let address = "https://github.com/o/r/pull/7\n";
        let long = format!("{}{address}", "é".repeat(COMMAND_OUTPUT));
        let ran = |pty, session, call, command, cwd, ok, output| Ran {
            pty,
            session,
            call,
            command,
            cwd,
            ok,
            output,
            truncated: false,
        };
        // Heard from a conversation's stream, in a folder of its own, beside
        // a command that prints nothing.
        plugins.command_ran(ran(
            Some("pty-1"),
            None,
            "call-1",
            "cd x && GH_TOKEN=secret gh pr create --fill",
            Some("/p/x"),
            true,
            &long,
        ));
        // The same call heard again from a hook, by the session's id.
        plugins.command_ran(ran(
            None,
            Some("s-1"),
            "call-1",
            "cd x && GH_TOKEN=secret gh pr create --fill",
            Some("/p/x"),
            true,
            address,
        ));
        // Commands no plugin listens for, one of them only the body of a
        // heredoc.
        for (call, command) in [
            ("call-2", "gh pr list"),
            ("call-3", "echo gh pr create"),
            ("call-4", "gh pr createx"),
            (
                "call-8",
                "cat > notes.md <<'EOF'\ngh pr create --fill\nEOF\ngit status",
            ),
        ] {
            plugins.command_ran(ran(Some("pty-1"), None, call, command, None, true, ""));
        }
        // A session, and a pty, the core does not know.
        plugins.command_ran(ran(
            None,
            Some("s-x"),
            "call-5",
            "gh pr create",
            None,
            true,
            "",
        ));
        plugins.command_ran(ran(
            Some("pty-x"),
            None,
            "call-6",
            "gh pr create",
            None,
            true,
            "",
        ));
        // One that failed, wrapped in a shell, with no folder of its own.
        plugins.command_ran(ran(
            None,
            Some("s-1"),
            "call-7",
            "/bin/zsh -lc 'gh pr merge 7 --squash'",
            None,
            false,
            "not mergeable\n",
        ));
        // One beside commands that print, whose output is not its own.
        plugins.command_ran(ran(
            Some("pty-1"),
            None,
            "call-9",
            "export GH_TOKEN=secret; curl -H \"Authorization: secret\" api && gh pr create --fill",
            None,
            true,
            "{\"token\": \"secret\"}\nhttps://github.com/o/r/pull/8\n",
        ));

        wait("github", &|_| commands("github").len() >= 3);
        // Both stop, and what each heard before the stop is all it heard.
        plugins.enable(&added.id, "ears", false).unwrap();
        plugins.enable(&added.id, "old", false).unwrap();
        for plugin in ["github", "old"] {
            wait(plugin, &|lines| {
                lines.iter().any(|line| line["type"] == "stop")
            });
        }
        assert!(commands("old").is_empty(), "{:?}", commands("old"));
        assert!(!crate::hook::hears_commands(&home));
        assert_eq!(
            hears(),
            vec![
                serde_json::json!(true),
                serde_json::json!(true),
                serde_json::json!(false)
            ]
        );
        let told = commands("github");
        assert_eq!(told.len(), 3, "{told:?}");
        assert_eq!(told[0]["project"], "/p");
        assert_eq!(told[0]["session"], "s-1");
        assert_eq!(told[0]["cwd"], "/p/x");
        assert_eq!(told[0]["command"], "gh pr create --fill");
        assert_eq!(told[0]["ok"], true);
        assert_eq!(told[0]["truncated"], true);
        assert_eq!(told[0]["withheld"], false);
        let output = told[0]["output"].as_str().unwrap();
        assert!(output.len() <= COMMAND_OUTPUT);
        assert!(output.ends_with(address));
        assert_eq!(told[1]["session"], "s-1");
        assert_eq!(told[1]["cwd"], "/p/.claude/worktrees/fix");
        assert_eq!(told[1]["command"], "gh pr merge 7 --squash");
        assert_eq!(told[1]["ok"], false);
        assert_eq!(told[1]["output"], "not mergeable\n");
        assert_eq!(told[1]["truncated"], false);
        assert_eq!(told[1]["withheld"], false);
        assert_eq!(told[2]["command"], "gh pr create --fill");
        assert_eq!(told[2]["output"], serde_json::Value::Null);
        assert_eq!(told[2]["truncated"], false);
        assert_eq!(told[2]["withheld"], true);
        // Nothing of the rest of a line reaches the plugin.
        for line in &told {
            assert!(!line.to_string().contains("secret"), "{line}");
        }
    }

    /// A plugin that tells sessions: once it hears a command, it tells a
    /// session it never heard from, lines that are a command or too long,
    /// one as it should and one too soon after; once called or acted on, it
    /// tells the session that did. It writes down every line it hears.
    #[cfg(unix)]
    const TELLS_SCRIPT: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"watch","version":"1.0.0"}'
long=$(printf '%5000s' '' | tr ' ' x)
while IFS= read -r line; do
  printf '%s\n' "$line" >> received.txt
  case "$line" in
    *'"type":"stop"'*) exit 0;;
    *'"type":"command"'*)
      echo '{"type":"tell","id":"t-other","session":"s-9","text":"Not heard from"}'
      echo '{"type":"tell","id":"t-slash","session":"s-1","text":"/compact"}'
      printf '{"type":"tell","id":"t-long","session":"s-1","text":"%s"}\n' "$long"
      echo '{"type":"tell","id":"t-1","session":"s-1","text":"  #42 in o/r: a check failed  "}'
      echo '{"type":"tell","id":"t-2","session":"s-1","text":"Too soon"}'
      ;;
    *'"type":"tool"'*)
      id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
      printf '{"type":"result","id":"%s","content":"watching"}\n' "$id"
      echo '{"type":"tell","id":"t-tool","session":"s-3","text":"Called"}'
      ;;
    *'"type":"action"'*)
      id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
      printf '{"type":"result","id":"%s"}\n' "$id"
      echo '{"type":"tell","id":"t-action","session":"s-2","text":"Acted on"}'
      ;;
  esac
done
"#;

    /// A plugin that hears commands without declaring `tells`, and tells
    /// the session anyway.
    #[cfg(unix)]
    const UNTOLD_SCRIPT: &str = r#"#!/bin/sh
echo '{"type":"hello","name":"plain","version":"1.0.0"}'
while IFS= read -r line; do
  printf '%s\n' "$line" >> received.txt
  case "$line" in
    *'"type":"stop"'*) exit 0;;
    *'"type":"command"'*)
      echo '{"type":"tell","id":"t-plain","session":"s-1","text":"Not allowed"}'
      ;;
  esac
done
"#;

    #[test]
    fn reads_whether_a_plugin_tells_sessions_and_in_what_words() {
        let manifest = |extra: &str| {
            format!(
                "[[plugin]]\nname = \"github\"\npath = \"github\"\nrun = [\"sh\", \"main.sh\"]\n{extra}\n"
            )
        };
        let read = |extra: &str| {
            let dir = source_with(&manifest(extra), "tells-manifest");
            read_manifest(&dir, &vars())
        };
        let plain = read("").unwrap();
        assert_eq!(plain[0].tells, None);
        assert_eq!(plain[0].tells_why, None);
        let told = read(
            "tells = \"heard\"\ntells_why = \"  Writes to those sessions when a pull request they watch changes \"",
        )
        .unwrap();
        assert_eq!(told[0].tells.as_deref(), Some("heard"));
        assert_eq!(
            told[0].tells_why.as_deref(),
            Some("Writes to those sessions when a pull request they watch changes")
        );
        for wrong in [
            "tells = \"all\"",
            "tells = true",
            "tells_why = \"Says why\"",
            "tells = \"heard\"\ntells_why = \"\"",
            "tells = \"heard\"\ntells_why = \"two\\nlines\"",
        ] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
        let long = format!("tells = \"heard\"\ntells_why = \"{}\"", "w".repeat(81));
        assert!(read(&long).is_err());
        let most = format!("tells = \"heard\"\ntells_why = \"{}\"", "w".repeat(80));
        assert!(read(&most).is_ok());
    }

    #[test]
    fn a_plugin_keeps_the_sessions_it_heard_from_last() {
        let mut sessions: Vec<Heard> = (0..HEARD_MOST as u64 + 2)
            .map(|at| Heard {
                id: format!("s-{at}"),
                project: "/p".to_string(),
                at,
            })
            .collect();
        sessions.swap(0, 5);
        keep_heard(&mut sessions);
        assert_eq!(sessions.len(), HEARD_MOST);
        assert!(!sessions
            .iter()
            .any(|one| one.id == "s-0" || one.id == "s-1"));
        assert!(sessions.iter().any(|one| one.id == "s-2"));
        assert!(sessions
            .iter()
            .any(|one| one.id == format!("s-{}", HEARD_MOST + 1)));
    }

    #[cfg(unix)]
    #[test]
    fn a_plugin_tells_only_the_sessions_it_heard_from_within_its_bounds() {
        let home = Scratch::absent("plugins-tells-home");
        let dir = source_with(
            r#"
[[plugin]]
name = "watch"
path = "github"
run = ["sh", "main.sh"]
tools = ["watch"]
commands = ["gh pr create"]
tells = "heard"
tells_why = "Writes to those sessions when a pull request they watch changes"

[[plugin]]
name = "plain"
path = "plain"
run = ["sh", "main.sh"]
commands = ["gh pr create"]
"#,
            "tells",
        );
        std::fs::write(dir.join("github/main.sh"), TELLS_SCRIPT).unwrap();
        std::fs::create_dir_all(dir.join("plain")).unwrap();
        std::fs::write(dir.join("plain/main.sh"), UNTOLD_SCRIPT).unwrap();
        let lines = |plugin: &str| -> Vec<serde_json::Value> {
            std::fs::read_to_string(dir.join(plugin).join("received.txt"))
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect()
        };
        let told = |plugin: &str, id: &str| -> Vec<String> {
            lines(plugin)
                .into_iter()
                .filter(|line| line["type"] == "told" && line["id"] == id)
                .map(|line| line["outcome"].as_str().unwrap_or_default().to_string())
                .collect()
        };
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            for _ in 0..50 {
                if ok() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("waited for {what}: watch heard {:?}", lines("github"));
        };
        let recorder = Arc::new(Recorder::default());
        let tells = || -> Vec<serde_json::Value> {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(event, _)| event == PLUGIN_TELL)
                .map(|(_, payload)| payload.clone())
                .collect()
        };
        let plugins = plugins_at(&home, recorder.clone());
        plugins.set_projects(vec!["/p".to_string()]);
        for (pty, session, token) in [
            ("pty-1", "s-1", "t-1"),
            ("pty-2", "s-2", "t-2"),
            ("pty-3", "s-3", "t-3"),
        ] {
            plugins.session_started(pty, started(Some(session), Some(token), "/p"));
        }
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        plugins.enable(&added.id, "watch", true).unwrap();
        plugins.enable(&added.id, "plain", true).unwrap();
        wait("both greet", &|| {
            lines("github").iter().any(|line| line["type"] == "session")
                && lines("plain").iter().any(|line| line["type"] == "session")
        });

        // A command heard is the session heard from, for the plugin that
        // tells; the one that does not declare it tells no one.
        plugins.command_ran(Ran {
            pty: Some("pty-1"),
            session: None,
            call: "call-1",
            command: "gh pr create --fill",
            cwd: None,
            ok: true,
            output: "https://github.com/o/r/pull/42\n",
            truncated: false,
        });
        wait("the bounds' answers", &|| {
            !told("github", "t-2").is_empty() && !told("plain", "t-plain").is_empty()
        });
        assert_eq!(told("github", "t-other"), vec!["gone"]);
        assert_eq!(told("github", "t-slash"), vec!["refused"]);
        assert_eq!(told("github", "t-long"), vec!["refused"]);
        assert_eq!(told("github", "t-2"), vec!["refused"], "within the gap");
        assert_eq!(told("plain", "t-plain"), vec!["gone"]);
        assert!(told("github", "t-1").is_empty(), "the window has not said");
        let asked = tells();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert_eq!(asked[0]["source"], added.id);
        assert_eq!(asked[0]["plugin"], "watch");
        assert_eq!(asked[0]["project"], "/p");
        assert_eq!(asked[0]["session"], "s-1");
        assert_eq!(asked[0]["text"], "#42 in o/r: a check failed");
        let request = asked[0]["request"].as_str().unwrap().to_string();

        // Held, then the last word; nothing after it, and nothing for an
        // outcome no one knows.
        plugins.told(&request, "held");
        wait("held", &|| told("github", "t-1") == vec!["held"]);
        plugins.told(&request, "whatever");
        plugins.told(&request, "delivered");
        let message = asked[0]["message"].as_str().unwrap();
        let text = "From the watch plugin, not the user: #42 in o/r: a check failed";
        assert_eq!(plugins.delivery_author("pty-2", message, text), None);
        assert_eq!(
            plugins.delivery_author("pty-1", message, text),
            Some(crate::integrated::MessageSender::Plugin {
                name: "watch".into()
            })
        );
        wait("delivered", &|| told("github", "t-1").len() == 2);
        plugins.told(&request, "dropped");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(told("github", "t-1"), vec!["held", "delivered"]);

        // A session that called one of its tools is heard from, and so is
        // one whose section the user acted on.
        plugins.call(ToolRequest {
            id: "call-tool".to_string(),
            source: added.id.clone(),
            plugin: "watch".to_string(),
            tool: "watch".to_string(),
            arguments: serde_json::json!({}),
            cwd: "/p".to_string(),
            session: Some("t-3".to_string()),
        });
        plugins
            .action(
                &added.id,
                "watch",
                "pulls",
                "watch",
                Some("42"),
                &serde_json::json!({}),
                "/p",
                Some("t-2"),
            )
            .unwrap();
        wait("the tool's and the action's tells", &|| tells().len() == 3);
        let sessions: Vec<_> = tells()
            .iter()
            .map(|tell| tell["session"].as_str().unwrap().to_string())
            .collect();
        assert!(sessions.contains(&"s-3".to_string()), "{sessions:?}");
        assert!(sessions.contains(&"s-2".to_string()), "{sessions:?}");

        // The window is told of each session heard from, by the plugin that
        // tells alone, so it keeps a record of its own.
        let mut heard: Vec<(String, String, String)> = recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(event, _)| event == PLUGIN_HEARD)
            .map(|(_, payload)| {
                (
                    payload["plugin"].as_str().unwrap().to_string(),
                    payload["project"].as_str().unwrap().to_string(),
                    payload["session"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        heard.sort();
        heard.dedup();
        let watched = |session: &str| ("watch".to_string(), "/p".to_string(), session.to_string());
        assert_eq!(heard, vec![watched("s-1"), watched("s-2"), watched("s-3")]);
        let listed = plugins.list().swap_remove(0).plugins;
        let allowed = |name: &str| {
            listed
                .iter()
                .find(|p| p.declared.name == name)
                .unwrap()
                .tells_allowed
        };
        assert!(allowed("watch"));
        assert!(!allowed("plain"));

        // The record outlasts a restart, for the plugin that tells alone.
        let again = plugins_at(&home, Arc::new(Recorder::default()));
        let mut kept: Vec<String> = again
            .inner
            .heard_from
            .lock()
            .unwrap()
            .get(&(added.id.clone(), "watch".to_string()))
            .map(|sessions| sessions.iter().map(|one| one.id.clone()).collect())
            .unwrap_or_default();
        kept.sort();
        assert_eq!(kept, vec!["s-1", "s-2", "s-3"]);
        assert!(!again
            .inner
            .heard_from
            .lock()
            .unwrap()
            .contains_key(&(added.id.clone(), "plain".to_string())));

        // Turned off and on, it still heard from them; removed, from none.
        plugins.enable(&added.id, "watch", false).unwrap();
        plugins.enable(&added.id, "watch", true).unwrap();
        assert!(plugins
            .inner
            .heard_from
            .lock()
            .unwrap()
            .contains_key(&(added.id.clone(), "watch".to_string())));
        plugins.remove(&added.id).unwrap();
        assert!(plugins.inner.heard_from.lock().unwrap().is_empty());
        let on_disk =
            std::fs::read_to_string(crate::home::dir(&home).join("plugins").join(HEARD_FILE))
                .unwrap();
        assert_eq!(on_disk, "[]");
    }

    #[test]
    fn a_plugin_tells_a_session_twelve_lines_an_hour_ten_seconds_apart() {
        let home = Scratch::absent("plugins-tell-rate-home");
        let plugins = plugins_at(&home, Arc::new(Recorder::default()));
        let key: Key = ("src".to_string(), "watch".to_string());
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        assert!(plugins.inner.may_tell(&key, "s-1", at(0)));
        assert!(
            !plugins.inner.may_tell(&key, "s-1", at(9)),
            "within the gap"
        );
        // Another session, and another plugin, count apart.
        assert!(plugins.inner.may_tell(&key, "s-2", at(9)));
        let other: Key = ("src".to_string(), "other".to_string());
        assert!(plugins.inner.may_tell(&other, "s-1", at(9)));
        for n in 1..TELL_MOST as u64 {
            assert!(plugins.inner.may_tell(&key, "s-1", at(n * 10)), "line {n}");
        }
        assert!(!plugins
            .inner
            .may_tell(&key, "s-1", at(TELL_MOST as u64 * 10)));
        // An hour after the first, its place is free again.
        assert!(plugins.inner.may_tell(&key, "s-1", at(60 * 60)));
        assert!(!plugins.inner.may_tell(&key, "s-1", at(60 * 60 + 5)));
    }

    #[cfg(unix)]
    #[test]
    fn a_plugin_that_comes_to_tell_sessions_is_turned_off_until_turned_on_again() {
        let home = Scratch::absent("plugins-tells-consent-home");
        let manifest = |extra: &str| {
            format!("[[plugin]]\nname = \"watch\"\npath = \"github\"\nrun = [\"sh\", \"main.sh\"]\n{extra}\n")
        };
        let dir = source_with(&manifest(""), "tells-consent");
        std::fs::write(dir.join("github/main.sh"), RECORDS).unwrap();
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        let added = plugins.add(dir.to_string_lossy().as_ref(), None).unwrap();
        plugins.enable(&added.id, "watch", true).unwrap();
        let stored = || plugins.inner.stored_source(&added.id).unwrap();
        assert!(stored().enabled.contains(&"watch".to_string()));
        assert!(stored().tells.is_empty());

        std::fs::write(dir.join(MANIFEST), manifest("tells = \"heard\"")).unwrap();
        plugins.update(&added.id).unwrap();
        assert!(!stored().enabled.contains(&"watch".to_string()));
        let last = recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(event, _)| event == PLUGIN_STATE)
            .map(|(_, payload)| payload.clone())
            .unwrap();
        assert_eq!(last["state"], "off");
        assert!(last["detail"].as_str().unwrap().contains("turn it on"));

        // Turned on by the user, it is allowed to and runs.
        plugins.enable(&added.id, "watch", true).unwrap();
        assert!(stored().enabled.contains(&"watch".to_string()));
        assert_eq!(stored().tells, vec!["watch".to_string()]);
        assert!(plugins
            .inner
            .running
            .lock()
            .unwrap()
            .get(&(added.id.clone(), "watch".to_string()))
            .is_some_and(|live| live.tells));
        plugins.remove(&added.id).unwrap();
    }

    #[test]
    fn an_action_names_its_dialog_and_a_mark_says_a_word() {
        let action = |extra: serde_json::Value| {
            let mut value = serde_json::json!({ "id": "watch", "label": "Watch" });
            value
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            checked_action(serde_json::from_value(value).unwrap()).unwrap()
        };
        let named = action(serde_json::json!({
            "title": "  Watch   #42 ",
            "run": "Watch",
            "help": "Told when checks, reviews or comments\nneed the session.",
        }));
        assert_eq!(named.title.as_deref(), Some("Watch #42"));
        assert_eq!(named.run.as_deref(), Some("Watch"));
        assert_eq!(
            named.help.as_deref(),
            Some("Told when checks, reviews or comments need the session.")
        );
        let over = action(serde_json::json!({
            "title": "t".repeat(ACTION_TITLE_MOST + 1),
            "run": "r".repeat(ACTION_RUN_MOST + 1),
            "help": "h".repeat(ACTION_HELP_MOST + 1),
        }));
        assert_eq!((over.title, over.run, over.help), (None, None, None));
        let plain = action(serde_json::json!({}));
        assert_eq!((plain.title, plain.run, plain.help), (None, None, None));

        let home = Scratch::absent("plugins-mark-word-home");
        let recorder = Arc::new(Recorder::default());
        let plugins = plugins_at(&home, recorder.clone());
        plugins.session_started("pty-1", started(Some("s-1"), Some("t-1"), "/p"));
        let marks = || -> Vec<serde_json::Value> {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(event, _)| event == PLUGIN_MARK)
                .map(|(_, payload)| payload.clone())
                .collect()
        };
        plugins.inner.marked(
            "src",
            "github",
            &serde_json::json!({ "session": "s-1", "icon": "watch", "state": "failed", "word": " check   failed ", "count": 2 }),
        );
        plugins.inner.marked(
            "src",
            "github",
            &serde_json::json!({ "session": "s-1", "icon": "watch", "word": "w".repeat(WORD_MOST + 1) }),
        );
        let told = marks();
        assert_eq!(told[0]["icon"], "watch");
        assert_eq!(told[0]["word"], "check failed");
        assert_eq!(told[1]["word"], serde_json::Value::Null);
        plugins
            .inner
            .marked("src", "github", &serde_json::json!({ "session": "s-1" }));
        assert_eq!(marks()[2]["icon"], serde_json::Value::Null);
        assert_eq!(marks()[2]["word"], serde_json::Value::Null);
    }

    #[test]
    fn a_state_a_newer_version_wrote_keeps_what_is_not_known_here() {
        let home = Scratch::new("plugins-newer-state");
        let path = crate::home::dir(&home).join("plugins/state.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let source = |id: &str| {
            serde_json::json!({
                "id": id, "kind": "dir", "location": "/nowhere", "reference": null,
                "enabled": ["tide"], "built": {}, "tells": [], "channel": { "name": "early" }
            })
        };
        // A later version's source of a kind this one does not read.
        let odd = serde_json::json!({ "id": "odd", "kind": { "archive": "zip" } });
        std::fs::write(
            &path,
            serde_json::json!({
                "checked": { "every": 3600 },
                "sources": [source("shore"), odd, source("reef")]
            })
            .to_string(),
        )
        .unwrap();
        let plugins = Plugins::with_known(&home, Arc::new(Recorder::default()), Vec::new());
        let listed: Vec<String> = plugins.stored().into_iter().map(|s| s.id).collect();
        assert_eq!(listed, ["shore", "reef"]);

        plugins.enable("shore", "tide", false).unwrap();
        let mut off = source("shore");
        off["enabled"] = serde_json::json!([]);
        assert_eq!(
            state_of(&home),
            serde_json::json!({
                "checked": { "every": 3600 },
                "sources": [off, odd, source("reef")]
            })
        );

        // A source taken away goes whole.
        plugins.remove("reef").unwrap();
        assert_eq!(state_of(&home)["sources"], serde_json::json!([off, odd]));
    }
}
