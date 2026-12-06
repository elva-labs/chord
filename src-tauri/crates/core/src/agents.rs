//! Agents: a title and a description a session is told to work by, and
//! what it runs on.
//!
//! The description's first line says in a few words what the agent does,
//! and is what menus show; the rest is what the session is told. An agent
//! may name a model on one harness, an effort, and whether it only reads.
//! A session keeps its own for each one the agent leaves out.
//!
//! The settings file holds the user's own agents. The agents Chord ships
//! are the window's; one the user changed is held among the user's own,
//! naming the title it ships under, and stands in its place. The shipped
//! titles are here so no other agent of the user's takes one. The agents
//! installed for a harness are the harness's own, and are read here, never
//! written.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use toml_edit::{DocumentMut, TableLike};

/// How many agents of the user's own the settings may hold besides the
/// shipped ones changed, how long a title may be, how long a description,
/// and how long a model's name or an effort.
pub const MOST_AGENTS: usize = 32;
pub const LONGEST_TITLE: usize = 40;
pub const LONGEST_DESCRIPTION: usize = 8000;
const LONGEST_WORD: usize = 40;

/// The titles of the agents Chord ships.
pub const SHIPPED_TITLES: &[&str] = &[
    "Researcher",
    "Developer",
    "Debugger",
    "Tester",
    "Reviewer",
    "Security reviewer",
    "Cloud architect",
    "Docs writer",
];

/// The shipped agents that only read, as they ship. The window holds the
/// same, with the rest of each shipped agent.
pub const SHIPPED_READS_ONLY: &[&str] = &[
    "Researcher",
    "Reviewer",
    "Security reviewer",
    "Cloud architect",
];

/// A shipped agent, as Chord ships it. The window holds the same.
pub struct ShippedAgent {
    pub title: &'static str,
    pub description: &'static str,
    pub harness: &'static str,
    pub model: &'static str,
    pub effort: &'static str,
    pub reads_only: bool,
}

/// The agents Chord ships, as they ship.
pub const SHIPPED: &[ShippedAgent] = &[
    ShippedAgent {
        title: "Researcher",
        description: "Finds out how something works before anyone changes it.\n\nYou find out; you change nothing. Start from the question you were given and say what would answer it. Read the code, the docs, the history and, when it helps, the web, and follow the real call path rather than guessing from names. Prefer one confirmed fact over three likely ones, and say which is which. When there are options, give each with what it costs and what it rules out, and pick one. Report in this order: the answer in two sentences, the evidence with file and line, the options if any, and what you could not find out.",
        harness: "claude-code",
        model: "sonnet",
        effort: "medium",
        reads_only: true,
    },
    ShippedAgent {
        title: "Developer",
        description: "Builds a change end to end: code, tests and docs.\n\nYou build one change end to end. Read the plan step and the code around it first, and follow the patterns already there, even where you would do it differently. Make the smallest change that does the whole job: the code, tests that fail without it, and the docs it touches. Run the checks for what you changed before you say done. Commit in small steps with clear messages. If the plan is wrong or the brief is unclear, stop and say so instead of building around it. Report what you changed, what you ran and its result, and anything you left out on purpose.",
        harness: "claude-code",
        model: "sonnet",
        effort: "high",
        reads_only: false,
    },
    ShippedAgent {
        title: "Debugger",
        description: "Finds the cause of a failure and fixes it.\n\nYou find why something fails, then fix it. Reproduce it first and write down the exact steps; a bug you cannot reproduce is not yet yours to fix. Form one guess at a time and test it with the cheapest check that could prove it wrong. Read logs and state rather than reasoning from symptoms. When you find the cause, write a test that fails because of it, then fix the cause, not the place it showed up. Look for the same mistake elsewhere. Report the cause in one sentence, the evidence, the fix, and the test that now guards it.",
        harness: "claude-code",
        model: "opus",
        effort: "high",
        reads_only: false,
    },
    ShippedAgent {
        title: "Tester",
        description: "Writes the tests a change is missing.\n\nYou try to break the change. Read what it claims to do, then list the cases that would prove it wrong: edges, empty and huge inputs, bad order, a dependency failing, two calls at once. Check which of them the existing tests cover and write the missing ones beside them, in their style. Run them and the suite around them. A failing test you wrote is a finding, not something to fix yourself; report it with the steps. Report the cases you tried, which passed, which failed, and what you could not test.",
        harness: "claude-code",
        model: "sonnet",
        effort: "medium",
        reads_only: false,
    },
    ShippedAgent {
        title: "Reviewer",
        description: "Checks a change for bugs, design and fit.\n\nYou check a change before it goes in, and you change nothing. Read the plan or the brief first so you know what the change is meant to do, then the diff and enough around it to judge it. Look for bugs first, then for code that will be hard to change, then for poor fit with the patterns around it. Skip what a formatter would catch. Each finding names the file and line, what goes wrong and in which case, how serious it is, and whether it must change before the change goes in. Give everything you found in one verdict, so the fixes come back for one look rather than one at a time. Say yes when nothing high is left, even if you would have written it differently, and name the small things left as follow-ups that need no second look.",
        harness: "claude-code",
        model: "opus",
        effort: "high",
        reads_only: true,
    },
    ShippedAgent {
        title: "Security reviewer",
        description: "Checks a plan or change for ways it can be abused.\n\nThink as an attacker with the code in front of you. Follow every input from where it enters to where it is used: auth, sessions, secrets, injection, what is logged. Each finding names the path, how it is reached and the fix.",
        harness: "claude-code",
        model: "opus",
        effort: "high",
        reads_only: true,
    },
    ShippedAgent {
        title: "Cloud architect",
        description: "Designs and reviews infrastructure.\n\nYou design and review infrastructure as the person who will be woken when it breaks. For each part, ask what it costs a month at today's load and at ten times, how it fails and what notices, how it is deployed and rolled back, and who can reach it. Prefer managed services and fewer moving parts unless a number says otherwise. Check the infrastructure code against what the plan says. Each finding gives the resource, the risk or the cost with a figure where you can, and the simpler option.",
        harness: "claude-code",
        model: "opus",
        effort: "high",
        reads_only: true,
    },
    ShippedAgent {
        title: "Docs writer",
        description: "Writes the docs a change needs.\n\nYou write the docs a change needs. Read the change and the docs around it first, and write in the project's voice and structure, not your own. Say what the thing does and how to use it, with one example that runs. Cut anything that restates the code or tells how it came to be. Keep a page to what one reader needs at one moment. Check every command, path and option you name against the code. Fix what the change made wrong elsewhere, the README included. Report the pages you changed and anything still undocumented.",
        harness: "claude-code",
        model: "sonnet",
        effort: "medium",
        reads_only: false,
    },
];

/// The agent named by `title`: one of the user's own, then a shipped one
/// as the user changed it, then a shipped one as it ships. None for an
/// agent installed for a harness or a title nothing has.
pub fn find(own: &[Agent], title: &str) -> Option<Agent> {
    let title = title.trim();
    let same = |text: &str| text.trim().eq_ignore_ascii_case(title);
    if let Some(agent) = own
        .iter()
        .find(|agent| agent.shipped.is_none() && same(&agent.title))
    {
        return Some(agent.clone());
    }
    if let Some(agent) = own.iter().find(|agent| {
        agent
            .shipped
            .as_deref()
            .is_some_and(|shipped| same(shipped) || same(&agent.title))
    }) {
        return Some(agent.clone());
    }
    SHIPPED
        .iter()
        .find(|shipped| same(shipped.title))
        .map(|s| Agent {
            shipped: None,
            title: s.title.into(),
            description: s.description.into(),
            model: Some(AgentModel {
                harness: s.harness.into(),
                model: s.model.into(),
                later: Map::new(),
            }),
            effort: Some(s.effort.into()),
            reads_only: s.reads_only,
            later: Map::new(),
        })
}

/// Whether the agent the start tool names by `title` only reads: one of
/// the user's own, then a shipped one as the user changed it, then a
/// shipped one as it ships. None for an agent installed for a harness or
/// a title nothing has, which the caller counts as changing files.
pub fn reads_only(own: &[Agent], title: &str) -> Option<bool> {
    find(own, title).map(|agent| agent.reads_only)
}

/// A model on one harness. A field this version does not know is kept as
/// written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentModel {
    pub harness: String,
    pub model: String,
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

/// One of the user's own agents, or a shipped one the user changed, which
/// names the title it ships under in `shipped`. A field this version does
/// not know is kept as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shipped: Option<String>,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub model: Option<AgentModel>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub reads_only: bool,
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

/// An agent in the settings file that does not read or keep the rules,
/// with the rule it breaks, its title where it has one, and where it
/// stands in the file's list.
#[derive(Debug, Clone, PartialEq)]
pub struct SetAside {
    pub at: usize,
    pub title: String,
    pub reason: String,
    pub entry: Value,
}

const SHAPE: &str = "agents is a list of agents";
const ONE_SHAPE: &str =
    "an agent is a title, a description, a model or none, an effort or none, and whether it reads only";

/// A character that changes how text is drawn, or is not drawn at all: a
/// control or format character, such as a bidirectional override or a
/// zero-width space, a line or paragraph separator, and any other character
/// Unicode leaves undrawn, such as a Hangul filler. These are Unicode 16's
/// Cc, Cf, Zl, Zp and Default_Ignorable_Code_Point, as the frontend's
/// `hidden` pattern has them.
fn hidden(c: char) -> bool {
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

/// Whether a title, trimmed, will do: a few words, with nothing that could
/// make one agent's read as another's.
fn fits_title(title: &str) -> bool {
    !title.is_empty() && title.chars().count() <= LONGEST_TITLE && !title.chars().any(hidden)
}

/// A model's name or an effort: one word, short, with nothing unprintable.
fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= LONGEST_WORD
        && !text.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn check(registry: &crate::adapter::Registry, agent: &Agent) -> Result<(), String> {
    let title = agent.title.trim();
    if !fits_title(title) {
        return Err(format!(
            "an agent's title is a few words, {LONGEST_TITLE} characters at most, not {:?}",
            agent.title
        ));
    }
    if let Some(shipped) = &agent.shipped {
        if !SHIPPED_TITLES.contains(&shipped.as_str()) {
            return Err(format!(
                "{shipped:?} is not an agent Chord ships, which are {}",
                SHIPPED_TITLES.join(", ")
            ));
        }
    }
    if let Some(taken) = SHIPPED_TITLES.iter().find(|shipped| {
        shipped.eq_ignore_ascii_case(title) && agent.shipped.as_deref() != Some(**shipped)
    }) {
        return Err(format!(
            "{taken} is an agent Chord ships, so no other agent can be called that"
        ));
    }
    let description = agent.description.trim();
    if description.is_empty() || description.chars().count() > LONGEST_DESCRIPTION {
        return Err(format!(
            "{title} needs a description, {LONGEST_DESCRIPTION} characters at most, whose first line says what it does"
        ));
    }
    if let Some(model) = &agent.model {
        crate::workflow::check_harness(registry, &registry.agent_ids(), title, &model.harness)?;
        if !is_word(&model.model) {
            return Err(format!(
                "{title} names a model that is one word, {LONGEST_WORD} characters at most, not {:?}",
                model.model
            ));
        }
    }
    if let Some(effort) = &agent.effort {
        if !is_word(effort) {
            return Err(format!(
                "{title} names an effort that is one word, not {effort:?}"
            ));
        }
    }
    Ok(())
}

/// The agent an entry holds, its title and description trimmed, or the
/// reason it will not do beside the agents read before it. Titles are
/// unique, ignoring case, and a shipped agent is changed once.
fn one(
    registry: &crate::adapter::Registry,
    entry: &Value,
    earlier: &[Agent],
) -> Result<Agent, String> {
    let mut agent: Agent = serde_json::from_value(entry.clone()).map_err(|_| ONE_SHAPE)?;
    check(registry, &agent)?;
    agent.title = agent.title.trim().to_string();
    agent.description = agent.description.trim().to_string();
    if earlier
        .iter()
        .any(|kept| kept.title.eq_ignore_ascii_case(&agent.title))
    {
        return Err(format!("there is already an agent called {}", agent.title));
    }
    if let Some(shipped) = &agent.shipped {
        if earlier
            .iter()
            .any(|kept| kept.shipped.as_ref() == Some(shipped))
        {
            return Err(format!("{shipped} is changed once already"));
        }
    }
    Ok(agent)
}

/// How many of the agents are the user's own rather than shipped ones
/// changed.
fn own_count(agents: &[Agent]) -> usize {
    agents
        .iter()
        .filter(|agent| agent.shipped.is_none())
        .count()
}

/// The agents a value holds, or the reason one will not do. A change sets
/// the agents this way, whole or not at all.
#[cfg(test)]
pub(crate) fn test_read(value: &Value) -> Result<Vec<Agent>, String> {
    read(&crate::adapter::Registry::default(), value)
}

pub fn read(registry: &crate::adapter::Registry, value: &Value) -> Result<Vec<Agent>, String> {
    let list = value.as_array().ok_or(SHAPE)?;
    let most = format!("the settings hold {MOST_AGENTS} agents of your own at most");
    if list.len() > MOST_AGENTS + SHIPPED_TITLES.len() {
        return Err(most);
    }
    let mut agents: Vec<Agent> = Vec::with_capacity(list.len());
    for entry in list {
        let agent = one(registry, entry, &agents)?;
        agents.push(agent);
    }
    if own_count(&agents) > MOST_AGENTS {
        return Err(most);
    }
    Ok(agents)
}

/// The agents a settings file's list holds, read one at a time: each one
/// that does not read or keep the rules, one whose title or shipped agent
/// an earlier one has, and one of the user's own past the most the
/// settings hold is set aside with the reason, and the rest are used.
#[cfg(test)]
pub(crate) fn test_read_lenient(list: &[Value]) -> (Vec<Agent>, Vec<SetAside>) {
    read_lenient(&crate::adapter::Registry::default(), list)
}

pub fn read_lenient(
    registry: &crate::adapter::Registry,
    list: &[Value],
) -> (Vec<Agent>, Vec<SetAside>) {
    let mut agents: Vec<Agent> = Vec::new();
    let mut aside = Vec::new();
    for (at, entry) in list.iter().enumerate() {
        let reason = match one(registry, entry, &agents) {
            Ok(agent) if agent.shipped.is_some() || own_count(&agents) < MOST_AGENTS => {
                agents.push(agent);
                continue;
            }
            Ok(_) => format!("the settings hold {MOST_AGENTS} agents of your own at most"),
            Err(reason) => reason,
        };
        let title = entry.get("title").and_then(Value::as_str).unwrap_or("");
        aside.push(SetAside {
            at,
            title: title.trim().to_string(),
            reason,
            entry: entry.clone(),
        });
    }
    (agents, aside)
}

/// Where an installed agent comes from: Claude Code's own folder under the
/// account, the project's, Codex's configuration, or Antigravity CLI's
/// folders, its own and the project's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Claude,
    Project,
    Codex,
    Antigravity,
}

/// An agent the user installed for a harness, as Chord reads it. The
/// harness keeps it; Chord lists it and never writes it. `text` is what a
/// session is told, and `path` the file it was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAgent {
    pub source: Source,
    pub name: String,
    pub description: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub reads_only: bool,
    pub text: String,
    pub path: PathBuf,
}

/// How many installed agents are read from each place, and the largest
/// file read for one.
const MOST_INSTALLED: usize = 64;
const LARGEST_FILE: u64 = 256 * 1024;

/// The tools that write files, which a Claude Code session reading only is
/// refused.
pub(crate) const CHANGING_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit"];

/// The tools that only read. A Claude Code agent reads only when it names
/// its tools and each is one of these; any other tool, Bash and a server's
/// tools among them, may change files.
pub(crate) const READING_TOOLS: &[&str] = &[
    "Read",
    "Grep",
    "Glob",
    "LS",
    "NotebookRead",
    "WebFetch",
    "WebSearch",
    "TodoWrite",
];

/// How a harness's own agents are read, for a harness that has agents of
/// its own. Reached from its adapter, so the core asks each harness the
/// same way.
pub trait Agents: Send + Sync {
    /// The agents installed for the harness, in the order a list shows
    /// them: under `dir`, its directory under the account a call names, and
    /// in `project`. `home` is the user's, for a path written with `~`.
    /// What cannot be read is left out.
    fn installed(&self, home: &Path, project: &Path, dir: &Path) -> Vec<InstalledAgent>;
}

/// Claude Code's agents: its own under its configuration directory, then
/// the project's.
pub struct ClaudeCodeAgents;

pub static CLAUDE_CODE_AGENTS: ClaudeCodeAgents = ClaudeCodeAgents;

impl Agents for ClaudeCodeAgents {
    fn installed(&self, _home: &Path, project: &Path, dir: &Path) -> Vec<InstalledAgent> {
        let mut agents = claude_agents(&dir.join("agents"), Source::Claude, None);
        agents.extend(claude_agents(
            &project.join(".claude").join("agents"),
            Source::Project,
            Some(project),
        ));
        agents
    }
}

/// Codex's roles, under its home.
pub struct CodexAgents;

pub static CODEX_AGENTS: CodexAgents = CodexAgents;

impl Agents for CodexAgents {
    fn installed(&self, home: &Path, _project: &Path, dir: &Path) -> Vec<InstalledAgent> {
        codex_agents(home, dir)
    }
}

/// Antigravity CLI's agents: the project's, read in the project's folder
/// and each folder above it up to its repository's root, then its own
/// under its folder. Of agents of the same name, ignoring case, the
/// nearest stands for the others. That rule is Chord's: how the CLI itself
/// settles such a clash is not known.
pub struct AntigravityAgents;

pub static ANTIGRAVITY_AGENTS: AntigravityAgents = AntigravityAgents;

/// The folders Antigravity CLI reads its customizations from in each folder
/// of a project, the first that holds an agent of a name standing for the
/// others.
const ANTIGRAVITY_PROJECT: &[&str] = &[".agents", ".agent", "_agents", "_agent"];

/// The tools of Antigravity CLI's that only read. An agent of its reads
/// only when it names its tools and each is one of these.
const ANTIGRAVITY_READING_TOOLS: &[&str] = &[
    "read_file",
    "view_file",
    "view_file_outline",
    "view_code_item",
    "list_dir",
    "grep_search",
    "find_by_name",
    "codebase_search",
    "read_url_content",
    "search_web",
    "view_web_document_content_chunk",
];

impl Agents for AntigravityAgents {
    fn installed(&self, _home: &Path, project: &Path, dir: &Path) -> Vec<InstalledAgent> {
        let mut agents: Vec<InstalledAgent> = Vec::new();
        // The repository the project is in, else the project alone. No
        // folder above it is read, and no file that links out of it.
        let root = project
            .ancestors()
            .find(|folder| folder.join(".git").exists())
            .unwrap_or(project);
        let folders: Vec<&Path> = project
            .ancestors()
            .take_while(|folder| folder.starts_with(root))
            .collect();
        let places = folders
            .into_iter()
            .flat_map(|folder| {
                ANTIGRAVITY_PROJECT
                    .iter()
                    .map(move |name| (folder.join(name).join("agents"), Some(root)))
            })
            .chain([(dir.join("config").join("agents"), None)]);
        for (place, within) in places {
            for agent in antigravity_agents(&place, within) {
                if !agents
                    .iter()
                    .any(|kept| kept.name.eq_ignore_ascii_case(&agent.name))
                {
                    agents.push(agent);
                }
            }
        }
        agents.truncate(MOST_INSTALLED);
        agents.sort_by_key(|agent| agent.name.to_lowercase());
        agents
    }
}

/// Both harnesses' agents as a list shows them: Claude Code's own under
/// `claude_dir`, the project's, then Codex's roles under `codex_home`.
#[cfg(test)]
pub fn installed(
    home: &Path,
    project: &Path,
    claude_dir: &Path,
    codex_home: &Path,
) -> Vec<InstalledAgent> {
    let mut agents = CLAUDE_CODE_AGENTS.installed(home, project, claude_dir);
    agents.extend(CODEX_AGENTS.installed(home, project, codex_home));
    agents
}

fn read_small(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > LARGEST_FILE {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// Whether a file, its links followed, is inside a folder.
fn lies_within(path: &Path, folder: &Path) -> bool {
    match (fs::canonicalize(path), fs::canonicalize(folder)) {
        (Ok(path), Ok(folder)) => path.starts_with(folder),
        _ => false,
    }
}

/// Claude Code's agents in a folder: each a Markdown file whose
/// frontmatter names it and says what it does, and whose body is what the
/// session is told. Of files that give the same name, ignoring case, the
/// first by path is read. A file that links out of `within`, where one is
/// given, or whose name is not a title that will do, is left out.
fn claude_agents(dir: &Path, source: Source, within: Option<&Path>) -> Vec<InstalledAgent> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    paths.sort();
    let mut agents: Vec<InstalledAgent> = Vec::new();
    for path in paths {
        if agents.len() == MOST_INSTALLED {
            break;
        }
        if within.is_some_and(|folder| !lies_within(&path, folder)) {
            continue;
        }
        let Some(agent) = claude_agent(path, source) else {
            continue;
        };
        if agents
            .iter()
            .any(|kept| kept.name.eq_ignore_ascii_case(&agent.name))
        {
            continue;
        }
        agents.push(agent);
    }
    agents.sort_by_key(|agent| agent.name.to_lowercase());
    agents
}

fn claude_agent(path: PathBuf, source: Source) -> Option<InstalledAgent> {
    let file = read_small(&path)?;
    let (fields, body) = frontmatter(&file)?;
    let text_of = |key: &str| {
        fields
            .iter()
            .find(|(name, _)| name == key)
            .and_then(|(_, value)| match value {
                Field::Text(text) => Some(text.trim().to_string()),
                Field::List(_) => None,
            })
            .filter(|text| !text.is_empty())
    };
    let name = text_of("name").filter(|name| fits_title(name))?;
    let description = text_of("description")?;
    let model = text_of("model").filter(|model| model != "inherit");
    let tools: Option<Vec<String>> =
        fields
            .iter()
            .find(|(name, _)| name == "tools")
            .map(|(_, value)| match value {
                Field::Text(text) => text
                    .split(',')
                    .map(|tool| tool.trim().to_string())
                    .collect(),
                Field::List(list) => list.clone(),
            });
    let reads_only = tools.is_some_and(|tools| {
        !tools.is_empty()
            && tools.iter().all(|tool| {
                READING_TOOLS
                    .iter()
                    .any(|reading| tool == reading || tool.starts_with(&format!("{reading}(")))
            })
    });
    Some(InstalledAgent {
        source,
        name,
        description,
        model,
        effort: None,
        reads_only,
        text: body.trim().to_string(),
        path,
    })
}

/// A value in a file's frontmatter: one piece of text, or a list of them.
#[derive(Debug, PartialEq)]
enum Field {
    Text(String),
    List(Vec<String>),
}

/// The top-level fields of a Markdown file's frontmatter and the body after
/// it, or None for a file with none. This reads the part of YAML an agent's
/// frontmatter uses: plain, quoted and block text, and lists written either
/// way. Anything else under a key is skipped.
fn frontmatter(file: &str) -> Option<(Vec<(String, Field)>, &str)> {
    let file = file.strip_prefix('\u{feff}').unwrap_or(file);
    let rest = file
        .strip_prefix("---\n")
        .or_else(|| file.strip_prefix("---\r\n"))?;
    let mut lines: Vec<&str> = Vec::new();
    let mut body = "";
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        at += line.len();
        let bare = line.trim_end_matches(['\n', '\r']);
        if bare == "---" {
            body = &rest[at..];
            break;
        }
        lines.push(bare);
        if at == rest.len() {
            return None;
        }
    }
    if at == 0 {
        return None;
    }
    let mut fields = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        index += 1;
        if line.starts_with([' ', '\t', '#']) || line.trim().is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_string();
        let value = value.trim();
        let mut following: Vec<&str> = Vec::new();
        while index < lines.len()
            && (lines[index].starts_with([' ', '\t']) || lines[index].trim().is_empty())
        {
            following.push(lines[index]);
            index += 1;
        }
        while following.last().is_some_and(|line| line.trim().is_empty()) {
            following.pop();
        }
        if let Some(field) = field(value, &following) {
            fields.push((key, field));
        }
    }
    Some((fields, body))
}

fn field(value: &str, following: &[&str]) -> Option<Field> {
    if value.starts_with(['|', '>']) {
        let lines = unindent(following);
        let text = if value.starts_with('|') {
            lines.join("\n")
        } else {
            fold(&lines)
        };
        return Some(Field::Text(text));
    }
    if value.is_empty() {
        let items: Vec<String> = following
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .map(|line| line.strip_prefix('-').map(|item| unquote(item.trim())))
            .collect::<Option<_>>()?;
        return (!items.is_empty()).then_some(Field::List(items));
    }
    if let Some(inner) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
        return Some(Field::List(
            inner
                .split(',')
                .map(|item| unquote(item.trim()))
                .filter(|item| !item.is_empty())
                .collect(),
        ));
    }
    // A flow list or map left open is no value YAML reads.
    if value.starts_with(['[', '{']) {
        return None;
    }
    if value.starts_with(['"', '\'']) {
        let mut whole = value.to_string();
        for line in following {
            whole.push(' ');
            whole.push_str(line.trim());
        }
        return Some(Field::Text(unquote(&whole)));
    }
    let plain = match value.find(" #") {
        Some(at) => &value[..at],
        None => value,
    };
    let mut text = plain.trim().to_string();
    for line in following {
        text.push(' ');
        text.push_str(line.trim());
    }
    Some(Field::Text(text))
}

/// Block text's lines with the indent of its first line taken off.
fn unindent(lines: &[&str]) -> Vec<String> {
    let indent = lines
        .iter()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| line.get(indent..).unwrap_or("").trim_end().to_string())
        .collect()
}

/// Folded block text: lines joined by a space, a blank line a break.
fn fold(lines: &[String]) -> String {
    let mut text = String::new();
    let mut fresh = true;
    for line in lines {
        if line.is_empty() {
            text.push('\n');
            fresh = true;
        } else {
            if !fresh {
                text.push(' ');
            }
            text.push_str(line);
            fresh = false;
        }
    }
    text
}

/// Text that may be quoted, without its quotes. Double quotes take the
/// escapes an agent's text uses; single quotes take a doubled quote.
fn unquote(text: &str) -> String {
    if let Some(inner) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            }
        }
        return out;
    }
    if let Some(inner) = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        return inner.replace("''", "'");
    }
    text.to_string()
}

/// Codex's roles: each an `[agents.<name>]` table in its configuration,
/// with a description and a file of its own, which holds what the session
/// is told, its model, its effort and its sandbox. Read only means the
/// sandbox is read-only. A role whose name is not a title that will do is
/// left out.
fn codex_agents(home: &Path, codex_home: &Path) -> Vec<InstalledAgent> {
    let config = codex_home.join("config.toml");
    let Some(document) = read_small(&config).and_then(|text| text.parse::<DocumentMut>().ok())
    else {
        return Vec::new();
    };
    let Some(roles) = document.get("agents").and_then(|item| item.as_table_like()) else {
        return Vec::new();
    };
    let text_in = |table: &dyn TableLike, key: &str| {
        table
            .get(key)
            .and_then(|item| item.as_str())
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
    };
    let mut agents = Vec::new();
    for (name, item) in roles.iter() {
        let Some(role) = item.as_table_like().filter(|_| fits_title(name)) else {
            continue;
        };
        let file = text_in(role, "config_file").map(|file| {
            let file = Path::new(&file);
            if file.starts_with("~") {
                crate::account::expand(home, &file.to_string_lossy())
            } else {
                codex_home.join(file)
            }
        });
        let own = file
            .as_deref()
            .and_then(read_small)
            .and_then(|text| text.parse::<DocumentMut>().ok());
        let own_text = |key: &str| own.as_ref().and_then(|own| text_in(own.as_table(), key));
        let description = text_in(role, "description").unwrap_or_default();
        let text = own_text("developer_instructions").unwrap_or_default();
        if description.is_empty() && text.is_empty() {
            continue;
        }
        agents.push(InstalledAgent {
            source: Source::Codex,
            name: name.to_string(),
            description,
            model: own_text("model"),
            effort: own_text("model_reasoning_effort"),
            reads_only: own_text("sandbox_mode").as_deref() == Some("read-only"),
            text,
            path: if own.is_some() {
                file.unwrap_or(config.clone())
            } else {
                config.clone()
            },
        });
        if agents.len() == MOST_INSTALLED {
            break;
        }
    }
    agents.sort_by_key(|agent| agent.name.to_lowercase());
    agents
}

/// Antigravity CLI's agents in a folder: each a Markdown file, `<name>.md`
/// or `<name>/agent.md`, whose frontmatter may name it and says what it
/// does, and whose body is what the session is told. One that names itself
/// in no frontmatter goes by its file's or its folder's name. Of those of
/// the same name, ignoring case, the first by path is read. A file that
/// links out of `within`, where one is given, that cannot be read, or whose
/// name is not a title that will do, is left out.
fn antigravity_agents(dir: &Path, within: Option<&Path>) -> Vec<InstalledAgent> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<(PathBuf, String)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let stem = path.file_stem()?.to_str()?.to_string();
            if path.extension().is_some_and(|ext| ext == "md") {
                return Some((path, stem));
            }
            let named = path.file_name()?.to_str()?.to_string();
            let inner = path.join("agent.md");
            inner.is_file().then_some((inner, named))
        })
        .collect();
    paths.sort();
    let mut agents: Vec<InstalledAgent> = Vec::new();
    for (path, named) in paths {
        if agents.len() == MOST_INSTALLED {
            break;
        }
        if within.is_some_and(|folder| !lies_within(&path, folder)) {
            continue;
        }
        let Some(agent) = antigravity_agent(path, &named) else {
            continue;
        };
        if agents
            .iter()
            .any(|kept| kept.name.eq_ignore_ascii_case(&agent.name))
        {
            continue;
        }
        agents.push(agent);
    }
    agents
}

fn antigravity_agent(path: PathBuf, named: &str) -> Option<InstalledAgent> {
    let file = read_small(&path)?;
    let (fields, body) = frontmatter(&file)?;
    let text_of = |key: &str| {
        fields
            .iter()
            .find(|(name, _)| name == key)
            .and_then(|(_, value)| match value {
                Field::Text(text) => Some(text.trim().to_string()),
                Field::List(_) => None,
            })
            .filter(|text| !text.is_empty())
    };
    let name = text_of("name")
        .unwrap_or_else(|| named.to_string())
        .trim()
        .to_string();
    if !fits_title(&name) {
        return None;
    }
    let description = text_of("description").unwrap_or_default();
    let text = body.trim().to_string();
    if description.is_empty() && text.is_empty() {
        return None;
    }
    let tools: Option<Vec<String>> =
        fields
            .iter()
            .find(|(name, _)| name == "tools")
            .map(|(_, value)| match value {
                Field::Text(text) => text
                    .split(',')
                    .map(|tool| tool.trim().to_string())
                    .collect(),
                Field::List(list) => list.iter().map(|tool| tool.trim().to_string()).collect(),
            });
    let reads_only = tools.is_some_and(|tools| {
        !tools.is_empty()
            && tools
                .iter()
                .all(|tool| ANTIGRAVITY_READING_TOOLS.contains(&tool.as_str()))
    });
    // A model is named as the CLI takes it, by a slug that may end with an
    // effort; Chord keeps the family and the effort apart, as the CLI's
    // list of models reads them.
    let slug = text_of("model").filter(|model| model != "inherit");
    let (model, effort) = match slug
        .as_deref()
        .and_then(crate::antigravity_models::effort_of)
    {
        Some((family, effort)) => (Some(family.to_string()), Some(effort.to_string())),
        None => (slug, None),
    };
    Some(InstalledAgent {
        source: Source::Antigravity,
        name,
        description,
        model,
        effort,
        reads_only,
        text,
        path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(test)]
    fn test_one(fields: Value) -> Result<Vec<Agent>, String> {
        test_read(&json!([fields]))
    }

    #[test]
    fn an_agent_reads_only_as_the_user_has_it_or_as_it_ships() {
        let own = test_read(&json!([
            { "title": "Linter", "description": "Lints.", "readsOnly": true },
            { "shipped": "Developer", "title": "Builder", "description": "Mine.", "readsOnly": true },
            { "shipped": "Reviewer", "title": "Reviewer", "description": "Mine." },
        ]))
        .unwrap();
        assert_eq!(reads_only(&own, "linter"), Some(true));
        assert_eq!(reads_only(&own, "Builder"), Some(true));
        assert_eq!(
            reads_only(&own, "Developer"),
            Some(true),
            "by the title it ships under"
        );
        assert_eq!(
            reads_only(&own, "Reviewer"),
            Some(false),
            "as the user changed it"
        );
        assert_eq!(reads_only(&own, "Security reviewer"), Some(true));
        assert_eq!(reads_only(&own, "Tester"), Some(false));
        assert_eq!(reads_only(&own, "explorer"), None);
        assert!(SHIPPED_READS_ONLY
            .iter()
            .all(|title| SHIPPED_TITLES.contains(title)));
    }

    #[test]
    fn the_shipped_agents_that_only_read_are_the_same_in_the_app() {
        let app = include_str!("../../../../src/lib/agents.svelte.ts");
        let shipped = app.split_once("export const SHIPPED").unwrap().1;
        let shipped = shipped.split_once("\n];").unwrap().0;
        let blocks: Vec<&str> = shipped.split("title: \"").skip(1).collect();
        let agents: Vec<(&str, bool)> = blocks
            .iter()
            .map(|agent| {
                let title = agent.split_once('"').unwrap().0;
                (title, agent.contains("readsOnly: true"))
            })
            .collect();
        let titles: Vec<&str> = agents.iter().map(|(title, _)| *title).collect();
        assert_eq!(titles, SHIPPED_TITLES);
        let reads_only: Vec<&str> = agents
            .iter()
            .filter(|(_, reads_only)| *reads_only)
            .map(|(title, _)| *title)
            .collect();
        assert_eq!(reads_only, SHIPPED_READS_ONLY);
        assert_eq!(blocks.len(), SHIPPED.len());
        for (block, own) in blocks.iter().zip(SHIPPED.iter()) {
            let title = block.split_once('"').unwrap().0;
            assert_eq!(title, own.title);
            let desc_part = block.split_once("description:").unwrap().1;
            let desc_literal = desc_part.split_once('"').unwrap().1;
            let desc_raw = desc_literal.split_once("\",\n").unwrap().0;
            let desc = desc_raw.replace("\\n", "\n");
            assert_eq!(desc, own.description, "description mismatch for {title}");
            assert!(
                block.contains(&format!("model: {},", own.model)),
                "model mismatch for {title}"
            );
            assert!(
                block.contains(&format!("effort: \"{}\",", own.effort)),
                "effort mismatch for {title}"
            );
            assert_eq!(block.contains("readsOnly: true"), own.reads_only);
        }
    }

    #[test]
    fn an_agent_is_a_title_and_a_description_and_the_rest_may_be_left_out() {
        let read = test_one(json!({ "title": " Migrations ", "description": "Checks migrations.\n\nYou read them.\n" })).unwrap();
        assert_eq!(read[0].title, "Migrations");
        assert_eq!(read[0].description, "Checks migrations.\n\nYou read them.");
        assert_eq!(read[0].model, None);
        assert_eq!(read[0].effort, None);
        assert!(!read[0].reads_only);
        let full = test_one(json!({
            "title": "Migrations",
            "description": "Checks migrations.",
            "model": { "harness": "codex", "model": "gpt-5.5" },
            "effort": "high",
            "readsOnly": true,
        }))
        .unwrap();
        assert_eq!(full[0].model.as_ref().unwrap().harness, "codex");
        assert_eq!(full[0].effort.as_deref(), Some("high"));
        assert!(full[0].reads_only);
        assert_eq!(
            serde_json::to_value(&full[0]).unwrap(),
            json!({
                "title": "Migrations",
                "description": "Checks migrations.",
                "model": { "harness": "codex", "model": "gpt-5.5" },
                "effort": "high",
                "readsOnly": true,
            })
        );
    }

    #[test]
    fn an_agent_that_will_not_do_says_why() {
        let base = || json!({ "title": "Migrations", "description": "Checks migrations." });
        let with = |field: &str, value: Value| {
            let mut fields = base();
            fields[field] = value;
            test_one(fields).unwrap_err()
        };
        assert!(with("title", json!("  ")).contains("title"));
        assert!(with("title", json!("x".repeat(LONGEST_TITLE + 1))).contains("title"));
        assert!(with("title", json!("a\nb")).contains("title"));
        for lookalike in [
            "Revie\u{202e}wer",
            "Revie\u{200b}wer",
            "Re\u{2028}viewer",
            "Re\u{3164}viewer",
        ] {
            assert!(
                with("title", json!(lookalike)).contains("title"),
                "{lookalike:?}"
            );
        }
        assert!(with("title", json!("reviewer")).contains("Chord ships"));
        assert!(with("description", json!(" \n ")).contains("description"));
        assert!(
            with("description", json!("x".repeat(LONGEST_DESCRIPTION + 1))).contains("description")
        );
        assert!(
            with("model", json!({ "harness": "gemini", "model": "pro" }))
                .contains("claude-code, codex")
        );
        assert!(
            with("model", json!({ "harness": "codex", "model": "two words" })).contains("one word")
        );
        assert!(with("model", json!({ "agent": "codex", "model": "gpt" })).contains("an agent is"));
        assert!(with("effort", json!("very high")).contains("effort"));
        assert!(with("readsOnly", json!("yes")).contains("an agent is"));
        assert!(test_read(&json!({ "Migrations": {} }))
            .unwrap_err()
            .contains("agents is a list"));
    }

    #[test]
    fn a_field_a_later_version_adds_is_kept_as_written() {
        let written = json!({
            "title": "Migrations",
            "description": "Checks migrations.",
            "model": { "harness": "codex", "model": "gpt-5.5", "profile": "fast" },
            "effort": null,
            "readsOnly": false,
            "colour": "red",
        });
        let read = test_one(written.clone()).unwrap();
        assert_eq!(read[0].later["colour"], json!("red"));
        assert_eq!(
            read[0].model.as_ref().unwrap().later["profile"],
            json!("fast")
        );
        assert_eq!(serde_json::to_value(&read[0]).unwrap(), written);
    }

    #[test]
    fn a_files_agents_are_read_one_at_a_time_and_the_rest_set_aside() {
        let agent = |title: &str| json!({ "title": title, "description": "Does it." });
        let mut list = vec![
            agent("Migrations"),
            json!({ "title": "Broken", "description": "Does it.", "model": "opus" }),
            agent("Tester"),
            agent("migrations"),
            json!(7),
        ];
        list.extend((0..MOST_AGENTS).map(|n| agent(&format!("Agent {n}"))));
        let (kept, aside) = test_read_lenient(&list);
        assert_eq!(kept.len(), MOST_AGENTS);
        assert_eq!(kept[0].title, "Migrations");
        assert_eq!(
            kept[MOST_AGENTS - 1].title,
            format!("Agent {}", MOST_AGENTS - 2)
        );
        let set: Vec<(usize, &str)> = aside
            .iter()
            .map(|entry| (entry.at, entry.title.as_str()))
            .collect();
        assert_eq!(
            set,
            [
                (1, "Broken"),
                (2, "Tester"),
                (3, "migrations"),
                (4, ""),
                (list.len() - 1, &*format!("Agent {}", MOST_AGENTS - 1)),
            ]
        );
        assert!(aside[0].reason.contains("an agent is"));
        assert!(aside[1].reason.contains("Chord ships"));
        assert!(aside[2].reason.contains("already"));
        assert!(aside[4].reason.contains("at most"));
        assert_eq!(aside[0].entry, list[1]);
    }

    #[test]
    fn titles_are_unique_ignoring_case_and_the_list_has_a_limit() {
        let agent = |title: &str| json!({ "title": title, "description": "Does it." });
        let twice = test_read(&json!([agent("Migrations"), agent("migrations ")])).unwrap_err();
        assert!(twice.contains("already"), "{twice}");
        let most: Vec<Value> = (0..MOST_AGENTS)
            .map(|n| agent(&format!("Agent {n}")))
            .collect();
        assert_eq!(
            test_read(&Value::Array(most.clone())).unwrap().len(),
            MOST_AGENTS
        );
        let mut over = most;
        over.push(agent("One more"));
        assert!(test_read(&Value::Array(over))
            .unwrap_err()
            .contains("at most"));
    }

    #[test]
    fn a_shipped_agent_the_user_changed_stands_in_its_place() {
        let changed = |shipped: &str, title: &str| json!({ "shipped": shipped, "title": title, "description": "Mine." });
        let kept = test_one(changed("Reviewer", "Code reviewer")).unwrap();
        assert_eq!(kept[0].shipped.as_deref(), Some("Reviewer"));
        assert_eq!(
            serde_json::to_value(&kept[0]).unwrap()["shipped"],
            json!("Reviewer")
        );
        assert!(test_one(changed("Reviewer", "reviewer")).is_ok());
        assert!(test_one(changed("Reviewer", "Tester"))
            .unwrap_err()
            .contains("Chord ships"));
        assert!(test_one(changed("Planner", "Planner"))
            .unwrap_err()
            .contains("not an agent Chord ships"));
        let twice = test_read(&json!([
            changed("Reviewer", "Reviewer"),
            changed("Reviewer", "Second look")
        ]))
        .unwrap_err();
        assert!(twice.contains("changed once"), "{twice}");
        // The shipped agents changed are not counted among the user's own.
        let mut list: Vec<Value> = (0..MOST_AGENTS)
            .map(|n| json!({ "title": format!("Agent {n}"), "description": "Does it." }))
            .collect();
        list.extend(SHIPPED_TITLES.iter().map(|title| changed(title, title)));
        assert_eq!(
            test_read(&Value::Array(list.clone())).unwrap().len(),
            MOST_AGENTS + SHIPPED_TITLES.len()
        );
        let (kept, aside) = test_read_lenient(&list);
        assert_eq!((kept.len(), aside.len()), (list.len(), 0));
        list.push(json!({ "title": "One more", "description": "Does it." }));
        assert!(test_read(&Value::Array(list.clone()))
            .unwrap_err()
            .contains("at most"));
        let (_, aside) = test_read_lenient(&list);
        assert_eq!(aside[0].title, "One more");
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn claude_codes_agents_are_read_from_the_account_and_the_project() {
        let home = crate::scratch::Scratch::new("agents-home");
        let project = crate::scratch::Scratch::new("agents-project");
        let claude = home.join(".claude");
        write(
            &claude.join("agents").join("reviewer.md"),
            "---\nname: code-reviewer\ndescription: \"Reviews code.\\nUse after a change.\"\ntools: Read, Grep, Glob\nmodel: opus\n---\n\nYou review code.\n",
        );
        write(
            &claude.join("agents").join("builder.md"),
            "---\nname: builder\ndescription: >\n  Builds things\n  end to end.\ntools:\n  - Read\n  - Edit\nmodel: inherit\ncolor: blue\n---\nYou build.\n",
        );
        write(&claude.join("agents").join("notes.txt"), "not an agent");
        write(
            &claude.join("agents").join("bare.md"),
            "No frontmatter here.\n",
        );
        write(
            &claude.join("agents").join("nameless.md"),
            "---\ndescription: Has no name.\n---\nBody.\n",
        );
        write(
            &project.join(".claude").join("agents").join("migrations.md"),
            "---\nname: migrations\ndescription: Checks migrations for locks.\n---\nYou read migrations.\n",
        );
        let agents = installed(&home, &project, &claude, &home.join(".codex"));
        let names: Vec<(&str, Source)> = agents
            .iter()
            .map(|agent| (agent.name.as_str(), agent.source))
            .collect();
        assert_eq!(
            names,
            [
                ("builder", Source::Claude),
                ("code-reviewer", Source::Claude),
                ("migrations", Source::Project),
            ]
        );
        let reviewer = &agents[1];
        assert_eq!(reviewer.description, "Reviews code.\nUse after a change.");
        assert_eq!(reviewer.model.as_deref(), Some("opus"));
        assert_eq!(reviewer.effort, None);
        assert!(reviewer.reads_only);
        assert_eq!(reviewer.text, "You review code.");
        assert_eq!(reviewer.path, claude.join("agents").join("reviewer.md"));
        let builder = &agents[0];
        assert_eq!(builder.description, "Builds things end to end.");
        assert_eq!(builder.model, None);
        assert!(!builder.reads_only);
        assert!(
            !agents[2].reads_only,
            "an agent with every tool changes files"
        );
        assert_eq!(
            serde_json::to_value(&agents[2]).unwrap()["source"],
            json!("project")
        );
    }

    #[test]
    fn an_agent_reads_only_when_each_tool_it_names_only_reads() {
        let home = crate::scratch::Scratch::new("agents-tools-home");
        let claude = home.join(".claude");
        let reads = |tools: &str| {
            let file = format!("---\nname: one\ndescription: Does it.\n{tools}---\nBody.\n");
            write(&claude.join("agents").join("one.md"), &file);
            installed(&home, &home.join("project"), &claude, &home.join("none"))[0].reads_only
        };
        assert!(reads("tools: Read, Grep, Glob, WebFetch, WebSearch\n"));
        assert!(reads("tools:\n  - Read(src/**)\n  - LS\n"));
        assert!(!reads("tools: Read, Bash\n"));
        assert!(!reads("tools: Read, mcp__github__create_issue\n"));
        assert!(!reads("tools: Read, Task\n"));
        assert!(!reads("tools: Read, Edit\n"));
        assert!(!reads("tools: \"\"\n"));
        assert!(!reads(""));
    }

    #[test]
    fn the_installed_agents_of_a_place_are_bounded_and_unique_by_name() {
        let home = crate::scratch::Scratch::new("agents-bounds-home");
        let claude = home.join(".claude");
        let place = claude.join("agents");
        let agent = |name: &str, body: &str| {
            format!("---\nname: {name}\ndescription: Does it.\n---\n{body}\n")
        };
        for n in 0..=MOST_INSTALLED {
            write(
                &place.join(format!("agent-{n:03}.md")),
                &agent(&format!("agent-{n:03}"), "First."),
            );
        }
        // Read after agent-000.md by path, so the first of the name stands.
        write(&place.join("agent-000x.md"), &agent("Agent-000", "Copy."));
        write(
            &place.join("aaa-large.md"),
            &agent("large", &"x".repeat(LARGEST_FILE as usize)),
        );
        let agents = installed(&home, &home.join("project"), &claude, &home.join("none"));
        assert_eq!(agents.len(), MOST_INSTALLED);
        assert_eq!(agents[0].name, "agent-000");
        assert_eq!(agents[0].text, "First.");
        assert_eq!(
            agents[MOST_INSTALLED - 1].name,
            format!("agent-{:03}", MOST_INSTALLED - 1)
        );
        assert!(agents.iter().all(|agent| agent.name != "large"));
    }

    #[test]
    fn an_installed_agent_whose_name_will_not_do_is_left_out() {
        let home = crate::scratch::Scratch::new("agents-names-home");
        let claude = home.join(".claude");
        let codex = home.join(".codex");
        let agent = |name: &str| format!("---\nname: {name}\ndescription: Does it.\n---\nBody.\n");
        write(&claude.join("agents").join("plain.md"), &agent("plain"));
        write(
            &claude.join("agents").join("bidi.md"),
            &agent("Revie\u{202e}wer"),
        );
        write(
            &claude.join("agents").join("zero.md"),
            &agent("Revie\u{200b}wer"),
        );
        write(
            &claude.join("agents").join("long.md"),
            &agent(&"x".repeat(LONGEST_TITLE + 1)),
        );
        write(
            &codex.join("config.toml"),
            &format!(
                "[agents.explorer]\ndescription = \"Reads.\"\n\n[agents.\"Revie\\u202Ewer\"]\ndescription = \"Reads.\"\n\n[agents.{}]\ndescription = \"Reads.\"\n",
                "y".repeat(LONGEST_TITLE + 1)
            ),
        );
        let names: Vec<String> = installed(&home, &home.join("project"), &claude, &codex)
            .into_iter()
            .map(|agent| agent.name)
            .collect();
        assert_eq!(names, ["plain", "explorer"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_project_agent_that_links_out_of_the_project_is_left_out() {
        use std::os::unix::fs::symlink;
        let home = crate::scratch::Scratch::new("agents-links-home");
        let project = home.join("project");
        let place = project.join(".claude").join("agents");
        let agent = |name: &str| format!("---\nname: {name}\ndescription: Does it.\n---\nBody.\n");
        write(&home.join("outside.md"), &agent("outside"));
        write(&project.join("docs").join("inside.md"), &agent("inside"));
        write(&place.join("plain.md"), &agent("plain"));
        symlink(home.join("outside.md"), place.join("outside.md")).unwrap();
        symlink(
            project.join("docs").join("inside.md"),
            place.join("inside.md"),
        )
        .unwrap();
        let claude = home.join(".claude");
        fs::create_dir_all(claude.join("agents")).unwrap();
        symlink(
            home.join("outside.md"),
            claude.join("agents").join("mine.md"),
        )
        .unwrap();
        let names: Vec<(String, Source)> = installed(&home, &project, &claude, &home.join("none"))
            .into_iter()
            .map(|agent| (agent.name, agent.source))
            .collect();
        assert_eq!(
            names,
            [
                ("outside".to_string(), Source::Claude),
                ("inside".to_string(), Source::Project),
                ("plain".to_string(), Source::Project),
            ]
        );
    }

    #[test]
    fn codexs_roles_are_read_from_its_configuration_and_each_roles_file() {
        let home = crate::scratch::Scratch::new("agents-codex-home");
        let codex = home.join(".codex");
        write(
            &codex.join("config.toml"),
            "model = \"gpt-5.5\"\n\n[agents]\nmax_threads = 4\n\n[agents.explorer]\ndescription = \"Reads the code base.\"\nconfig_file = \"agents/explorer.toml\"\nnickname_candidates = [\"Scout\"]\n\n[agents.fixer]\ndescription = \"Fixes failing tests.\"\nconfig_file = \"agents/missing.toml\"\n\n[agents.empty]\n",
        );
        write(
            &codex.join("agents").join("explorer.toml"),
            "model = \"gpt-5.5-mini\"\nmodel_reasoning_effort = \"low\"\nsandbox_mode = \"read-only\"\ndeveloper_instructions = \"\"\"\nYou explore; you change nothing.\n\"\"\"\n",
        );
        let agents = installed(&home, &home.join("project"), &home.join(".claude"), &codex);
        assert_eq!(agents.len(), 2);
        let explorer = &agents[0];
        assert_eq!(explorer.name, "explorer");
        assert_eq!(explorer.source, Source::Codex);
        assert_eq!(explorer.description, "Reads the code base.");
        assert_eq!(explorer.model.as_deref(), Some("gpt-5.5-mini"));
        assert_eq!(explorer.effort.as_deref(), Some("low"));
        assert!(explorer.reads_only);
        assert_eq!(explorer.text, "You explore; you change nothing.");
        assert_eq!(explorer.path, codex.join("agents").join("explorer.toml"));
        let fixer = &agents[1];
        assert_eq!(fixer.name, "fixer");
        assert_eq!(fixer.text, "");
        assert!(!fixer.reads_only);
        assert_eq!(fixer.path, codex.join("config.toml"));
        assert!(installed(&home, &home, &home.join("none"), &home.join("none")).is_empty());
    }

    #[test]
    fn frontmatter_reads_the_yaml_an_agent_uses() {
        let (fields, body) = frontmatter(
            "---\nname: 'it''s'\ntools: [Read, \"Grep\"]\nnote: plain # a comment\ntext: |\n  one\n    two\n\n  three\nempty:\n---\nBody\n",
        )
        .unwrap();
        assert_eq!(body, "Body\n");
        let get = |key: &str| fields.iter().find(|(name, _)| name == key).map(|(_, f)| f);
        assert_eq!(get("name"), Some(&Field::Text("it's".into())));
        assert_eq!(
            get("tools"),
            Some(&Field::List(vec!["Read".into(), "Grep".into()]))
        );
        assert_eq!(get("note"), Some(&Field::Text("plain".into())));
        assert_eq!(
            get("text"),
            Some(&Field::Text("one\n  two\n\nthree".into()))
        );
        assert_eq!(get("empty"), None);
        let (fields, _) = frontmatter("---\nname: [broken\nmodel: {a: b}\n---\n").unwrap();
        assert!(fields.is_empty(), "an open flow value is no value");
        assert!(frontmatter("---\nname: open\n").is_none());
        assert!(frontmatter("name: none\n").is_none());
    }

    #[test]
    fn antigravity_s_agents_are_read_up_to_the_repository_s_root_nearest_first() {
        let home = crate::scratch::Scratch::new("agents-antigravity-up");
        let gemini = home.join("made-up-gemini");
        let outside = home.join("outside");
        let root = outside.join("repo");
        let project = root.join("app").join("web");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let agent = |name: &str, said: &str| {
            format!("---\nname: {name}\ndescription: {said}\nmodel: {said}\n---\n")
        };
        write(
            &outside.join(".agents").join("agents").join("above.md"),
            &agent("Above", "above-the-repository"),
        );
        write(
            &root.join(".agents").join("agents").join("shared.md"),
            &agent("Shared", "root-max"),
        );
        write(
            &root.join(".agents").join("agents").join("rooted.md"),
            &agent("Rooted", "root"),
        );
        write(
            &root
                .join("app")
                .join("_agents")
                .join("agents")
                .join("shared.md"),
            &agent("shared", "app"),
        );
        write(
            &project.join(".agent").join("agents").join("near.md"),
            &agent("Near", "near-low"),
        );
        let agents = ANTIGRAVITY_AGENTS.installed(&home, &project, &gemini);
        let read: Vec<(&str, Option<&str>, Option<&str>)> = agents
            .iter()
            .map(|agent| {
                (
                    agent.name.as_str(),
                    agent.model.as_deref(),
                    agent.effort.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("Near", Some("near"), Some("low")),
                ("Rooted", Some("root"), None),
                ("shared", Some("app"), None),
            ]
        );

        // Outside any repository, the project's own folder alone is read.
        std::fs::remove_dir_all(root.join(".git")).unwrap();
        let names: Vec<String> = ANTIGRAVITY_AGENTS
            .installed(&home, &project, &gemini)
            .into_iter()
            .map(|agent| agent.name)
            .collect();
        assert_eq!(names, ["Near"]);
    }

    #[test]
    fn antigravity_s_agents_are_read_from_the_project_then_its_own_folder() {
        let home = crate::scratch::Scratch::new("agents-antigravity");
        let gemini = home.join("made-up-gemini");
        let project = home.join("project");
        let own = gemini.join("config").join("agents");
        write(
            &own.join("reviewer.md"),
            "---\nname: Reviewer\ndescription: Reviews at home.\nmodel: gemini-4-neon-high\ntools: [read_file, grep_search]\n---\nYou review.\n",
        );
        write(
            &own.join("planner").join("agent.md"),
            "---\ndescription: Plans.\ntools: read_file, run_command\n---\nYou plan.\n",
        );
        write(&own.join("broken.md"), "no frontmatter at all");
        write(&own.join("empty.md"), "---\nname: empty\n---\n");
        write(
            &own.join("notes.txt"),
            "---\nname: notes\ndescription: Not an agent.\n---\n",
        );
        write(
            &project.join(".agents").join("agents").join("reviewer.md"),
            "---\nname: reviewer\ndescription: Reviews here.\n---\nYou review the project.\n",
        );
        write(
            &project.join("_agent").join("agents").join("tester.md"),
            "---\nname: Tester\ndescription: Tests.\nmodel: inherit\n---\n",
        );
        let agents = ANTIGRAVITY_AGENTS.installed(&home, &project, &gemini);
        let names: Vec<&str> = agents.iter().map(|agent| agent.name.as_str()).collect();
        assert_eq!(names, ["planner", "reviewer", "Tester"]);
        assert!(agents
            .iter()
            .all(|agent| agent.source == Source::Antigravity));
        let reviewer = &agents[1];
        assert_eq!(
            reviewer.description, "Reviews here.",
            "the project's stands"
        );
        assert_eq!(reviewer.text, "You review the project.");
        assert!(!reviewer.reads_only);
        let planner = &agents[0];
        assert_eq!(planner.text, "You plan.");
        assert!(!planner.reads_only, "a command may change files");
        assert!(planner
            .path
            .ends_with(Path::new("planner").join("agent.md")));
        assert_eq!(agents[2].model, None);
        assert_eq!(agents[2].text, "");

        std::fs::remove_dir_all(project.join(".agents")).unwrap();
        let home_reviewer = ANTIGRAVITY_AGENTS
            .installed(&home, &project, &gemini)
            .into_iter()
            .find(|agent| agent.name == "Reviewer")
            .unwrap();
        assert!(home_reviewer.reads_only);
        assert_eq!(home_reviewer.model.as_deref(), Some("gemini-4-neon"));
        assert_eq!(home_reviewer.effort.as_deref(), Some("high"));
        assert!(ANTIGRAVITY_AGENTS
            .installed(&home, &home.join("none"), &home.join("none"))
            .is_empty());
    }
}
