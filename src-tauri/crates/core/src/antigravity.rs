//! Antigravity CLI, run full-screen in a terminal as `agy`, or as a
//! conversation in Chord as `agy acp`, which [`crate::antigravity_acp`]
//! describes.
//!
//! It mints a fresh conversation's id itself, and resumes one with
//! `--conversation <id>`. The model goes with `--model`, the mode with
//! `--mode`, or with the session's own settings for Default, and the first
//! prompt with `--prompt-interactive`, the long form of `-i`, which runs it
//! and stays in the TUI. Each value is joined to its flag, so one that
//! begins with a dash is never read as a flag of its own.
//!
//! A start that names a reasoning effort `agy` takes (`low`, `medium`,
//! `high`, `xhigh` or `max`) passes it as `--effort`, joined to its flag as
//! the model is, on a start and on a resume. Any other value is left out, so
//! a session given none runs at the effort its model and the user's settings
//! give it. A resume gives the effort the window kept for the conversation,
//! which sets back one the user changed inside the terminal with `/effort`.
//!
//! Chord installs its hooks and its tool server into the user's own
//! configuration and reads the records it keeps, so its capabilities are
//! those [`ANTIGRAVITY_HARNESS`] says.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::adapter::{
    name_session, prepare, program, said_mode, Caps, Description, Harness, LaunchCtx, Own,
    PermissionMode, SendNow, Start, StartCtx, Surface, TerminalCtx, Watch, WatchCtx,
};
use crate::antigravity_install::{ANTIGRAVITY_INSTALLER, START_VAR};
use crate::env::find_on_path;

/// The folder under the home where Antigravity CLI keeps its settings, its
/// login's state, its records and the configuration it shares with the
/// Antigravity app. No variable moves it; only the home does.
pub const ANTIGRAVITY_DIR: &str = ".gemini";

/// The file under its folder where Antigravity CLI keeps a Google login
/// it cannot keep in the keychain, as under a home that is not the user's,
/// where the login keychain is not found.
pub const ANTIGRAVITY_TOKEN: &str = "antigravity-cli/antigravity-oauth-token";

/// Its directory variable: `HOME` on macOS, where an account is a home of
/// its own, as [`ANTIGRAVITY_HARNESS`] says, and none elsewhere.
const ANTIGRAVITY_DIR_VAR: &str = if cfg!(target_os = "macos") {
    crate::adapter::HOME_VAR
} else {
    ""
};

/// Why a conversation under an account's home is not started where that
/// home has no login: `agy acp` would ask for one with no terminal to ask in.
pub const ANTIGRAVITY_SIGNED_OUT: &str = "Antigravity CLI is not signed in under this account's home. Run HOME={home} agy in a terminal to sign in, then start the session again.";

/// Why a session that follows a workflow does not start on Antigravity CLI
/// where its configuration does not name Chord's tool server: `agy` takes
/// a server only from its configuration, never from its command line. On
/// Windows Chord writes none, so it never does there.
#[cfg(not(windows))]
pub const ANTIGRAVITY_NO_TOOLS: &str = "Antigravity CLI reaches Chord's tools only through its own configuration, which does not name them yet, so this session cannot follow a workflow. Set Antigravity CLI up in the settings' Agents tab, or choose another agent for the workflow.";
#[cfg(windows)]
pub const ANTIGRAVITY_NO_TOOLS: &str = "Chord's tools are not yet available to Antigravity CLI on Windows, so this session cannot follow a workflow. Choose another agent for the workflow.";

/// What a conversation of Antigravity CLI started without Chord's tools is
/// told: its configuration does not name Chord's tool server, which it
/// reaches only through there.
#[cfg(not(windows))]
pub const ANTIGRAVITY_TOOLLESS: &str = "This session runs without Chord's tools: Antigravity CLI reaches them only through its own configuration, which does not name them here. Set Antigravity CLI up in the settings' Agents tab to give its sessions Chord's tools.";
#[cfg(windows)]
pub const ANTIGRAVITY_TOOLLESS: &str = "This session runs without Chord's tools, which are not yet available to Antigravity CLI on Windows.";

/// Why a conversation of Antigravity CLI is not started in a team's run:
/// the run's holds are kept by its hooks, which leave a conversation be,
/// so a push it runs in Auto, which it does not ask about, would go past
/// the run's gate.
pub const ANTIGRAVITY_NO_RUNS: &str = "Antigravity CLI cannot take part in a team as a conversation: a push it runs in Auto would go past the team's gate, which it keeps only in a terminal. Start it in a terminal for the team, which needs Antigravity CLI 1.5.24 or later, or its tool permission on strict, and never always-proceed, or choose another agent.";

/// Why a session that follows a workflow does not start in a terminal under
/// `toolPermission` `always-proceed`: a team's gate holds a push by a hook
/// that asks first, and `agy` is not known to ask for it under that setting.
pub const ANTIGRAVITY_HOLD_TOO_OLD: &str = "This Antigravity CLI is older than 1.5.24, and a team's hold on a push is not known to ask first in its modes other than strict, so this session cannot follow a workflow. Update Antigravity CLI, set its tool permission to strict, or choose another agent for the workflow.";

/// Why a session that follows a workflow does not start in a terminal under
/// `toolPermission` `always-proceed`: a team's gate holds a push by a hook
/// that asks first, and `agy` is not known to ask for it under that setting.
pub const ANTIGRAVITY_ALWAYS_PROCEEDS: &str = "Antigravity CLI is set to always-proceed, under which a team's hold on a push is not known to ask first, so this session cannot follow a workflow. Set its tool permission to request-review or strict, or choose another agent for the workflow.";

/// The mode that never edits the project, which reading only is held by.
pub const READS_ONLY_MODE: &str = "plan";

/// The efforts `agy --help` lists for `--effort`.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// The first Antigravity CLI that Chord has reason to take a hook's
/// `force_ask` to hold in a mode that is not `strict`: its changelog for
/// 1.5.24 fixes non-strict modes bypassing `force_ask` hooks. Nothing shows
/// the hold asking in those modes on an older one.
pub const ANTIGRAVITY_HOLDS_FROM: (u64, u64, u64) = (1, 5, 24);

/// Antigravity CLI's modes, in the order its Shift+Tab goes through them.
///
/// - Default asks before each edit and each command.
/// - Accept edits makes edits in the workspace without asking and still
///   asks before a command, as Claude Code's Accept edits does, so the two
///   stand on one step.
/// - Auto edits without asking and runs commands in the system's sandbox
///   without asking. A review judges a command that goes beyond the
///   sandbox: one that can be undone runs, one that cannot asks. That
///   review answering what would otherwise ask stands it with Claude
///   Code's Auto and Codex's Auto review. Business and enterprise accounts
///   have no Auto: a session started in it there runs in Default.
/// - Plan reads and plans without editing the project.
///
/// Skipping permissions is not among them: it is reached only by a flag of
/// its own, which Chord never gives, and no key in the TUI turns it on.
///
/// `agy` given no mode begins in the user's own `agentMode` setting, which
/// is Auto where Auto is available unless the user chose another. Default
/// has no value of `--mode`, which warns of the unknown value and goes on
/// in that same setting. So Chord names a mode on every start, and Default
/// through the session's own settings, as `agentMode` `""`, the value the
/// setting holds for it.
///
/// These standings hold for the user's `toolPermission` setting left as it
/// comes, `request-review`. The setting moves what each mode does, so
/// [`modes_for`] gives the modes as they stand under the user's own.
pub(crate) const ANTIGRAVITY_MODES: &[PermissionMode] = &[
    PermissionMode {
        asks_first: true,
        id: Cow::Borrowed("default"),
        label: Cow::Borrowed("Default"),
        standing: 1,
        startable: true,
        kept: true,
        description: Some(Cow::Borrowed("Asks before edits and commands")),
        stored_as: None,
    },
    said_mode(
        "accept-edits",
        "Accept edits",
        2,
        true,
        true,
        "Edits files, asks before commands",
    ),
    said_mode(
        "auto",
        "Auto",
        4,
        true,
        true,
        "Works in a sandbox, a review checks the rest",
    ),
    PLAN,
];

/// Plan, the same whatever the user's tool permission.
const PLAN: PermissionMode = said_mode(
    "plan",
    "Plan",
    0,
    true,
    false,
    "Reads and plans, changes nothing",
);

/// The user's `toolPermission` setting of Antigravity CLI, which decides
/// what each of its modes asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolPermission {
    /// Every call asks, Auto and Accept edits included.
    Strict,
    /// Nothing asks in any mode that can run commands. The three modes
    /// stand one step below the top of the scale, which a mode a session
    /// keeps never reaches.
    AlwaysProceed,
    /// A command that runs in the sandbox goes unasked, and an edit asks as
    /// its mode says, so Accept edits asks for nothing it can run inside the
    /// sandbox. The standings are those of a machine that has a sandbox;
    /// what the setting does without one is not known here.
    ProceedInSandbox,
    /// The setting as `agy` ships it, which [`ANTIGRAVITY_MODES`] describes.
    #[default]
    RequestReview,
}

/// How long `agy --version` has to answer when a start does not say.
const VERSION_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// What a start gives Antigravity CLI alone.
#[derive(Debug)]
pub struct AntigravityStart {
    /// A terminal session's file of what its `SessionStart` hook prints,
    /// which gives the model a workflow's instructions with the first
    /// prompt of a new conversation.
    pub start_file: Option<PathBuf>,
    /// Whether the user's own settings trust the session's folder or the
    /// project it is a worktree of, so the session is given that trust.
    /// A start in the chats folder is given it there too, though only a
    /// terminal's launch reads it.
    pub trusted: bool,
    /// The `toolPermission` of the settings the session runs on: the
    /// account's, under its home, where it runs under one.
    pub permission: ToolPermission,
    /// The user's home, which a session under an account's home names to
    /// Chord's daemon and gives back to the commands its agent runs, as
    /// [`crate::account_home`] says. None where the start had no home.
    pub home: Option<PathBuf>,
    /// How long `agy --version` has to answer where a start asks it the
    /// version. A version not given in time is taken as unknown.
    pub version_within: std::time::Duration,
    /// The user's own agent the session runs as, by the name `agy` takes
    /// with `--agent`. None for its default agent.
    pub agent: Option<String>,
}

impl Default for AntigravityStart {
    fn default() -> Self {
        Self {
            start_file: None,
            trusted: false,
            permission: ToolPermission::default(),
            home: None,
            version_within: VERSION_WITHIN,
            agent: None,
        }
    }
}

static NO_ANTIGRAVITY_START: AntigravityStart = AntigravityStart {
    start_file: None,
    trusted: false,
    permission: ToolPermission::RequestReview,
    home: None,
    version_within: VERSION_WITHIN,
    agent: None,
};

impl AntigravityStart {
    /// Antigravity CLI's, or none where the start gave it nothing.
    pub fn of(start: &Start) -> &AntigravityStart {
        start.get().unwrap_or(&NO_ANTIGRAVITY_START)
    }
}

impl Own for AntigravityStart {}

/// Default, Accept edits and Auto at one standing each, and Plan.
const fn flat_modes(
    default: u8,
    accept_edits: u8,
    auto: u8,
    description: &'static str,
) -> [PermissionMode; 4] {
    [
        PermissionMode {
            asks_first: true,
            description: Some(Cow::Borrowed(description)),
            id: Cow::Borrowed("default"),
            label: Cow::Borrowed("Default"),
            standing: default,
            startable: true,
            kept: true,
            stored_as: None,
        },
        PermissionMode {
            description: Some(Cow::Borrowed(description)),
            id: Cow::Borrowed("accept-edits"),
            label: Cow::Borrowed("Accept edits"),
            standing: accept_edits,
            startable: true,
            kept: true,
            asks_first: false,
            stored_as: None,
        },
        PermissionMode {
            description: Some(Cow::Borrowed(description)),
            id: Cow::Borrowed("auto"),
            label: Cow::Borrowed("Auto"),
            standing: auto,
            startable: true,
            kept: true,
            asks_first: false,
            stored_as: None,
        },
        PLAN,
    ]
}

static STRICT_MODES: [PermissionMode; 4] = flat_modes(
    1,
    1,
    1,
    "Your tool permission is strict, so every call asks in this mode.",
);
static ALWAYS_PROCEED_MODES: [PermissionMode; 4] = flat_modes(
    4,
    4,
    4,
    "Your tool permission is always-proceed, so nothing asks in this mode.",
);
static PROCEED_IN_SANDBOX_MODES: [PermissionMode; 4] = flat_modes(
    1,
    3,
    4,
    "Your tool permission is proceed-in-sandbox, so a command that runs in the sandbox goes unasked and an edit asks as this mode says.",
);

/// Antigravity CLI's modes as they stand under `permission`.
pub fn modes_for(permission: ToolPermission) -> &'static [PermissionMode] {
    match permission {
        ToolPermission::Strict => &STRICT_MODES,
        ToolPermission::AlwaysProceed => &ALWAYS_PROCEED_MODES,
        ToolPermission::ProceedInSandbox => &PROCEED_IN_SANDBOX_MODES,
        ToolPermission::RequestReview => ANTIGRAVITY_MODES,
    }
}

/// What Antigravity CLI is and what Chord can do with it.
///
/// No variable of its own moves its folder; only `HOME` does. Its login is
/// one keychain item with a fixed name under the user's home. Under another
/// home the login keychain is not found, and a sign-in there keeps its
/// token in a file under that home's folder, [`ANTIGRAVITY_TOKEN`], leaving
/// the user's own login as it was. So on macOS its directory variable is
/// `HOME`: an account's directory for it is a home of its own, signed in
/// once with `HOME=<dir> agy` in a terminal, and a session under the account
/// runs under that home, with the user's home given back to the commands
/// its agent runs as [`crate::account_home`] says. Elsewhere, where no run
/// has shown where a second login goes, its directory variable is empty and
/// a session runs on the user's own login whatever the account.
///
/// Of the capabilities, `mints_own_id`, `resumable`, `integrated`, `acp`,
/// `titles`, `turn_models`, `commands`, `compacts_when_asked`,
/// `lists_models`, `goes_on_from_notes`, `carries` and `heard` are true, `heard` only off Windows, where Chord installs no
/// hooks for it, as [`crate::antigravity_install`] says, and `send_now`
/// steers. Every other is false, or the side [`Caps::NONE`] takes:
///
/// - It mints a fresh conversation's id. Chord's `SessionStart` hook tells
///   it with the first prompt, and the terminal's watch hands it to the
///   row, as [`crate::antigravity_pty`] says. A session is resumed with
///   `--conversation <id>`, and its row is kept across a restart once it
///   has an id. A row whose session was never prompted has none. A past
///   conversation from its records, whose id the index gives, is resumed
///   the same way.
/// - `turn_source` is hooks: the hooks Chord installs, as
///   [`crate::antigravity_install`] sets out, hear a turn begin and end,
///   and the terminal's own messages a permission and a cancelled turn. So
///   `heard` is true.
/// - It runs as a conversation, `agy acp` driven over ACP as
///   [`crate::antigravity_acp::ANTIGRAVITY`] says, on every platform: a
///   conversation needs none of the hooks, and without the tool server's
///   entry, which Windows does not get, it runs without Chord's tools and
///   says so. Its id comes with `session/new`. A conversation says its
///   mode, model and effort, asks permissions and questions, takes images,
///   gives usage and context and a title of its own, and takes a message
///   while a turn runs into that turn. It lists its slash commands once
///   ready and runs one sent as a prompt that begins with it, as ACP has
///   it, so `commands` is true. It lists its models in its config options
///   and they go by the names given there, so `lists_models` is true.
/// - A conversation forks at its end with ACP's `session/fork`, which
///   names no point within it, so `forks` is true and `forks_at_message`
///   false. Its terminal forks with its own `/fork` command.
/// - A conversation cannot go back, so `goes_back` is false. Chord asks it
///   to compact by sending its own `/compact` command alone between turns,
///   once the conversation has a turn to compact, so `compacts_when_asked`
///   is true. It takes no words with it, and no figure to compact at from
///   Chord, so `compacts_at_figure` is false. A
///   question it asks is answered through the question alone, so a message
///   sent meanwhile does not settle it and `message_closes_questions` is
///   false.
/// - Its records are read: the past conversations of a project and their
///   titles from its index, each conversation's history, with the model
///   each turn ran on, from its readable record, and the account's usage
///   limits from its `/usage` command. The readable record also says how
///   large the context was and when it rested, so a cold and large
///   conversation goes on from its notes and `goes_on_from_notes` is true.
/// - A conversation is carried to another machine and placed there, as
///   [`crate::antigravity_carry`] says, where it goes on in the folder it
///   is bound to, so `carries` is true.
/// - Its agents are read, as [`crate::antigravity_agents::ANTIGRAVITY_AGENTS`] says:
///   those of the project's `.agents/agents`, then its own under
///   `config/agents` in its folder, for the user to pick one for a session.
/// - In a terminal no mode, usage per turn or subagent is read of it,
///   since its hooks and its records say none of them.
/// - It names the terminal by its state, which is no name the user gave, so
///   `title_from_terminal` is false.
/// - Its models are listed by a conversation when it is ready, and by
///   `agy models` where none has, so a start names one only where the
///   caller gives it, and the user's own default runs otherwise.
/// - A resumed session is given a workflow's instructions again with its
///   first prompt, so `forgets_instructions` is false.
/// - Its terminal draws no bullet Chord knows, is hung up on rather than
///   pressed to quit, and no lifetime of its prompt cache is known, so it
///   is never taken for cold.
pub const ANTIGRAVITY_HARNESS: Description = Description {
    id: Cow::Borrowed("antigravity"),
    product: Cow::Borrowed("Antigravity CLI"),
    name: Cow::Borrowed("Antigravity"),
    binary: Cow::Borrowed("agy"),
    dir_var: Cow::Borrowed(ANTIGRAVITY_DIR_VAR),
    default_dir: Cow::Borrowed(ANTIGRAVITY_DIR),
    setup: crate::adapter::Setup {
        command: if cfg!(target_os = "macos") {
            Some(Cow::Borrowed("brew install --cask antigravity-cli"))
        } else {
            None
        },
        link: Cow::Borrowed("https://antigravity.google/docs/install?tab=cli"),
        // The oldest version its terminal sessions, records, limits and
        // protocol driver were verified on.
        oldest: Some((1, 5, 20)),
    },
    sign_in: crate::adapter::SignIn {
        terminal: Cow::Borrowed("agy"),
        browser: Cow::Borrowed(&[]),
        status: Cow::Borrowed(&[]),
        one_at_a_time: false,
        hint: Cow::Borrowed("{product} is not signed in. Run {binary} in a terminal to sign in."),
        no_plan: Cow::Borrowed("This account has no plan limits to show. A login with an API key or a cloud provider has none. Run {binary} in a terminal to sign in."),
        page: Cow::Borrowed("a Google sign-in page"),
        setup_command: Cow::Borrowed("agy"),
        setup_hint: Cow::Borrowed("Run it once in a terminal and sign in."),
    },
    models: Cow::Borrowed(&[]),
    efforts: Cow::Borrowed(&[]),
    model_list_complete: false,
    model_prefix: Cow::Borrowed(""),
    judge_models: Cow::Borrowed(&[]),
    profiles: crate::adapter::ProfileWords::NONE,
    agent_alias: false,
    goal_check: Cow::Borrowed(""),
    goal_met_checked: false,
    reads_only: crate::adapter::ReadsOnlyHold::Mode {
        mode: Cow::Borrowed(READS_ONLY_MODE),
    },
    caps: Caps {
        mints_own_id: true,
        resumable: true,
        integrated: true,
        acp: true,
        titles: true,
        turn_models: true,
        commands: true,
        compacts_when_asked: true,
        lists_models: true,
        goes_on_from_notes: true,
        forks: true,
        fork_command: Some("/fork"),
        send_now: SendNow::Steers,
        heard: !cfg!(windows),
        terminal_effort: true,
        goals: Some(crate::goals::GoalEngine::Chord),
        carries: true,
        ..Caps::NONE
    },
    modes: Cow::Borrowed(ANTIGRAVITY_MODES),
};

pub struct Antigravity;

/// The session's own settings, given as one `--settings`, which `agy` lays
/// over the user's settings file for this session alone and never saves:
///
/// - `trustedWorkspaces` holds the session's folder by its resolved path
///   where the user already trusts it or the project it is a worktree of,
///   as [`user_trusts`] says, so a fresh worktree of a trusted project
///   opens without a question. Elsewhere it is not given, and `agy` asks in
///   the terminal before it runs the folder's own hooks and servers, which
///   it loads only once the folder is trusted.
/// - `notifications` makes it write an OSC 9 message to the terminal when
///   it waits on a permission and when it is ready for input, which no
///   hook of its says.
/// - `agentMode` is the empty string for Default, which has no value of
///   `--mode`.
///
/// A list given here replaces the user's own for the session, where an
/// object is merged key by key. So `trustedWorkspaces` holds only this
/// folder, which is the only one the session asks about, and no
/// `permissions` are given: a list of rules there would drop the user's
/// own `allow`, `deny` or `ask` for the session.
///
/// Where `agy` is a script on Windows the line goes through the command
/// interpreter, which reads `%`, `!`, `^`, `&`, `|`, `<` and `>` as its
/// own wherever the quoting leaves them bare, so a folder whose path holds
/// one is not given and is asked about instead.
fn session_settings(ctx: &LaunchCtx, default: bool, through_cmd: bool) -> String {
    let mut settings = serde_json::json!({ "notifications": true });
    if AntigravityStart::of(ctx.start).trusted {
        let folder = dunce::canonicalize(ctx.project).unwrap_or_else(|_| ctx.project.to_path_buf());
        let folder = folder.to_string_lossy();
        if !through_cmd || crate::adapter::safe_through_cmd(&folder.replace('"', "")) {
            settings["trustedWorkspaces"] = serde_json::json!([folder]);
        }
    }
    if default {
        settings["agentMode"] = serde_json::json!("");
    }
    format!("--settings={settings}")
}

/// Where the user's own settings for Antigravity CLI are under the home.
fn user_settings_path(home: &Path) -> PathBuf {
    home.join(ANTIGRAVITY_DIR)
        .join("antigravity-cli")
        .join("settings.json")
}

/// Adds the folder, by its resolved path, to the user's own settings'
/// `trustedWorkspaces`, as `agy`'s own question does when the user trusts
/// it in a terminal. The path goes last in the list, spaced as the entry
/// before it, and every other byte of the file stays as it was. A folder
/// whose path is not valid Unicode, which the file cannot name, a file
/// that is not a JSON object, and one whose list is not a list are errors,
/// and the file is left as it is.
pub fn trust_folder(home: &Path, folder: &Path) -> Result<(), String> {
    const KEY: &str = "trustedWorkspaces";
    let resolved = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let Some(named) = resolved.to_str() else {
        return Err(format!(
            "{} cannot be trusted from Chord, since its path is not valid Unicode, which Antigravity CLI's settings cannot name.",
            folder.display()
        ));
    };
    let path = user_settings_path(home);
    let _state = crate::hook::lock_state();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("could not read {}: {error}", path.display())),
    };
    let left = |why: String| format!("{} was left as it is: {why}", path.display());
    let object = crate::json_text::object(&text).map_err(left)?;
    if crate::json_text::twice(&object, &[KEY]).is_some() {
        return Err(left(format!("it gives {KEY:?} twice")));
    }
    let folder = serde_json::Value::String(named.to_string());
    match crate::json_text::get(&object, &[], KEY) {
        None => {}
        Some(serde_json::Value::Array(listed)) if listed.contains(&folder) => return Ok(()),
        Some(serde_json::Value::Array(_)) => {}
        Some(_) => return Err(left(format!("its {KEY:?} is not a list"))),
    }
    let changed = crate::json_text::push(&object, &[], KEY, &folder).map_err(left)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    crate::hook::write_whole(&path, &changed)
}

/// Whether the user's own settings already trust the folder, or the
/// project the folder is a worktree of: their `trustedWorkspaces` lists it
/// by its resolved path. The file is only read. One that is not there, is
/// not JSON or holds the list in a shape not known here trusts nothing.
pub fn user_trusts(home: &Path, folder: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(user_settings_path(home)) else {
        return false;
    };
    let Ok(settings) =
        serde_json::from_str::<serde_json::Value>(text.strip_prefix('\u{feff}').unwrap_or(&text))
    else {
        return false;
    };
    let Some(listed) = settings
        .get("trustedWorkspaces")
        .and_then(serde_json::Value::as_array)
    else {
        return false;
    };
    let resolve = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut wanted = vec![resolve(folder)];
    if let Some(project) = crate::git::main_worktree(folder) {
        wanted.push(resolve(&project));
    }
    listed
        .iter()
        .filter_map(serde_json::Value::as_str)
        .filter(|listed| !listed.trim().is_empty())
        .any(|listed| wanted.contains(&resolve(Path::new(listed))))
}

/// The user's own `toolPermission`, as their settings file holds it:
/// `request-review` where the file is missing, is not JSON or holds a value
/// not known here. The file is only read.
pub fn user_tool_permission(home: &Path) -> ToolPermission {
    let Ok(text) = std::fs::read_to_string(user_settings_path(home)) else {
        return ToolPermission::RequestReview;
    };
    let Ok(settings) =
        serde_json::from_str::<serde_json::Value>(text.strip_prefix('\u{feff}').unwrap_or(&text))
    else {
        return ToolPermission::RequestReview;
    };
    match settings
        .get("toolPermission")
        .and_then(|value| value.as_str())
    {
        Some("strict") => ToolPermission::Strict,
        Some("always-proceed") => ToolPermission::AlwaysProceed,
        Some("proceed-in-sandbox") => ToolPermission::ProceedInSandbox,
        _ => ToolPermission::RequestReview,
    }
}

/// The mode `agy` starts a conversation in when none is named, by the
/// user's own settings: their `agentMode`, the empty string standing for
/// Default, and Auto where they hold none or there is no settings file,
/// as `agy` itself starts. A value that is not a mode a session starts in,
/// or a file that is not JSON, gives none. The file is only read.
pub fn user_mode(home: &Path) -> Option<&'static str> {
    let text = match std::fs::read_to_string(user_settings_path(home)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some("auto"),
        Err(_) => return None,
    };
    let settings =
        serde_json::from_str::<serde_json::Value>(text.strip_prefix('\u{feff}').unwrap_or(&text))
            .ok()?;
    let mode = match settings.get("agentMode") {
        None | Some(serde_json::Value::Null) => "auto",
        Some(value) => match value.as_str()?.trim() {
            "" => "default",
            mode => mode,
        },
    };
    ANTIGRAVITY_MODES
        .iter()
        .find(|known| known.id == mode && known.startable)
        .map(|known| known.id.as_ref())
}

/// The flags for the mode a session starts in: the session's own settings,
/// and `--mode` for a mode that has a value of it. Default, which is also
/// the mode a start that names none begins in, goes in the settings. Any
/// other mode is refused.
fn mode_flags(ctx: &LaunchCtx, through_cmd: bool) -> Result<Vec<String>, String> {
    match ctx.mode {
        None | Some("default") => Ok(vec![session_settings(ctx, true, through_cmd)]),
        Some(mode) if ANTIGRAVITY_HARNESS.starts_in(mode) => Ok(vec![
            session_settings(ctx, false, through_cmd),
            format!("--mode={mode}"),
        ]),
        Some(mode) => Err(format!("{mode:?} is not a mode Antigravity CLI starts in")),
    }
}

/// The flags a start gives `agy` and `agy acp` alike: `--agent` for a
/// session that runs as one of the user's own agents.
pub fn start_args(start: &Start) -> Vec<String> {
    AntigravityStart::of(start)
        .agent
        .iter()
        .map(|agent| format!("--agent={agent}"))
        .collect()
}

impl Antigravity {
    /// The command for a start or a resume whose own flags are `args`: the
    /// mode, the model and the first prompt follow them.
    fn command(
        &self,
        ctx: &LaunchCtx,
        mut args: Vec<String>,
        prompt: Option<&str>,
    ) -> Result<Surface, String> {
        let binary = self.detect(ctx.env).ok_or_else(|| {
            "agy was not found on your PATH. Install Antigravity CLI, or check that it is on \
             the PATH your login shell sets up."
                .to_string()
        })?;
        let through_cmd = crate::cmd_shim::through_cmd(&binary, ctx.env);
        args.extend(start_args(ctx.start));
        args.extend(mode_flags(ctx, through_cmd)?);
        if let Some(model) = ctx.model {
            args.push(format!("--model={model}"));
        }
        if let Some(effort) = ctx.effort.filter(|effort| EFFORTS.contains(effort)) {
            args.push(format!("--effort={effort}"));
        }
        if let Some(prompt) = prompt {
            args.push(format!("--prompt-interactive={prompt}"));
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();

        let mut command = program(binary, &args, ctx.env)?;
        prepare(&mut command, ctx.project, ctx.env);
        name_session(&mut command, ctx);
        let own = AntigravityStart::of(ctx.start);
        if let Some(file) = &own.start_file {
            command.env(START_VAR, file);
        }
        // An account whose home is the user's own runs as the user's.
        let account = ctx.config_dir.filter(|account| {
            ANTIGRAVITY_HARNESS.moves_home() && own.home.as_deref() != Some(*account)
        });
        if let Some(account) = account {
            let home = own
                .home
                .as_deref()
                .ok_or("there is no home folder to run an account's session from")?;
            for (key, value) in crate::account_home::vars(home, account, ctx.env)? {
                command.env(key, value);
            }
        }
        Ok(Surface::Pty(command))
    }
}

impl Harness for Antigravity {
    fn signed_in(&self, ctx: &crate::adapter::AccountCtx<'_>) -> Option<bool> {
        antigravity_signed_in(ctx.home, ctx.vars, ctx.keychain)
    }

    fn describe(&self) -> &Description {
        &ANTIGRAVITY_HARNESS
    }

    fn describe_at(&self, home: Option<&Path>) -> Description {
        let mut description = self.describe().clone();
        if let Some(home) = home {
            description.modes = modes_for(user_tool_permission(home)).into();
        }
        description
    }

    fn detect(&self, vars: &HashMap<String, String>) -> Option<PathBuf> {
        find_on_path(vars, &self.describe().binary)
    }

    fn installer(&self) -> Option<&dyn crate::installer::Installer> {
        Some(&ANTIGRAVITY_INSTALLER)
    }

    fn models(&self) -> Option<&dyn crate::models::Models> {
        Some(&crate::antigravity_models::AntigravityModels)
    }

    fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
        Some(&crate::antigravity_acp::ANTIGRAVITY_ACP)
    }

    /// Whether the session's folder has the user's trust, as
    /// [`user_trusts`] says, and the tool permission of the settings under
    /// the home it runs under: the account's, where it names one.
    fn start(&self, ctx: &StartCtx) -> Result<Start, String> {
        let runs_under = ctx
            .home
            .map(|home| crate::account::run_home(self.describe(), home, ctx.config_dir));
        if let Some((home, at)) = ctx.home.zip(runs_under.as_deref()) {
            if let Err(error) = crate::antigravity_install::bring_home(home, at, ctx.vars) {
                eprintln!("Antigravity CLI's hooks under {}: {error}", at.display());
            }
        }
        Ok(Start::new(AntigravityStart {
            trusted: ctx.home.is_some_and(|home| user_trusts(home, ctx.project)),
            permission: runs_under
                .as_deref()
                .map(user_tool_permission)
                .unwrap_or_default(),
            home: ctx.home.map(Path::to_path_buf),
            agent: ctx.agent.map(str::to_string),
            ..AntigravityStart::default()
        }))
    }

    /// A new conversation is given a workflow's instructions by its
    /// `SessionStart` hook, from a file of the session's own; a resumed one
    /// with its first prompt, by [`first_prompt`].
    fn launch(&self, ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
        self.command(ctx, vec![], ctx.prompt)
    }

    /// `agy --conversation` given an id it has no conversation of opens a
    /// new, empty one with only a warning, so a resume whose home is known
    /// is refused where that home holds no conversation of the id.
    fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
        if let Some(dir) = conversations_dir(ctx) {
            if crate::antigravity_index::conversation_stored(&dir, session) != Some(true) {
                return Err(format!(
                    "Antigravity CLI has no conversation {session} in {}, so it was not resumed: it would open a new, empty one instead.",
                    dir.join(crate::antigravity_index::CLI_DIR)
                        .join("conversations")
                        .display()
                ));
            }
        }
        let prompt = first_prompt(ctx.instructions, ctx.prompt);
        self.command(
            ctx,
            vec![format!("--conversation={session}")],
            prompt.as_deref(),
        )
    }

    /// The file a new conversation's `SessionStart` hook prints, holding a
    /// workflow's instructions as a system message. `agy` takes a tool
    /// server only from its configuration, so a session that follows a
    /// workflow is refused where that names none of Chord's, and where
    /// there is no home to write its file in.
    fn terminal_start(&self, start: &mut Start, ctx: TerminalCtx) -> Result<(), String> {
        let Some(text) = ctx.instructions else {
            return Ok(());
        };
        let own = AntigravityStart::of(start);
        let within = own.version_within;
        match own.permission {
            ToolPermission::AlwaysProceed => return Err(ANTIGRAVITY_ALWAYS_PROCEEDS.into()),
            ToolPermission::Strict => {}
            _ => {
                let version = ctx.env.and_then(|(project, vars)| {
                    agy_version_within(&self.detect(vars)?, project, vars, within)
                });
                if version.is_some_and(|version| {
                    crate::version::older_than(&version, ANTIGRAVITY_HOLDS_FROM)
                }) {
                    return Err(ANTIGRAVITY_HOLD_TOO_OLD.into());
                }
            }
        }
        let (None, Some(write)) = (ctx.server, ctx.write) else {
            return Err(ANTIGRAVITY_NO_TOOLS.into());
        };
        let printed = serde_json::json!({
            "injectSteps": [{ "systemMessage": { "systemMessage": text } }],
        });
        let start_file = Some(write("json", &printed.to_string())?);
        match start.get_mut::<AntigravityStart>() {
            Some(own) => own.start_file = start_file,
            None => {
                *start = Start::new(AntigravityStart {
                    start_file,
                    ..AntigravityStart::default()
                })
            }
        }
        Ok(())
    }

    /// As the session's own settings' trusted workspaces, which
    /// [`session_settings`] writes.
    fn trust_start(&self, start: &mut Start, _folder: &Path) -> bool {
        let Some(own) = start.get_mut::<AntigravityStart>() else {
            return false;
        };
        own.trusted = true;
        true
    }

    fn watch_terminal(&self, ctx: WatchCtx) -> Option<Watch> {
        Some(crate::antigravity_pty::watch(ctx))
    }

    fn records(&self) -> Option<&dyn crate::records::Records> {
        Some(&crate::antigravity_records::ANTIGRAVITY_RECORDS)
    }

    fn agents(&self) -> Option<&dyn crate::agents::Agents> {
        Some(&crate::antigravity_agents::ANTIGRAVITY_AGENTS)
    }

    fn limits(&self) -> Option<&dyn crate::limits::Reader> {
        Some(&crate::limits::ANTIGRAVITY_LIMITS)
    }

    fn carry(&self) -> Option<&dyn crate::carry::Carry> {
        Some(self)
    }
}

/// Antigravity CLI's folder under the home a session runs under: the
/// account's home where it runs under one, else the user's. None where the
/// start names no home.
fn conversations_dir(ctx: &LaunchCtx) -> Option<PathBuf> {
    let home = AntigravityStart::of(ctx.start).home.as_deref()?;
    let account = ctx
        .config_dir
        .filter(|_| ANTIGRAVITY_HARNESS.moves_home())
        .map(|account| account.to_string_lossy().into_owned());
    Some(
        crate::account::run_home(&ANTIGRAVITY_HARNESS, home, account.as_deref())
            .join(ANTIGRAVITY_DIR),
    )
}

/// Lays an empty stored conversation `id` under `home`, as Antigravity CLI
/// keeps one, so a resume of it there is not refused.
#[cfg(all(test, unix))]
pub(crate) fn store_conversation(home: &Path, id: &str) {
    let conversations = home
        .join(ANTIGRAVITY_DIR)
        .join(crate::antigravity_index::CLI_DIR)
        .join("conversations");
    std::fs::create_dir_all(&conversations).unwrap();
    std::fs::write(conversations.join(format!("{id}.db")), b"").unwrap();
}

/// The version `agy --version` prints within `limit`, None where it cannot
/// be run in time or prints none.
pub(crate) fn agy_version_within(
    binary: &Path,
    project: &Path,
    vars: &HashMap<String, String>,
    limit: std::time::Duration,
) -> Option<String> {
    let mut command = crate::adapter::process(binary, vars);
    crate::adapter::prepare_process(&mut command, project, vars);
    command
        .arg("--version")
        .stdout(std::process::Stdio::piped());
    let (_, text) = crate::setup::run_until(&mut command, limit)?;
    text.split_whitespace()
        .find(|word| crate::version::numbers(word).is_some())
        .map(str::to_string)
}

/// What a resumed conversation is first prompted with: a workflow's
/// instructions before the prompt, since `SessionStart` runs only for a
/// new conversation, or the instructions alone where there is no prompt.
fn first_prompt(instructions: Option<&str>, prompt: Option<&str>) -> Option<String> {
    match (instructions, prompt) {
        (Some(told), Some(prompt)) => Some(format!("{told}\n\n{prompt}")),
        (Some(told), None) => Some(told.to_string()),
        (None, prompt) => prompt.map(str::to_string),
    }
}

/// The keychain service Antigravity CLI keeps its Google login under, one
/// login the Antigravity app and IDE share.
pub(crate) const ANTIGRAVITY_KEYCHAIN: &str = "gemini";

/// The variable that signs Antigravity CLI in with the machine's Google
/// Cloud credentials, when set to `true`.
pub(crate) const ANTIGRAVITY_ADC_VAR: &str = "AGY_ADC_AUTH";

/// The variable holding a Gemini API key, which signs Antigravity CLI in
/// only where its settings name the Gemini API as the model provider.
pub(crate) const ANTIGRAVITY_KEY_VAR: &str = "GEMINI_API_KEY";

/// Antigravity CLI's own settings, under its folder.
pub(crate) const ANTIGRAVITY_SETTINGS: &str = "antigravity-cli/settings.json";

/// Whether Antigravity CLI has credentials: the machine's Google Cloud
/// credentials turned on, a Gemini API key where its settings name the
/// Gemini API as `modelProvider`, or on macOS the item its Google login
/// keeps in the keychain. Elsewhere the login is not looked for, so with
/// neither variable it cannot be told and is None.
fn antigravity_signed_in(
    home: &Path,
    vars: &HashMap<String, String>,
    keychain: &(dyn Fn(&str) -> bool + Sync),
) -> Option<bool> {
    if vars
        .get(ANTIGRAVITY_ADC_VAR)
        .is_some_and(|value| value == "true")
    {
        return Some(true);
    }
    let keyed = vars
        .get(ANTIGRAVITY_KEY_VAR)
        .is_some_and(|key| !key.trim().is_empty());
    if keyed {
        let settings = crate::account::harness_dir(&ANTIGRAVITY_HARNESS, home, None, vars)
            .join(ANTIGRAVITY_SETTINGS);
        let provider_is_gemini = std::fs::read_to_string(settings)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|settings| settings["modelProvider"] == "gemini");
        if provider_is_gemini {
            return Some(true);
        }
    }
    cfg!(target_os = "macos").then(|| keychain(ANTIGRAVITY_KEYCHAIN))
}

/// Whether Antigravity CLI has a login under the account's home `account`
/// with the environment `vars`: the machine's Google Cloud credentials or a
/// Gemini API key, as [`antigravity_signed_in`] reads them, or the token
/// file a sign-in under that home writes. The keychain is not looked in,
/// since it is not found under that home.
pub(crate) fn signed_in_under(account: &Path, vars: &HashMap<String, String>) -> bool {
    antigravity_signed_in(account, vars, &|_| false) == Some(true)
        || account
            .join(ANTIGRAVITY_DIR)
            .join(ANTIGRAVITY_TOKEN)
            .is_file()
}

/// Refuses a conversation under the account's home `account` where that
/// home has no login, as [`ANTIGRAVITY_SIGNED_OUT`] says.
pub(crate) fn conversation_signed_in(
    account: &Path,
    vars: &HashMap<String, String>,
) -> Result<(), String> {
    if signed_in_under(account, vars) {
        return Ok(());
    }
    Err(ANTIGRAVITY_SIGNED_OUT.replace(
        "{home}",
        &crate::hook::shell_quote(&account.to_string_lossy()),
    ))
}

#[cfg(test)]
#[path = "antigravity_tests.rs"]
mod tests;
