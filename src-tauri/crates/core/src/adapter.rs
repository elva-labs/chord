//! The seam between the workbench and whatever agent it is driving.
//!
//! Defined as a *surface*, not as a command. Modelling an agent as "a binary to
//! run in a PTY" works perfectly until the second agent speaks ACP and has no
//! TUI at all, and by then the seam is in the wrong place and every pane above
//! it has to move.
//!
//! Phase 1 has one implementation and that is fine. The point is that the panes
//! talk to the trait rather than to the terminal.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use portable_pty::CommandBuilder;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::claude_harness::CLAUDE_CODE_HARNESS;
use crate::claude_judge::{catalogue as claude_catalogue, CLAUDE_CODE_JUDGE};
use crate::cmd_shim;
use crate::codex_harness::CODEX_HARNESS;
use crate::codex_models::{catalogue as codex_catalogue, CodexModels};
use crate::env::find_on_path;

/// What an agent can and cannot do. Be honest here: a pane greys itself out
/// rather than failing when it asks for something the agent has no notion of.
///
/// The window decides by these, never by a harness's id, what it does with
/// a harness's sessions. Each is what the harness's own code in the core
/// knows to be true of it.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    /// Sessions can be reopened by id.
    pub resumable: bool,
    /// Sessions carry a human-readable title.
    pub titles: bool,
    /// Speaks the Agent Client Protocol, so no TUI scraping is needed.
    pub acp: bool,
    /// Can run as an integrated session: a process the core talks to in
    /// messages, with the conversation drawn by the window.
    pub integrated: bool,
    /// It mints a new session's id itself, which Chord learns afterwards,
    /// rather than taking the one Chord chooses.
    pub mints_own_id: bool,
    /// Where a terminal session's turns are heard from.
    pub turn_source: TurnSource,
    /// Chord installs into a project what lets it hear a terminal session's
    /// turns end there and lets the session reach Chord's tools: the hooks
    /// for a harness whose turns are heard from them, and the tool server.
    /// Only a harness that is heard is started by another session or named
    /// by a workflow, since the starter waits on its turns and is answered
    /// through those tools.
    ///
    /// It is said in the description, not read from whether the harness
    /// has an installer, because the window decides by the description
    /// alone; a test holds the two to each other.
    pub heard: bool,
    /// Its hooks say the permission mode a terminal session runs in.
    pub reports_mode: bool,
    /// A conversation can go back to before a message of the user's.
    pub goes_back: bool,
    /// Going back in a conversation can put its files back as they were.
    pub files_back: bool,
    /// A conversation at rest can be forked from its end: a new session
    /// goes on from everything said so far, and the original stays as it
    /// was.
    pub forks: bool,
    /// A conversation can also be forked from before a message of the
    /// user's, where it can go back to.
    pub forks_at_message: bool,
    /// What the user types in a terminal session of the harness to fork
    /// it there, where it has such a command. Chord forks only the
    /// conversations it runs.
    pub fork_command: Option<&'static str>,
    /// A conversation goes back, and goes on after a limit, by starting its
    /// run again from its record, and is held at the point until it does.
    pub restarts_on_going_back: bool,
    /// A conversation a usage limit cut short can go on by itself once the
    /// limit resets.
    pub goes_on_after_limit: bool,
    /// Its records judge whether a conversation that rested cold and large
    /// goes on from its notes, so the window asks before the next message.
    /// One whose records cannot is always taken up whole.
    pub goes_on_from_notes: bool,
    /// A conversation placed in a different login can resume there whole.
    pub resumes_across_accounts: bool,
    /// A session can run under one of the named profiles in its
    /// configuration.
    pub has_profiles: bool,
    /// It lists the models it offers at run time, and its models go by the
    /// names that list gives them.
    pub lists_models: bool,
    /// The one model Chord names for it is `default`, its own configured
    /// one, so a start names no model and its rows name the model it says
    /// it runs on.
    pub default_model_only: bool,
    /// Its conversations say what their subagents are doing.
    pub knows_subagents: bool,
    /// Its subagents are conversations of their own, each read from its
    /// records as any of its conversations is, under the id its task
    /// carries.
    pub subagent_threads: bool,
    /// It names a terminal session in the terminal's title, so a title in
    /// its records is one the user gave.
    pub title_from_terminal: bool,
    /// A conversation takes slash commands, which it lists once ready.
    pub commands: bool,
    /// Chord can ask a conversation to compact, with what the summary
    /// should keep. One that cannot compacts on its own, or through a
    /// command of its own where it lists one.
    pub compacts_when_asked: bool,
    /// Chord can ask a conversation to review code, on a target the user
    /// picks, in a turn of its own.
    pub reviews: bool,
    /// A run compacts at the context figure Chord gives it, and keeps its
    /// cache for as long as Chord says.
    pub compacts_at_figure: bool,
    /// The harness takes an opt-in to give its models list tools.
    pub offers_step_tools: bool,
    /// A message the user sends while a conversation waits on a question
    /// of its own settles the question, and is read in that turn. One that
    /// steers messages into a running turn takes it so only while the turn
    /// waits on nothing but the questions it answers.
    pub message_closes_questions: bool,
    /// Its record of a conversation names the model each turn ran on.
    pub turn_models: bool,
    /// What sending waiting messages now does to a running turn.
    pub send_now: SendNow,
    /// Its records give a terminal turn's tokens and context for the usage
    /// log.
    pub turn_usage: bool,
    /// Resumed afresh, it lets go of the instructions its conversation was
    /// first given.
    pub forgets_instructions: bool,
    /// Resumed, it keeps its own subagent tools as its session started
    /// with them, since the settings that take them away under a workflow
    /// are given as it starts.
    pub keeps_subagent_tools: bool,
    /// Its terminal draws a bullet before each thing a turn says or does,
    /// which tells a turn's output from housekeeping.
    pub draws_turn_bullets: bool,
    /// Its terminal takes a reasoning effort on its command line, so an
    /// effort chosen for a session reaches a terminal start and resume.
    pub terminal_effort: bool,
    /// How many times its terminal is pressed Ctrl+C to quit it, for one
    /// that writes down state as it shuts down. 0 for one that is hung
    /// up on at once.
    pub quit_presses: u8,
    /// Its terminal asks the user itself before another session is started,
    /// in each mode but full access. The window compares no mode of such a
    /// terminal before a start, and takes the mode it was started in for
    /// its mode.
    pub asks_before_start: bool,
    /// The minutes at rest after which a conversation's prompt cache is
    /// taken to have lapsed. None where it is never taken to have.
    pub cold_after_minutes: Option<u32>,
    /// The same for a conversation another session started, where that one
    /// is told to keep its cache for less long. None where it keeps it as
    /// long as any other.
    pub started_cold_after_minutes: Option<u32>,
    /// Its conversations can be taken out and placed on another machine to
    /// continue there. Said in the description because the window decides by
    /// the description alone; a test holds it to [`Harness::carry`].
    pub carries: bool,
    /// Who runs a session's goal: the harness's own goals, or Chord's
    /// judge. None for a harness whose sessions take no goal, one with no
    /// conversation. Said in the description because the window decides by
    /// the description alone; a test holds a native one to
    /// [`Harness::goals`].
    pub goals: Option<crate::goals::GoalEngine>,
    /// A goal can be given a budget of tokens, which the harness keeps.
    pub goal_budget: bool,
}

impl Caps {
    /// A harness that can do none of these, which a description starts
    /// from.
    pub const NONE: Caps = Caps {
        resumable: false,
        titles: false,
        acp: false,
        integrated: false,
        mints_own_id: false,
        turn_source: TurnSource::Hooks,
        heard: false,
        reports_mode: false,
        goes_back: false,
        files_back: false,
        forks: false,
        forks_at_message: false,
        fork_command: None,
        restarts_on_going_back: false,
        goes_on_after_limit: false,
        goes_on_from_notes: false,
        resumes_across_accounts: false,
        has_profiles: false,
        lists_models: false,
        default_model_only: false,
        knows_subagents: false,
        subagent_threads: false,
        title_from_terminal: false,
        commands: false,
        compacts_when_asked: false,
        reviews: false,
        compacts_at_figure: false,
        offers_step_tools: false,
        message_closes_questions: false,
        turn_models: false,
        send_now: SendNow::Interrupts,
        turn_usage: false,
        forgets_instructions: false,
        keeps_subagent_tools: false,
        draws_turn_bullets: false,
        terminal_effort: false,
        quit_presses: 0,
        asks_before_start: false,
        cold_after_minutes: None,
        started_cold_after_minutes: None,
        carries: false,
        goals: None,
        goal_budget: false,
    };
}

/// Where Chord hears a terminal session's turns begin and end: from the
/// hooks Chord installs, where they are heard, or from a log the harness
/// writes, which the core reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnSource {
    Hooks,
    Log,
}

/// What sending waiting messages now does: interrupt the running turn,
/// after which the harness takes them all at once, or add them to the turn
/// without stopping it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SendNow {
    Interrupts,
    Steers,
}

/// What a harness is, as plain data: what it is called, the program that
/// runs it, where it keeps its configuration, and what it can do. The
/// harness lists, enums and checks of the core, and the order and names the
/// window offers harnesses by, are built from these.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Description {
    /// What settings, stored sessions and the tools name it by.
    pub id: Cow<'static, str>,
    /// Its name as a product, such as Claude Code.
    pub product: Cow<'static, str>,
    /// The short name it goes by beside a model or on a tag, such as Claude.
    pub name: Cow<'static, str>,
    /// The program looked up on the PATH.
    pub binary: Cow<'static, str>,
    /// The variable it reads its configuration directory from. Empty for a
    /// harness that no variable moves, which an account names no directory
    /// for. `HOME` for a harness that only the home moves: an account's
    /// directory is then the home it runs under, and its configuration
    /// directory is its default directory under that home.
    pub dir_var: Cow<'static, str>,
    /// Its configuration directory when that variable is not set, under the
    /// home.
    pub default_dir: Cow<'static, str>,
    /// How far trust in a folder reaches, as shown on the trust card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trust_scope: Option<&'static str>,
    /// Installation guidance and the minimum version for conversations.
    pub setup: Setup,
    /// Sign-in commands, restrictions and words shown by the window.
    pub sign_in: SignIn,
    pub caps: Caps,
    /// The models it always takes, in menu order, with capability tiers.
    pub models: Cow<'static, [crate::models::ModelEntry]>,
    /// Fixed effort choices, least to most; empty when models list their own.
    pub efforts: Cow<'static, [Cow<'static, str>]>,
    /// Whether a session's model list includes every model's efforts.
    pub model_list_complete: bool,
    /// The prefix preceding a model family in a reported model name.
    pub model_prefix: Cow<'static, str>,
    /// Its small models for one-shot work such as Chord's judge, most
    /// preferred first. Empty for a harness that runs none.
    #[serde(skip)]
    pub judge_models: Cow<'static, [Cow<'static, str>]>,
    /// What the window calls its profiles, for a harness that has them.
    pub profiles: ProfileWords,
    /// The start tool's `agent` argument takes its id for the harness, as
    /// that argument did before the `harness` argument existed. Any other
    /// value of `agent` names a role.
    pub agent_alias: bool,
    /// How its own goals are checked, as the window says it under a goal it
    /// runs, with `{product}` for its name. Empty for a harness that runs
    /// no goals of its own.
    pub goal_check: Cow<'static, str>,
    /// A goal it runs itself is found met by a check at the end of a turn,
    /// which the thread draws as a check. False where it says only that the
    /// goal is met, and for a harness that runs no goals of its own.
    pub goal_met_checked: bool,
    /// How a session of it is held to reading only.
    pub reads_only: ReadsOnlyHold,
    /// Offered only when this host can enforce the conversation policy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation_policies: Option<&'static [crate::conversation_policy::Description]>,
    /// Native modes, in menu order.
    pub modes: Cow<'static, [PermissionMode]>,
}

/// How a harness holds a session to reading only, which the window words the
/// switch by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "by", rename_all = "camelCase")]
pub enum ReadsOnlyHold {
    /// Its tools that edit files are refused whatever the mode, and the
    /// mode decides on a command.
    Edits,
    /// Its turns run in a read-only sandbox, and what it asks to do beyond
    /// that comes to the user, where the mode asks at all.
    Sandbox,
    /// It is switched to a mode of its own that never edits the project,
    /// and back to the one chosen once reading only ends.
    Mode { mode: Cow<'static, str> },
    /// Every edit it asks about is refused, so it holds only in a mode that
    /// asks before each edit.
    Asks,
}

/// What the window calls a harness's profiles and their files. Empty for a
/// harness with no profiles.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileWords {
    /// What one profile is called, such as Codex profile.
    pub noun: Cow<'static, str>,
    /// The file a profile is kept in, with `{name}` for the profile's name.
    pub file: Cow<'static, str>,
    /// The file a session with no profile runs on.
    pub base: Cow<'static, str>,
}

impl ProfileWords {
    /// The words of a harness with no profiles.
    pub const NONE: Self = Self {
        noun: Cow::Borrowed(""),
        file: Cow::Borrowed(""),
        base: Cow::Borrowed(""),
    };
}

/// How a harness is installed and the oldest version its conversations need.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    /// The install command for this platform, or None where the window
    /// offers only the guide.
    pub command: Option<Cow<'static, str>>,
    /// The installation guide, offered with or without a command.
    pub link: Cow<'static, str>,
    /// The oldest version Chord's conversations need, or None where setup
    /// imposes no minimum version.
    pub oldest: Option<(u64, u64, u64)>,
}

/// The harness's sign-in commands, restrictions and words. Word templates
/// substitute `{product}` and `{binary}` with the names being shown.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    /// The command a user runs in a terminal.
    pub terminal: Cow<'static, str>,
    /// Arguments that sign in through the browser with no terminal. Empty
    /// where signing in needs the harness's own prompt.
    pub browser: Cow<'static, [Cow<'static, str>]>,
    /// Arguments that succeed when signed in and fail otherwise.
    pub status: Cow<'static, [Cow<'static, str>]>,
    /// Sign-ins for different accounts cannot overlap.
    pub one_at_a_time: bool,
    /// What a failed usage read says about signing in.
    pub hint: Cow<'static, str>,
    /// Why an account has no plan limits to show.
    pub no_plan: Cow<'static, str>,
    /// The page a usage read without a sign-in may open.
    pub page: Cow<'static, str>,
    /// The command setup offers for a found, signed-out harness.
    /// Empty to use the binary when the registry builds the description.
    pub setup_command: Cow<'static, str>,
    /// The instruction setup shows above that command.
    pub setup_hint: Cow<'static, str>,
}

impl SignIn {
    /// Generic commands and words for a harness that supplies only what differs.
    /// The registry fills an empty setup command from the described binary.
    pub const GENERIC: Self = Self {
        terminal: Cow::Borrowed(""),
        browser: Cow::Borrowed(&[]),
        status: Cow::Borrowed(&[]),
        one_at_a_time: false,
        hint: Cow::Borrowed("{product} is not signed in on this account."),
        no_plan: Cow::Borrowed("This account has no plan limits to show. A login with an API key or a cloud provider has none."),
        page: Cow::Borrowed("a sign-in page"),
        setup_command: Cow::Borrowed(""),
        setup_hint: Cow::Borrowed("Run it once in a terminal and sign in."),
    };
}

/// The account and environment whose locally held credentials are checked.
/// The keychain callback checks presence only, never reads a secret.
pub struct AccountCtx<'a> {
    /// The home under which the harness keeps its own account.
    pub home: &'a Path,
    /// The login shell's captured environment, including directory overrides.
    pub vars: &'a HashMap<String, String>,
    /// Whether a keychain service holds credentials, without reading them.
    pub keychain: &'a (dyn Fn(&str) -> bool + Sync),
}

impl Description {
    /// Fills omitted sign-in data from this description's binary.
    pub fn with_sign_in_defaults(mut self) -> Self {
        if self.sign_in.setup_command.is_empty() {
            self.sign_in.setup_command = self.binary.clone();
        }
        self
    }

    /// Whether an account can name a directory of its own for it: whether a
    /// variable moves its directory.
    pub fn takes_account_dir(&self) -> bool {
        !self.dir_var.is_empty()
    }

    /// The directory a start under an account is given for this harness:
    /// the one the account names, unless it is blank or no variable moves
    /// this harness's directory on the machine that runs it. A window
    /// describes the harness by its own machine, so a project on another
    /// one may be sent a directory that machine has no use for.
    pub fn account_dir<'a>(&self, dir: Option<&'a str>) -> Option<&'a str> {
        dir.filter(|dir| !dir.trim().is_empty() && self.takes_account_dir())
    }

    /// Whether an account's directory for it is a home of its own, which
    /// it runs under, rather than its configuration directory.
    pub fn moves_home(&self) -> bool {
        self.dir_var == HOME_VAR
    }

    pub fn mode(&self, id: &str) -> Option<&PermissionMode> {
        self.modes.iter().find(|mode| mode.id == id)
    }

    /// The modes a session starts in and switches to, in the order the
    /// menus offer them.
    pub fn startable_modes(&self) -> impl Iterator<Item = &PermissionMode> {
        self.modes.iter().filter(|mode| mode.startable)
    }

    /// Whether a session starts in `mode` and switches to it.
    pub fn starts_in(&self, mode: &str) -> bool {
        self.mode(mode).is_some_and(|mode| mode.startable)
    }

    /// Whether the settings file may hold `mode` as the one last chosen:
    /// a mode that is kept, and kept under its own id.
    pub fn keeps(&self, mode: &str) -> bool {
        self.mode(mode)
            .is_some_and(|mode| mode.kept && mode.stored_as.is_none())
    }
}

/// A permission mode of a harness: how far a session in it goes with no one
/// asked, and what Chord does with it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionMode {
    /// What the harness names it by.
    pub id: Cow<'static, str>,
    /// What the menus call it.
    pub label: Cow<'static, str>,
    /// What it lets a session do, where the harness's menu says.
    pub description: Option<Cow<'static, str>>,
    /// Where it stands on the scale every harness shares, so that a mode of
    /// one can be held to a mode of another: 0 cannot edit, 1 asks before
    /// anything changes, 5 asks nothing.
    pub standing: u8,
    /// Whether Chord starts a session in it and a session switches to it.
    pub startable: bool,
    /// Whether a new session begins in it when it was the user's last
    /// choice: a mode that can edit and still asks somewhere.
    pub kept: bool,
    /// Whether it is the mode a session begins in unless told otherwise,
    /// the one that asks before anything changes. One mode of a harness is.
    pub asks_first: bool,
    /// How the settings file holds it when kept, where that is as another
    /// mode with a reviewer beside it, so a version that does not know this
    /// one begins in that one.
    pub stored_as: Option<StoredMode>,
}

/// A kept mode as the settings file holds it: another mode, and who answers
/// approvals in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoredMode {
    pub mode: Cow<'static, str>,
    pub reviewer: Cow<'static, str>,
}

/// How the workbench talks to a running agent. `Acp` joins in phase 5; the
/// enum exists now so that adding it does not move the seam.
#[derive(Debug)]
pub enum Surface {
    Pty(CommandBuilder),
}

pub struct LaunchCtx<'a> {
    pub project: &'a Path,
    pub env: &'a HashMap<String, String>,
    /// The agent's id for the session when the workbench knows it before
    /// the process is up: one it chose, or the one it resumes.
    pub session: Option<&'a str>,
    /// The token the workbench chose for the session: given to the agent's
    /// environment as `CHORD_SESSION`, which the agent passes on to the
    /// tool server it starts, so every call the server makes names the
    /// session it came from.
    pub token: Option<&'a str>,
    /// The first thing the user, or the session that started this one,
    /// has to say: given on the command line, so the agent has it from
    /// the start rather than typed at it while it is still coming up.
    pub prompt: Option<&'a str>,
    /// The model to run on, by the name the agent takes on its command
    /// line, when the caller chose one. The agent's own default otherwise.
    pub model: Option<&'a str>,
    /// The reasoning effort to run at, by the name the agent takes on its
    /// command line, when the caller chose one and the agent's terminal
    /// takes one ([`Caps::terminal_effort`]). The agent's own default
    /// otherwise.
    pub effort: Option<&'a str>,
    /// The mode to start in, by the name the agent's integrated sessions
    /// offer it under, when the caller knows the one the conversation last
    /// ran in. The agent's own settings decide otherwise. Only a mode a
    /// session can switch to is taken, so never bypassing permissions.
    pub mode: Option<&'a str>,
    /// Where the agent keeps its configuration and its login, when the
    /// session runs under an account of the user's own: Claude Code reads
    /// it as `CLAUDE_CONFIG_DIR`, Codex as `CODEX_HOME`. The agent's own
    /// directory otherwise, and always for a harness with no directory
    /// variable.
    pub config_dir: Option<&'a Path>,
    /// Whether this session is the one that directs the others, which is
    /// a session that follows a workflow. The tools it starts tell it what
    /// directing work means.
    pub orchestrator: bool,
    /// What a session that follows a workflow is told: the workflow's
    /// instructions, added to what the agent tells itself, from the first
    /// turn and on every resume.
    pub instructions: Option<&'a str>,
    /// Whether the agent's own ways of handing work to agents the user
    /// cannot see are taken away, so that the workbench's start tool is the
    /// one way the session delegates.
    pub start_only: bool,
    /// The workbench's tool server, named on the command line for a session
    /// that needs the tools where the agent's own configuration does not
    /// point at it.
    pub server: Option<&'a Path>,
    /// Whether the workbench hears the session's turns end, so it can wake
    /// the agent once a session it started stops or asks: given to the
    /// agent's environment as [`WAKE_VAR`], which decides what the tool
    /// server tells it to do when the user writes while it waits.
    pub wakes: bool,
    /// What the start gives this harness alone, as its adapter made it.
    pub start: &'a Start,
}

/// What a start gives one harness alone, made by that harness from what
/// the core knows of the start, and read back only by that harness's launch
/// and driver. Opaque to the core, which asks of it only what [`Own`]
/// answers. A harness that takes nothing of its own gives an empty one.
#[derive(Debug, Default)]
pub struct Start(Option<Box<dyn Own>>);

/// What a harness keeps in a [`Start`]: a type of its own, which its launch
/// and driver take back out with [`Start::get`].
pub trait Own: std::any::Any + std::fmt::Debug + Send + Sync {
    /// Where the session was started to compact and whether the user's own
    /// figure wins, as the window is told: the figure `asked` and never the
    /// user's own, for a harness that takes no figure of its own.
    fn compaction(&self, asked: Option<u64>) -> crate::integrated::Compaction {
        as_asked(asked)
    }
}

/// The figure `asked`, and never the user's own.
fn as_asked(asked: Option<u64>) -> crate::integrated::Compaction {
    crate::integrated::Compaction {
        compact_at: asked,
        compacts_as_set: false,
    }
}

impl Start {
    /// A start that gives its harness nothing of its own.
    pub const fn empty() -> Start {
        Start(None)
    }

    /// A start that gives its harness `own`.
    pub fn new(own: impl Own) -> Start {
        Start(Some(Box::new(own)))
    }

    /// Whether the start gives its harness nothing of its own.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// What the start gives, where it is of the type asked for.
    pub fn get<T: Own>(&self) -> Option<&T> {
        let own: &dyn std::any::Any = self.0.as_deref()?;
        own.downcast_ref()
    }

    /// What the start gives, to change, where it is of the type asked for.
    pub fn get_mut<T: Own>(&mut self) -> Option<&mut T> {
        let own: &mut dyn std::any::Any = self.0.as_deref_mut()?;
        own.downcast_mut()
    }

    /// Where the session was started to compact and whether the user's own
    /// figure wins, as the window is told, as [`Own::compaction`] says: the
    /// figure `asked` and never the user's own for an empty start.
    pub fn compaction(&self, asked: Option<u64>) -> crate::integrated::Compaction {
        match &self.0 {
            Some(own) => own.compaction(asked),
            None => as_asked(asked),
        }
    }
}

/// What a start gives Claude Code alone.
#[derive(Debug, Default)]
pub struct ClaudeCodeStart {
    /// For a resumed session, whether what it is told now differs from what
    /// its conversation was first given, no instructions at all among
    /// them. Claude Code records what it was first told and gives that on
    /// every resume until told otherwise.
    pub afresh: bool,
    /// The context, in tokens, at which it compacts the conversation on its
    /// own. Its own default when None, which it is where the user set one,
    /// as [`claude_compacts_as_set`] says.
    pub compact_at: Option<u64>,
    /// Whether the user set their own figure for that, which wins.
    pub compacts_as_set: bool,
    /// The context, in tokens, at which the session is told, once while a
    /// turn runs on past it, to bring its notes up to date and end the
    /// turn, so it goes on from them rather than compacting. None where
    /// the user's own figure wins.
    pub wrap_up_at: Option<u64>,
    /// Variables added to its environment over the captured ones, as
    /// [`claude_spending`] gives them. Empty for none.
    pub spending: Vec<(String, String)>,
    /// A terminal session's workflow instructions in a file of the
    /// session's own, which it reads them from.
    pub instructions_file: Option<PathBuf>,
    /// A terminal session's file naming the tool server, which it reads its
    /// server configuration from.
    pub server_file: Option<PathBuf>,
    /// Whether Claude Code's own configuration for a terminal session's
    /// folder already points at the workbench's tool server.
    pub configured: bool,
}

/// What a start gives Codex alone.
#[derive(Debug, Default)]
pub struct CodexStart {
    /// The settings of the Codex profile the session runs under, each a
    /// `key=value` for `-c`, as [`crate::codex_profiles::settings`] gives
    /// them. Empty for none.
    pub profile: Vec<String>,
    /// The session's folder's trust for this session alone, a `key=value`
    /// for `-c`, where the workbench gives it, as it does in the chats
    /// folder. None leaves the folder to Codex's own trust.
    pub trust: Option<String>,
    /// A terminal session's tool server where Codex's own configuration
    /// for the directory already points at it. Codex passes its servers
    /// only the variables it is told to, so it is told the server again,
    /// with the session's variables to pass on.
    pub configured: Option<PathBuf>,
    /// The agent's own settings a terminal session starts on, each a
    /// `key=value` for `-c`, as [`crate::codex_settings::config`] gives
    /// them. Empty for none.
    pub settings: Vec<String>,
}

static NO_CLAUDE_CODE_START: ClaudeCodeStart = ClaudeCodeStart {
    afresh: false,
    compact_at: None,
    compacts_as_set: false,
    wrap_up_at: None,
    spending: Vec::new(),
    instructions_file: None,
    server_file: None,
    configured: false,
};

static NO_CODEX_START: CodexStart = CodexStart {
    profile: Vec::new(),
    trust: None,
    configured: None,
    settings: Vec::new(),
};

impl ClaudeCodeStart {
    /// Claude Code's, or none where the start gave it nothing.
    pub fn of(start: &Start) -> &ClaudeCodeStart {
        start.get().unwrap_or(&NO_CLAUDE_CODE_START)
    }
}

/// The figure Claude Code was started to compact at, and whether the
/// user's own figure wins, whatever the window asked.
impl Own for ClaudeCodeStart {
    fn compaction(&self, _asked: Option<u64>) -> crate::integrated::Compaction {
        crate::integrated::Compaction {
            compact_at: self.compact_at,
            compacts_as_set: self.compacts_as_set,
        }
    }
}

impl CodexStart {
    /// Codex's, or none where the start gave it nothing.
    pub fn of(start: &Start) -> &CodexStart {
        start.get().unwrap_or(&NO_CODEX_START)
    }
}

impl Own for CodexStart {}

/// An empty start, for a test's start that gives a harness nothing of its
/// own.
#[cfg(test)]
pub(crate) static NO_START: Start = Start::empty();

/// What the core knows of a start that a harness makes its [`Start`] from.
pub struct StartCtx<'a> {
    /// The user's home, where there is one.
    pub home: Option<&'a Path>,
    /// The folder the session runs in.
    pub project: &'a Path,
    /// The account's directory for the harness as the settings spell it,
    /// or None for the harness's own.
    pub config_dir: Option<&'a str>,
    /// The captured environment.
    pub vars: &'a HashMap<String, String>,
    /// The model the session starts on, when the caller chose one.
    pub model: Option<&'a str>,
    /// How long the agent keeps its prompt cache, as the window asks.
    pub cache_ttl: Option<&'a str>,
    /// The context, in tokens, at which the window asks the session to
    /// compact on its own.
    pub compact_at: Option<u64>,
    /// The name of the profile the window asks the session to run under.
    pub profile: Option<&'a str>,
    /// For a resumed session, whether what it is told now differs from
    /// what its conversation was first given.
    pub afresh: bool,
    /// The context, in tokens, at which the window asks an integrated
    /// session to be told to wrap up its turn and go on from its notes.
    /// None for a terminal session.
    pub wrap_up_at: Option<u64>,
    /// The harness's own agent the session runs as, by the name the
    /// harness takes, as [`crate::agents::Agents::runs`] gave it. None for
    /// the harness's default agent.
    pub agent: Option<&'a str>,
}

/// What is known of a terminal start once its tool server is, which a
/// harness adds to its [`Start`].
pub struct TerminalCtx<'a> {
    /// A workflow's instructions, for a session that follows one.
    pub instructions: Option<&'a str>,
    /// The tool server named on the command line, as in [`LaunchCtx`].
    pub server: Option<&'a Path>,
    /// The tool server where the harness's own configuration for the
    /// directory already points at it. None where there is no home.
    pub configured: Option<&'a Path>,
    /// Writes a file of the session's own, with the extension and the text
    /// given, which goes when the session does, and answers with where it
    /// is. None where there is no home to write it in.
    pub write: Option<&'a mut WriteFile<'a>>,
    /// The folder the session runs in and the captured environment, for a
    /// harness that asks its program something before it starts. None where
    /// they are not known.
    pub env: Option<(&'a Path, &'a HashMap<String, String>)>,
    /// The agent's own settings the session starts on, by key, such as
    /// Codex's speed, as the user last chose them for new sessions.
    pub settings: &'a crate::integrated::AgentValues,
}

/// What a watch of a terminal session is started with, once its process
/// is.
pub struct WatchCtx {
    pub sink: std::sync::Arc<dyn crate::events::Sink>,
    /// Whether the session's process still runs.
    pub alive: Box<dyn Fn() -> bool + Send>,
    pub home: PathBuf,
    pub pty_id: String,
    /// The token the workbench chose for the session.
    pub token: Option<String>,
    /// The harness's id for the session, where it is known at the start.
    pub session: Option<String>,
    /// The folder the session runs in.
    pub folder: PathBuf,
    /// The account's directory for the harness as the settings spell it,
    /// or None for the harness's own.
    pub config_dir: Option<String>,
    /// When the session was started, in seconds since the epoch, taken
    /// just before its process was.
    pub started: u64,
}

/// What a terminal session's bytes are handed to as they come, beside the
/// window.
pub type Watch = Box<dyn FnMut(&[u8]) + Send>;

/// Writes a file of a session's own from its extension and text, and
/// answers with where it is.
pub type WriteFile<'a> = dyn FnMut(&str, &str) -> Result<PathBuf, String> + 'a;

/// The tools Claude Code hands work to agents the user cannot see with: its
/// subagents, its multi-agent workflows, messages to other agents and the
/// listing of them, and remote agents run in the cloud.
pub const CLAUDE_SUBAGENT_TOOLS: &[&str] = &[
    "Agent",
    "Workflow",
    "SendMessage",
    "ListAgents",
    "RemoteTrigger",
];

/// Claude Code's flag that lets each tool of [`crate::mcp::RUN_UNASKED`]
/// run without asking, and the rules it is given, one for each tool by its
/// full name, where the session's server of that name is the workbench's
/// own (`attached`); none otherwise, since a server of the project's own
/// may then go by the same name. No other tool of the server is named, so
/// the rest ask as the session's mode and the user's rules say, and a rule
/// of the user's that asks or denies still wins. Plan mode refuses the
/// tools whatever the rules say. The list is ended by the flag that
/// follows it, by `--` before the prompt, or by the end of the arguments.
pub fn claude_unasked(attached: bool) -> Vec<String> {
    if !attached {
        return Vec::new();
    }
    std::iter::once("--allowedTools".to_string())
        .chain(
            crate::mcp::RUN_UNASKED
                .iter()
                .map(|tool| format!("mcp__{SERVER_NAME}__{tool}")),
        )
        .collect()
}

/// The settings that take Codex's own subagent tools away. The second
/// takes spawn_agent, send_message, wait_agent, list_agents,
/// interrupt_agent and followup_task from a model on the newer multi-agent
/// version, which is given them whatever the first says. The first turns
/// off the multi-agent tools of a Codex that has no newer version, which
/// passes over the second without a word.
pub const CODEX_NO_SUBAGENTS: &[&str] = &[
    "features.multi_agent=false",
    "features.multi_agent_v2.disable_native_tools=true",
];

/// The name the tool server goes by, to Claude Code and to Codex.
pub const SERVER_NAME: &str = "chord";
pub const CODEX_SERVER_KEY: &str = "chord";

/// The setting of a Codex server's entry that says whether all of its
/// tools ask before they run, from Codex 0.122.0, and the value that lets
/// a tool run without asking. The workbench never gives its server the
/// setting, in a terminal session or an integrated one; an entry where the
/// user set it is the user's, and the hooks leave it as it is.
pub const CODEX_APPROVAL_SETTING: &str = "default_tools_approval_mode";
pub const CODEX_APPROVE: &str = "approve";

/// Where a Codex server's entry gives one tool an approval of its own:
/// `tools.<tool>.approval_mode`, which Codex reads from 0.117.0 and takes
/// over the setting for the whole server. The workbench's server is given
/// one for each of [`crate::mcp::RUN_UNASKED`], the value that lets it run
/// without asking, and no other tool any: in a terminal session's entry,
/// and in an integrated session's thread. A Codex that does not know the
/// setting passes over it.
pub const CODEX_TOOLS: &str = "tools";
pub const CODEX_TOOL_APPROVAL: &str = "approval_mode";

/// The setting of a Codex server's entry that says how long a call of one
/// of its tools may take before Codex gives up on it, a minute unless it is
/// set, and how long the workbench's server is given: its longest wait and
/// a minute more, so a wait, which sits for up to half an hour, is never cut
/// short by Codex and its answer left unread.
pub const CODEX_TOOL_TIMEOUT: &str = "tool_timeout_sec";
pub const CODEX_TOOL_SECONDS: u64 = crate::mcp::WATCH_CAP.as_secs() + 60;

/// The home variable, which moves the whole home of the harness that an
/// account points at it with, as [`Description::moves_home`] says.
pub const HOME_VAR: &str = "HOME";

/// The variable that names the user's own home to Chord's daemon, where the
/// agent it runs under runs under another home: an account's, for a harness
/// whose account is a home of its own. The daemon's tool server and hooks
/// find the user's files by it.
pub const USER_HOME_VAR: &str = "CHORD_HOME";

/// The variable that names the session to the tools the agent starts: the
/// token the workbench chose for it.
pub const SESSION_VAR: &str = "CHORD_SESSION";

/// The variable that says what the session is for, when it is for anything
/// in particular. Only the orchestrator has a role.
pub const ROLE_VAR: &str = "CHORD_ROLE";

/// The one role there is.
pub const ORCHESTRATOR_ROLE: &str = "orchestrator";

/// The variable that says how the user sees the session, when it is not a
/// terminal: the agent's own view there draws its turns, and what it is
/// told of them follows.
pub const VIEW_VAR: &str = "CHORD_VIEW";

/// The view of a session the workbench draws as a conversation.
pub const CONVERSATION_VIEW: &str = "conversation";

/// The variable that says the workbench hears a terminal session's turns
/// end, through the project's hooks, so it can write to the agent once a
/// session it started stops or asks after its turn ended. A conversation's
/// turns are always heard and need no such word.
pub const WAKE_VAR: &str = "CHORD_WAKE";

/// What [`WAKE_VAR`] holds where the workbench hears the turns end.
pub const WAKES: &str = "1";

pub trait Harness: Send + Sync {
    /// What the harness is: its names, its program and its directory.
    fn describe(&self) -> &Description;

    /// The description under this home, including the user's settings.
    fn describe_at(&self, _home: Option<&Path>) -> Description {
        self.describe().clone()
    }

    fn id(&self) -> &str {
        &self.describe().id
    }

    /// The manifest file the harness was read from, in the manifests'
    /// folder, for a harness a manifest describes. None for one built in.
    fn source(&self) -> Option<&str> {
        None
    }

    fn reviewer_manifest(&self) -> Option<&crate::manifest::Manifest> {
        None
    }

    /// Where the agent's binary lives, looked up on the captured environment's
    /// PATH rather than on this process's own.
    fn detect(&self, vars: &HashMap<String, String>) -> Option<PathBuf>;

    /// The version reported by the binary, with the setup check's deadline.
    fn version(
        &self,
        binary: &Path,
        home: &Path,
        vars: &HashMap<String, String>,
    ) -> Option<String> {
        crate::setup::version_of(binary, home, vars)
    }

    /// Whether local credentials are present, or unknown where not inspectable.
    fn signed_in(&self, _ctx: &AccountCtx<'_>) -> Option<bool> {
        None
    }

    /// A move can warn only when the login is known to be absent without
    /// prompting. A project can supply credentials, as with apiKeyHelper.
    fn signed_out_for_move(&self, _dir: &Path, _vars: &HashMap<String, String>) -> bool {
        false
    }

    /// Starts a fresh conversation under an id the workbench chose. Owning the
    /// id from the start is what lets the pane tell a running session's
    /// transcript apart from the history it can offer to resume.
    fn launch(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String>;

    fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String>;

    fn caps(&self) -> Caps {
        self.describe().caps
    }

    /// How the agent is driven as an integrated session, for an agent that
    /// has a structured protocol to drive it by.
    fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
        None
    }

    /// How the harness's own records of its sessions are read: its past
    /// sessions, their titles and what was said in them, for a harness
    /// whose records Chord reads.
    fn records(&self) -> Option<&dyn crate::records::Records> {
        None
    }

    fn models(&self) -> Option<&dyn crate::models::Models> {
        None
    }

    /// Exact invocation ids, including those outside the goal judge's shortlist.
    fn reviewer_models(
        &self,
        ctx: &crate::models::ModelsCtx,
        _cancel: &crate::short_lived::Cancel,
    ) -> Result<Vec<String>, String> {
        Ok(self
            .models()
            .ok_or("no model catalogue")?
            .read(ctx)?
            .models
            .into_iter()
            .map(|m| m.value)
            .collect())
    }

    /// Login overrides that must not follow a review into a named account.
    fn reviewer_login_vars(&self) -> &[&str] {
        &[]
    }

    /// Whose login and which settings a review runs on, besides the
    /// variables. It stays the same as a login renews itself. Only a digest
    /// of it is kept.
    fn reviewer_login(&self, _ctx: &AccountCtx<'_>) -> serde_json::Value {
        serde_json::Value::Null
    }

    /// The login to which the user can grant automatic review. A
    /// credential file alone need not identify the signed-in account.
    fn reviewer_account(&self, _ctx: &AccountCtx<'_>) -> Option<serde_json::Value> {
        None
    }

    fn profiles(&self) -> Option<&dyn crate::profiles::Profiles> {
        None
    }

    /// How the harness's own agents are read, for a harness that has
    /// agents of its own.
    fn agents(&self) -> Option<&dyn crate::agents::Agents> {
        None
    }

    /// How Chord's hooks and its tool server are installed in the
    /// harness's own configuration, for a harness Chord installs into.
    fn installer(&self) -> Option<&dyn crate::installer::Installer> {
        None
    }

    /// How the usage limits of the harness's accounts are read, for a
    /// harness whose limits Chord reads. They are held under the harness's
    /// directory for the account.
    fn limits(&self) -> Option<&dyn crate::limits::Reader> {
        None
    }

    /// How a conversation of the harness's is taken out and placed on another
    /// machine, for a harness that carries conversations across machines.
    fn carry(&self) -> Option<&dyn crate::carry::Carry> {
        None
    }

    /// How the harness runs a session's goal with goals of its own, for a
    /// harness whose caps say it runs them natively.
    fn goals(&self) -> Option<&dyn crate::goals::Engine> {
        None
    }

    /// How the harness answers Chord's judge in one run on its smallest
    /// model, for a harness that judges goals. See [`crate::judge`].
    fn judge(&self) -> Option<&dyn crate::judge::Runner> {
        None
    }

    /// Whether the agent takes a fresh session's id from the workbench,
    /// which then chooses it. When it does not, the agent mints one and the
    /// workbench has to find it afterwards.
    fn takes_id(&self) -> bool {
        !self.describe().caps.mints_own_id
    }

    /// What a start gives this harness alone, made from what the core knows
    /// of the start. An error refuses the start. Nothing, by default.
    fn start(&self, _ctx: &StartCtx) -> Result<Start, String> {
        Ok(Start::empty())
    }

    /// Adds to a terminal session's [`Start`] what is known once its tool
    /// server is: the files of the session's own the harness reads, and the
    /// server its own configuration already names. An error refuses the
    /// start. Nothing, by default.
    fn terminal_start(&self, _start: &mut Start, _ctx: TerminalCtx) -> Result<(), String> {
        Ok(())
    }

    /// Takes the trust of `folder` into a [`Start`] this harness made, for
    /// that session alone, and says whether it did. A harness that does not, or a start it made nothing of
    /// its own for, is left as it is, and the folder's trust is then the
    /// harness's own to record. Nothing, by default.
    fn trust_start(&self, _start: &mut Start, _folder: &Path) -> bool {
        false
    }

    /// Follows a terminal session from the core, once its process runs,
    /// for a harness whose terminal or records say what its hooks do not,
    /// and gives back what the terminal's bytes are handed to. None, by
    /// default.
    fn watch_terminal(&self, _ctx: WatchCtx) -> Option<Watch> {
        None
    }
}

/// Variables that identify the *parent* Claude Code session rather than the
/// user's configuration.
///
/// The captured environment is the login shell's merged with this process's
/// own, so when the workbench is itself launched from inside a Claude Code
/// session these come along. The child then believes it is a nested session:
/// it disables transcript saving, which is precisely the data phase 3's
/// session index reads, and it points its messaging socket at the parent.
///
/// `CLAUDECODE` marks a process as running inside Claude Code, and the
/// agent refuses or misbehaves under it. `CHORD_SESSION` names the
/// parent's own session to its tools; a session of the workbench's gets its
/// own token instead.
///
/// Configuration variables under the same prefix are deliberately kept, since
/// those are the user's and are meant to be inherited.
const SESSION_SCOPED: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_BRIDGE_SESSION_ID",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_PID",
    SESSION_VAR,
];

/// Gives a plain process, one with no terminal, the project directory and
/// the captured environment, the parent session's markers left out, as
/// [`prepare`] does for a pty.
pub fn prepare_process(
    command: &mut std::process::Command,
    project: &Path,
    vars: &HashMap<String, String>,
) {
    command.current_dir(project);
    command.env_clear();
    command.envs(
        vars.iter()
            .filter(|(key, _)| !SESSION_SCOPED.contains(&key.as_str())),
    );
}

/// A plain process for a program found on PATH. An npm shim on Windows
/// runs as node and the script it wraps; any other `.cmd` or `.bat` is left
/// to the standard library, which runs it through the command interpreter
/// with its arguments escaped for it and refuses one it cannot escape. No
/// console window opens for it.
pub fn process(binary: &Path, vars: &HashMap<String, String>) -> std::process::Command {
    let command = match cmd_shim::launch(binary, vars) {
        cmd_shim::Launch::Node { node, script } => {
            let mut command = std::process::Command::new(node);
            command.arg(script);
            command
        }
        cmd_shim::Launch::Direct | cmd_shim::Launch::Interpreter => {
            std::process::Command::new(binary)
        }
    };
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
}

/// Gives a command the project directory and the captured environment.
///
/// Shared by the agent and by the plain shell in the terminal panel, so that
/// `claude` typed into that shell behaves exactly like the agent pane's own.
pub fn prepare(command: &mut CommandBuilder, project: &Path, vars: &HashMap<String, String>) {
    command.cwd(project);
    let line = command.get_env(cmd_shim::LINE_VAR).map(ToOwned::to_owned);

    // Start from nothing rather than from this process's environment. The
    // captured login-shell environment is meant to be the whole story, and
    // a merge would quietly reintroduce whatever the app happened to
    // inherit, including the markers dropped just below.
    command.env_clear();

    for (key, value) in vars {
        if SESSION_SCOPED.contains(&key.as_str()) {
            continue;
        }
        command.env(key, value);
    }

    // Without TERM the TUI falls back to something without colour or cursor
    // addressing, which looks like a rendering bug rather than a missing
    // variable. xterm.js speaks xterm-256color.
    command.env("TERM", "xterm-256color");
    // Claude Code reads this to decide how wide to draw before the first
    // SIGWINCH arrives.
    command.env("COLORTERM", "truecolor");
    // The escaped line a script runs by through the command interpreter,
    // which [`program`] set, outlives the environment above.
    if let Some(line) = line {
        command.env(cmd_shim::LINE_VAR, line);
    }
}

/// A command for a program found on PATH, with its arguments. A `.cmd` or
/// `.bat` on Windows cannot be started by the OS: an npm shim runs as node
/// and the script it wraps, and any other goes through the command
/// interpreter with the escaped line in [`cmd_shim::LINE_VAR`], which
/// [`prepare`] keeps. An argument the interpreter cannot be given is
/// refused.
pub(crate) fn program(
    binary: PathBuf,
    args: &[&str],
    vars: &HashMap<String, String>,
) -> Result<CommandBuilder, String> {
    let mut command = match cmd_shim::launch(&binary, vars) {
        cmd_shim::Launch::Direct => CommandBuilder::new(binary),
        cmd_shim::Launch::Node { node, script } => {
            let mut command = CommandBuilder::new(node);
            command.arg(script);
            command
        }
        cmd_shim::Launch::Interpreter => {
            let line = cmd_shim::line(&binary.to_string_lossy(), args)?;
            let comspec = vars
                .get("COMSPEC")
                .cloned()
                .unwrap_or_else(|| "cmd.exe".to_string());
            let mut command = CommandBuilder::new(comspec);
            command.args(cmd_shim::INTERPRETER_ARGS);
            command.env(cmd_shim::LINE_VAR, line);
            return Ok(command);
        }
    };
    for arg in args {
        command.arg(arg);
    }
    Ok(command)
}

/// The configuration that names the tool server to Claude Code, which the
/// session reads from a file of its own.
pub fn claude_server_config(server: &Path) -> String {
    serde_json::json!({ "mcpServers": { SERVER_NAME: {
        "type": "stdio",
        "command": server.to_string_lossy(),
        "args": ["mcp"],
    } } })
    .to_string()
}

/// What Claude Code is given for a session that follows a workflow: the
/// tool server and the instructions, each by a file of the session's own,
/// so no line of either is on the command line, and its own ways to hand
/// work out taken away. The list of tools comes before a flag of its own,
/// which ends it.
fn claude_workflow(ctx: &LaunchCtx) -> Vec<String> {
    let own = ClaudeCodeStart::of(ctx.start);
    let mut args = Vec::new();
    if let Some(file) = &own.server_file {
        args.push("--mcp-config".to_string());
        args.push(file.to_string_lossy().to_string());
    }
    if ctx.start_only {
        args.push("--disallowedTools".to_string());
        args.extend(CLAUDE_SUBAGENT_TOOLS.iter().map(|tool| tool.to_string()));
    }
    if let Some(file) = &own.instructions_file {
        args.push("--append-system-prompt-file".to_string());
        args.push(file.to_string_lossy().to_string());
    }
    if own.afresh {
        args.extend(["--system-prompt-snapshot", "off"].map(str::to_string));
    }
    args
}

/// What Claude Code is given for the context at which it compacts the
/// conversation on its own, when the session names one. The launch names
/// none where the user set one, as [`claude_compacts_as_set`] says.
fn claude_compaction(ctx: &LaunchCtx) -> Vec<String> {
    match ClaudeCodeStart::of(ctx.start).compact_at {
        Some(tokens) => vec!["--autocompact".to_string(), tokens.to_string()],
        None => Vec::new(),
    }
}

/// The variable that turns Claude Code's tool search on: the tools of its
/// servers stay out of the context until the model loads one by name.
pub const TOOL_SEARCH_VAR: &str = "ENABLE_TOOL_SEARCH";

/// The models Claude Code does not search tools on, by a part of their
/// names that holds whatever the provider puts around them.
const NO_TOOL_SEARCH: &[&str] = &[
    "claude-3-opus",
    "claude-3-sonnet",
    "claude-3-haiku",
    "claude-3-5-sonnet",
    "claude-3-5-haiku",
    "claude-3-7-sonnet",
];

/// The variable that sends Claude Code to Vertex AI, where a model before
/// 4.5 refuses tool search and an older Claude Code asks for it anyway.
const VERTEX_VAR: &str = "CLAUDE_CODE_USE_VERTEX";

/// The first Claude version Vertex AI searches tools on.
const VERTEX_TOOL_SEARCH: (u32, u32) = (4, 5);

/// The version a Claude model's name holds, major and minor: 4.1 in
/// `claude-opus-4-1@20250805`, 3.7 in
/// `us.anthropic.claude-3-7-sonnet-20250219-v1:0`, 4.0 in
/// `claude-sonnet-4-20250514`. None for a name with none, such as an
/// alias.
fn claude_version(model: &str) -> Option<(u32, u32)> {
    let name = &model[model.find("claude-")? + "claude-".len()..];
    let name = name.split(['@', ':', '[']).next()?;
    let number = |part: &str| {
        (!part.is_empty() && part.len() <= 2)
            .then(|| part.parse::<u32>().ok())
            .flatten()
    };
    let mut parts = name.split('-').skip_while(|part| number(part).is_none());
    let major = number(parts.next()?)?;
    let minor = parts.next().and_then(number).unwrap_or(0);
    Some((major, minor))
}

/// Whether a variable's value turns a switch on, as Claude Code reads it.
fn truthy(value: &str) -> bool {
    ["1", "true", "yes", "on"].contains(&value.trim().to_lowercase().as_str())
}

/// The variable Claude Code reads its prompt cache's lifetime from, `5m`
/// or `1h`.
pub const CACHE_TTL_VAR: &str = "CLAUDE_CODE_PROMPT_CACHE_TTL";

/// The lifetimes Claude Code takes for its prompt cache.
pub const CACHE_TTLS: &[&str] = &["5m", "1h"];

/// What else says how long Claude Code's prompt cache lasts, below
/// [`CACHE_TTL_VAR`]: a variable for the hour, and a setting of its own.
const CACHE_TTL_ASKED: &str = "ENABLE_PROMPT_CACHING_1H";
const CACHE_TTL_SETTING: &str = "promptCacheTtl";

/// The variable Claude Code reads the model from when it is given none.
const MODEL_VAR: &str = "ANTHROPIC_MODEL";

/// Claude Code's settings files that apply to a session in `project` under
/// the configuration directory `claude_dir`, each read as an object, the
/// one that wins first: the managed ones, the project's own, the shared
/// project's, the user's. A file that is not there, or not an object, is
/// left out.
pub fn claude_settings(claude_dir: &Path, project: &Path) -> Vec<Map<String, Value>> {
    let mut files = managed_settings();
    files.push(project.join(crate::claude_install::CLAUDE_LOCAL));
    files.push(project.join(".claude").join("settings.json"));
    files.push(claude_dir.join("settings.json"));
    files
        .iter()
        .map(|file| crate::hook::read_settings(file))
        .filter(|settings| !settings.is_empty())
        .collect()
}

/// Where Claude Code's managed settings are on this system: the files
/// dropped in beside the main one, the last one first, then the main one.
fn managed_settings() -> Vec<PathBuf> {
    let dir = Path::new(if cfg!(target_os = "macos") {
        "/Library/Application Support/ClaudeCode"
    } else if cfg!(windows) {
        r"C:\Program Files\ClaudeCode"
    } else {
        "/etc/claude-code"
    });
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join("managed-settings.d"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files.reverse();
    files.push(dir.join("managed-settings.json"));
    files
}

/// The variable and the setting Claude Code reads the context it compacts
/// at from, the setting for every model or, under `modelSettings`, for one.
const COMPACT_VAR: &str = "CLAUDE_CODE_AUTO_COMPACT_WINDOW";
const COMPACT_SETTING: &str = "autoCompactWindow";
const MODEL_SETTINGS: &str = "modelSettings";

/// Whether the user said where Claude Code compacts, in `vars`, in the
/// `env` of one of the `settings` files, or as the setting in one of them
/// for any model. Claude Code takes `--autocompact` over the setting, so a
/// session that names a context is launched without it there, and the
/// user's own figure wins.
pub fn claude_compacts_as_set(
    vars: &HashMap<String, String>,
    settings: &[Map<String, Value>],
) -> bool {
    vars.contains_key(COMPACT_VAR)
        || settings.iter().any(|file| {
            file.get("env")
                .and_then(Value::as_object)
                .is_some_and(|env| env.contains_key(COMPACT_VAR))
                || file.contains_key(COMPACT_SETTING)
                || file
                    .get(MODEL_SETTINGS)
                    .and_then(Value::as_object)
                    .is_some_and(|models| {
                        models.values().any(|model| {
                            model
                                .as_object()
                                .is_some_and(|model| model.contains_key(COMPACT_SETTING))
                        })
                    })
        })
}

/// What Claude Code is given in its environment so a session spends fewer
/// tokens: tool search on, and the prompt cache's lifetime where
/// `cache_ttl` names one. A variable the user set, in `vars` or in the
/// `env` of one of the `settings` files, is theirs and left alone, and so
/// is a lifetime they asked for any other way. Tool search is left out on
/// a model Claude Code does not search tools on, and on Vertex AI on a
/// model before 4.5: the one the session runs on where it names one, else
/// the one the user set.
pub fn claude_spending(
    vars: &HashMap<String, String>,
    settings: &[Map<String, Value>],
    model: Option<&str>,
    cache_ttl: Option<&str>,
) -> Vec<(String, String)> {
    let in_settings = |var: &str| {
        settings.iter().find_map(|file| {
            file.get("env")
                .and_then(Value::as_object)
                .and_then(|env| env.get(var))
        })
    };
    let set = |var: &str| vars.contains_key(var) || in_settings(var).is_some();
    let model = model
        .map(str::to_string)
        .or_else(|| {
            in_settings(MODEL_VAR)
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .or_else(|| vars.get(MODEL_VAR).cloned())
        .or_else(|| {
            settings
                .iter()
                .find_map(|file| file.get("model").and_then(Value::as_str))
                .map(str::to_string)
        })
        .map(|model| model.to_lowercase());
    let vertex = in_settings(VERTEX_VAR)
        .map(|value| {
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_string)
        })
        .or_else(|| vars.get(VERTEX_VAR).cloned())
        .is_some_and(|value| truthy(&value));
    let searches = model.as_deref().is_none_or(|model| {
        !NO_TOOL_SEARCH.iter().any(|old| model.contains(old))
            && !(vertex
                && claude_version(model).is_some_and(|version| version < VERTEX_TOOL_SEARCH))
    });
    let mut added = Vec::new();
    if searches && !set(TOOL_SEARCH_VAR) {
        added.push((TOOL_SEARCH_VAR.to_string(), "true".to_string()));
    }
    let ttl_set = set(CACHE_TTL_VAR)
        || set(CACHE_TTL_ASKED)
        || settings
            .iter()
            .any(|file| file.contains_key(CACHE_TTL_SETTING));
    if let Some(ttl) = cache_ttl.filter(|ttl| CACHE_TTLS.contains(ttl)) {
        if !ttl_set {
            added.push((CACHE_TTL_VAR.to_string(), ttl.to_string()));
        }
    }
    added
}

/// Why Codex does not start a session that follows a workflow in a
/// terminal on Windows: it takes the instructions only on its command line
/// there, and an install run through the command interpreter loses every
/// line of them after the first. Run integrated, it takes them in a
/// message, so the first way out keeps the workflow on Codex.
pub const CODEX_WORKFLOW_ON_WINDOWS: &str = "Codex in a terminal takes a workflow's instructions only on its command line, which Windows cuts short, so a Codex session in a terminal cannot follow a workflow here. Set Codex to run integrated in the settings' Sessions tab, choose Claude Code for the workflow's orchestrator, or pick Codex to start it alone.";

/// The first Codex that passes a server the variables its entry names,
/// which is how a session on Codex names itself to the workbench's tools.
pub const CODEX_NAMES_ITSELF: (u64, u64, u64) = (0, 47, 0);

/// Why a session on an older Codex does not follow a workflow: its calls
/// would name no session, so it could not direct one.
pub const CODEX_TOO_OLD: &str = "This Codex is older than 0.47.0, which passes Chord's tool server none of the session's variables, so its calls cannot say which session they come from and it cannot direct a workflow. Update Codex, or choose Claude Code for the workflow's orchestrator.";

/// The first Codex that takes `--no-daemon`.
pub const CODEX_NO_DAEMON: (u64, u64, u64) = (0, 156, 0);

/// What `codex --version` was found to say of each binary, by its path,
/// its size and when it last changed, so each is asked once: its version,
/// or none where it gave none.
type CodexVersions = Vec<(
    PathBuf,
    Option<(u64, std::time::SystemTime)>,
    Option<(u64, u64, u64)>,
)>;
static CODEX_VERSIONS: std::sync::Mutex<CodexVersions> = std::sync::Mutex::new(Vec::new());

/// How long `codex --version` is given to answer. A session's start waits
/// on it.
const CODEX_VERSION_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// The version of the Codex at `binary`, from what `codex --version`
/// prints: `codex-cli 0.169.0`. None when it cannot be run, prints no
/// version or does not answer in time. An answer holds until the binary
/// changes, except that a Codex which did not answer in time is asked
/// again next time.
fn codex_version(
    binary: &Path,
    project: &Path,
    vars: &HashMap<String, String>,
) -> Option<(u64, u64, u64)> {
    codex_version_within(binary, project, vars, CODEX_VERSION_DEADLINE)
}

fn codex_version_within(
    binary: &Path,
    project: &Path,
    vars: &HashMap<String, String>,
    deadline: std::time::Duration,
) -> Option<(u64, u64, u64)> {
    let stamp = std::fs::metadata(binary)
        .ok()
        .and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
    let known = |versions: &CodexVersions| {
        versions
            .iter()
            .find(|(path, at, _)| path == binary && at == &stamp)
            .map(|(_, _, version)| *version)
    };
    let versions = || {
        CODEX_VERSIONS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    };
    if let Some(version) = known(&versions()) {
        return version;
    }
    let mut command = process(binary, vars);
    prepare_process(&mut command, project, vars);
    command
        .arg("--version")
        .stdout(std::process::Stdio::piped());
    let (_, text) = crate::setup::run_until(&mut command, deadline)?;
    let version = text
        .split_whitespace()
        .rev()
        .find_map(crate::version::numbers);
    let mut versions = versions();
    versions.retain(|(path, _, _)| path != binary);
    versions.push((binary.to_path_buf(), stamp, version));
    version
}

/// What Codex is given as developer instructions for a session with the
/// workbench's tools: what the tool server tells a session with this role,
/// view and word on waking, then a workflow's instructions when it follows
/// one. Codex shows its model only the start of what a server says until
/// the model takes up one of the server's tools, so the rules reach it here.
pub fn codex_developer_instructions(
    orchestrator: bool,
    view: Option<&str>,
    wakes: bool,
    workflow: Option<&str>,
) -> String {
    let told = crate::mcp::instructions_for(
        orchestrator.then_some(ORCHESTRATOR_ROLE),
        view,
        wakes.then_some(WAKES),
    );
    let told = crate::mcp::for_codex(told);
    match workflow {
        Some(workflow) => format!("{told}\n\n{workflow}"),
        None => told,
    }
}

/// The same for Codex, which takes each as a setting of its configuration:
/// the developer instructions, its own subagent tools taken away, and the
/// tool server as one of its servers. Codex has no setting that reads
/// developer instructions from a file, so they go on the command line, and
/// a workflow's, which run over many lines, are refused on Windows.
///
/// A session is given developer instructions wherever it has the tools:
/// where the server is named here, or where it follows a workflow, which
/// never starts without them. A script on Windows is given none, as below.
///
/// Codex starts a server with only the variables its entry names, so the
/// server is named whole wherever the session has it, with the variables
/// that say which session it serves among those passed on: an entry that
/// named only the variables, where no configuration Codex reads names the
/// server, would stop Codex from starting.
///
/// A server no configuration names is told which of its tools run without
/// asking, each by its own approval; the rest ask as the user's approval
/// policy says. One the project's configuration names keeps the approvals
/// its entry there says, which the hooks write as the same unless the user
/// chose others: Codex takes the command line over the project's file.
///
/// A Codex the command interpreter runs, a script on Windows that is not
/// npm's shim, is given neither developer instructions, which run over
/// several lines where the interpreter's line holds none, nor the server
/// its configuration already names, nor a folder's trust. It starts the
/// server from its configuration alone, so the session's calls name no
/// session, and asks about the folder itself. A Codex on Windows is
/// refused a workflow however it runs.
fn codex_workflow(ctx: &LaunchCtx, windows: bool, script: bool) -> Result<Vec<String>, String> {
    if windows && ctx.instructions.is_some() {
        return Err(CODEX_WORKFLOW_ON_WINDOWS.into());
    }
    // A JSON string is a TOML basic string as well: quoted, on one line,
    // with the same escapes.
    let text = |value: &str| serde_json::Value::from(value).to_string();
    let own = CodexStart::of(ctx.start);
    let configured = own.configured.as_deref().filter(|_| !(windows && script));
    let named = ctx.server.or(configured);
    // The profile's settings come first, so the workbench's own, given
    // after them, win where both name one.
    let mut settings = own.profile.clone();
    settings.extend(own.settings.iter().cloned());
    // A Codex the interpreter runs asks about the folder itself.
    if let Some(trust) = own.trust.as_ref().filter(|_| !(windows && script)) {
        settings.push(trust.clone());
    }
    if let Some(server) = named {
        settings.push(format!(
            "mcp_servers.{CODEX_SERVER_KEY}.command={}",
            text(&server.to_string_lossy())
        ));
        settings.push(format!("mcp_servers.{CODEX_SERVER_KEY}.args=[\"mcp\"]"));
        settings.push(format!(
            "mcp_servers.{CODEX_SERVER_KEY}.env_vars=[{}, {}, {}]",
            text(SESSION_VAR),
            text(ROLE_VAR),
            text(WAKE_VAR)
        ));
        settings.push(format!(
            "mcp_servers.{CODEX_SERVER_KEY}.{CODEX_TOOL_TIMEOUT}={CODEX_TOOL_SECONDS}"
        ));
        if ctx.server.is_some() {
            settings.extend(crate::mcp::RUN_UNASKED.iter().map(|tool| {
                format!(
                    "mcp_servers.{CODEX_SERVER_KEY}.{CODEX_TOOLS}.{tool}.{CODEX_TOOL_APPROVAL}={}",
                    text(CODEX_APPROVE)
                )
            }));
        }
    }
    if ctx.start_only {
        settings.extend(CODEX_NO_SUBAGENTS.iter().map(|setting| setting.to_string()));
    }
    if (named.is_some() || ctx.instructions.is_some()) && !(windows && script) {
        let told =
            codex_developer_instructions(ctx.orchestrator, None, ctx.wakes, ctx.instructions);
        settings.push(format!("developer_instructions={}", text(&told)));
    }
    Ok(settings
        .into_iter()
        .flat_map(|setting| ["-c".to_string(), setting])
        .collect())
}

/// Claude Code's flag for the mode a session starts in, for a mode its
/// integrated sessions offer; any other is refused.
fn claude_mode<'a>(ctx: &LaunchCtx<'a>) -> Result<Vec<&'a str>, String> {
    match ctx.mode {
        None => Ok(vec![]),
        Some(mode) if crate::claude_stream::offers_mode(mode) => {
            Ok(vec!["--permission-mode", mode])
        }
        Some(mode) => Err(format!("{mode:?} is not a mode Claude Code starts in here")),
    }
}

/// Codex's flags for the mode a session starts in: the approval policy and
/// the sandbox its integrated sessions make that mode of, with the reviewer
/// where the mode has Codex's own answer what the policy asks. Any other
/// mode is refused.
fn codex_mode(ctx: &LaunchCtx) -> Result<Vec<String>, String> {
    let Some(mode) = ctx.mode else {
        return Ok(vec![]);
    };
    let (approval, sandbox, reviewer) = crate::codex_app_server::mode_flags(mode)
        .ok_or_else(|| format!("{mode:?} is not a mode Codex runs in"))?;
    let mut flags: Vec<String> = ["--ask-for-approval", approval, "--sandbox", sandbox]
        .map(str::to_string)
        .into();
    if let Some(reviewer) = reviewer {
        flags.push("-c".into());
        flags.push(format!("approvals_reviewer=\"{reviewer}\""));
    }
    Ok(flags)
}

/// The most characters of a first prompt given on the command line where
/// it goes through the command interpreter, whose whole line holds at most
/// 8191.
pub const CMD_PROMPT_MOST: usize = 2000;

/// Whether a first prompt arrives as given on the command line through the
/// command interpreter: short, on one line, and with no character the
/// interpreter reads as its own syntax or expands.
pub fn safe_through_cmd(prompt: &str) -> bool {
    prompt.chars().count() <= CMD_PROMPT_MOST
        && !prompt.chars().any(|c| {
            matches!(
                c,
                '\r' | '\n' | '"' | '%' | '!' | '^' | '&' | '|' | '<' | '>'
            )
        })
}

/// The first prompt that names the file the whole of it was written to.
pub fn prompt_in_file(path: &Path) -> String {
    format!(
        "Your first message is in the file {}, which Chord wrote since it is too long to give here: read it whole and take it as this message.",
        path.display()
    )
}

/// The model flag and the prompt on the end of an agent's arguments. Both
/// agents take `--model`, and both take the prompt after `--`: it is the
/// agent's text, whatever it starts with, and never one of the agent's flags.
fn with_prompt<'a>(ctx: &LaunchCtx<'a>, mut args: Vec<&'a str>) -> Vec<&'a str> {
    if let Some(model) = ctx.model {
        args.extend(["--model", model]);
    }
    if let Some(prompt) = ctx.prompt {
        args.extend(["--", prompt]);
    }
    args
}

pub struct ClaudeCode;

/// A mode kept under its own id where it is kept, with a line on what it
/// lets a session do.
pub(crate) const fn said_mode(
    id: &'static str,
    label: &'static str,
    standing: u8,
    startable: bool,
    kept: bool,
    description: &'static str,
) -> PermissionMode {
    PermissionMode {
        id: Cow::Borrowed(id),
        label: Cow::Borrowed(label),
        description: Some(Cow::Borrowed(description)),
        standing,
        startable,
        kept,
        asks_first: false,
        stored_as: None,
    }
}

impl ClaudeCode {
    fn command(&self, ctx: &LaunchCtx, args: &[&str]) -> Result<Surface, String> {
        let binary = self.detect(ctx.env).ok_or_else(|| {
            "claude was not found on your PATH. Install Claude Code, or check that \
             it is on the PATH your login shell sets up."
                .to_string()
        })?;

        let mut command = program(binary, args, ctx.env)?;
        prepare(&mut command, ctx.project, ctx.env);
        name_session(&mut command, ctx);
        if let Some(dir) = ctx.config_dir {
            command.env(CLAUDE_CONFIG_VAR, dir);
        }
        for (key, value) in &ClaudeCodeStart::of(ctx.start).spending {
            command.env(key, value);
        }

        Ok(Surface::Pty(command))
    }
}

/// The variable Claude Code reads its configuration directory from.
pub const CLAUDE_CONFIG_VAR: &str = "CLAUDE_CONFIG_DIR";

/// The variable Codex reads its home from.
pub const CODEX_HOME_VAR: &str = "CODEX_HOME";

/// Puts the session's token in the agent's environment, and its role when
/// it has one. The agent passes both on to the tool server it starts, which
/// is where they are read.
pub(crate) fn name_session(command: &mut CommandBuilder, ctx: &LaunchCtx) {
    if let Some(token) = ctx.token {
        command.env(SESSION_VAR, token);
    }
    if ctx.orchestrator {
        command.env(ROLE_VAR, ORCHESTRATOR_ROLE);
    }
    if ctx.wakes {
        command.env(WAKE_VAR, WAKES);
    }
}

// Both the shell and user settings can direct a review to a provider.
fn claude_provider_var(name: &str) -> bool {
    let key = name.to_ascii_uppercase();
    if SESSION_SCOPED.contains(&key.as_str()) {
        return false;
    }
    matches!(
        key.as_str(),
        "ALL_PROXY"
            | "HTTPS_PROXY"
            | "HTTP_PROXY"
            | "NO_PROXY"
            | "CLAUDE_CODE_USE_BEDROCK"
            | "CLAUDE_CODE_USE_VERTEX"
            | "CLAUDE_CODE_USE_FOUNDRY"
            | "CLAUDE_CODE_CLIENT_CERT"
            | "CLAUDE_CODE_CLIENT_KEY_PASSPHRASE"
    ) || [
        "AWS_",
        "GOOGLE_",
        "GCLOUD_",
        "CLOUDSDK_",
        "CLOUD_ML_",
        "VERTEX_",
        "AZURE_",
        "BEDROCK_",
        "GCP_",
        "FOUNDRY_",
        "CLAUDE_CODE_OAUTH_",
        "CLAUDE_CODE_SKIP_",
    ]
    .iter()
    .any(|prefix| key.starts_with(prefix))
        || (key.starts_with("ANTHROPIC_") || key.starts_with("CLAUDE_CODE_"))
            && [
                "_URL",
                "_HOST",
                "_ENDPOINT",
                "_TOKEN",
                "_TOKEN_FILE",
                "_KEY_FILE_DESCRIPTOR",
                "_KEY",
                "_HEADERS",
                "_REGION",
                "_RESOURCE",
                "_PROJECT_ID",
                "_CREDENTIALS",
                "_AUTH",
            ]
            .iter()
            .any(|suffix| key.ends_with(suffix))
}

// A file being rewritten cannot establish that the account changed.
fn claude_provider_settings(dir: &Path) -> Option<Map<String, Value>> {
    let bytes = match std::fs::read(dir.join("settings.json")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Map::new()),
        Err(_) => return None,
    };
    let mut settings: Map<String, Value> = serde_json::from_slice(&bytes).ok()?;
    if let Some(env) = settings.get_mut("env") {
        env.as_object_mut()?
            .retain(|key, _| claude_provider_var(key));
    }
    settings.retain(|key, value| match key.as_str() {
        "env" => value.as_object().is_some_and(|vars| !vars.is_empty()),
        "apiKeyHelper"
        | "awsAuthRefresh"
        | "awsCredentialExport"
        | "gcpAuthRefresh"
        | "forceLoginMethod"
        | "forceLoginOrgUUID" => true,
        _ => false,
    });
    Some(settings)
}

impl Harness for ClaudeCode {
    fn carry(&self) -> Option<&dyn crate::carry::Carry> {
        Some(self)
    }

    fn goals(&self) -> Option<&dyn crate::goals::Engine> {
        Some(&crate::claude_goals::GOALS)
    }

    fn judge(&self) -> Option<&dyn crate::judge::Runner> {
        Some(&CLAUDE_CODE_JUDGE)
    }

    fn reviewer_models(
        &self,
        ctx: &crate::models::ModelsCtx,
        cancel: &crate::short_lived::Cancel,
    ) -> Result<Vec<String>, String> {
        claude_catalogue(ctx, cancel)
    }

    fn reviewer_login_vars(&self) -> &[&str] {
        &CLAUDE_SIGNED_IN_VARS
    }

    fn reviewer_login(&self, ctx: &AccountCtx<'_>) -> serde_json::Value {
        let dir = crate::account::harness_dir(&CLAUDE_CODE_HARNESS, ctx.home, None, ctx.vars);
        let state = read_json(&claude_state(ctx.home, ctx.vars));
        let account = &state["oauthAccount"];
        let destination: std::collections::BTreeMap<_, _> = ctx
            .vars
            .iter()
            .filter(|(name, _)| claude_provider_var(name))
            .collect();
        serde_json::json!({
            "account":account["accountUuid"],
            "organization":account["organizationUuid"],
            "destination":destination,
            "email":account["emailAddress"],
            "settings":claude_provider_settings(&dir),
        })
    }

    fn reviewer_account(&self, ctx: &AccountCtx<'_>) -> Option<serde_json::Value> {
        let login = self.reviewer_login(ctx);
        let identified = ["account", "email"]
            .into_iter()
            .any(|at| login[at].as_str().is_some_and(|id| !id.is_empty()));
        let supplied = [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ]
        .iter()
        .any(|name| ctx.vars.get(*name).is_some_and(|v| !v.is_empty()));
        ((identified || supplied) && !login["settings"].is_null()).then_some(login)
    }

    fn signed_in(&self, ctx: &AccountCtx<'_>) -> Option<bool> {
        Some(claude_signed_in(ctx.home, ctx.vars, ctx.keychain))
    }

    fn describe(&self) -> &Description {
        &CLAUDE_CODE_HARNESS
    }

    fn detect(&self, vars: &HashMap<String, String>) -> Option<PathBuf> {
        find_on_path(vars, &self.describe().binary)
    }

    fn launch(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
        let workflow = claude_workflow(ctx);
        let compaction = claude_compaction(ctx);
        let own = ClaudeCodeStart::of(ctx.start);
        let unasked = claude_unasked(own.server_file.is_some() || own.configured);
        let mut args = vec!["--session-id", session];
        args.extend(workflow.iter().map(String::as_str));
        args.extend(compaction.iter().map(String::as_str));
        args.extend(unasked.iter().map(String::as_str));
        args.extend(claude_mode(ctx)?);
        self.command(ctx, &with_prompt(ctx, args))
    }

    fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
        let workflow = claude_workflow(ctx);
        let compaction = claude_compaction(ctx);
        let own = ClaudeCodeStart::of(ctx.start);
        let unasked = claude_unasked(own.server_file.is_some() || own.configured);
        let mut args = vec!["--resume", session];
        args.extend(workflow.iter().map(String::as_str));
        args.extend(compaction.iter().map(String::as_str));
        args.extend(unasked.iter().map(String::as_str));
        args.extend(claude_mode(ctx)?);
        self.command(ctx, &with_prompt(ctx, args))
    }

    /// What its settings say of its spending and compaction under the
    /// account, in the project and where the system manages them.
    fn start(&self, ctx: &StartCtx) -> Result<Start, String> {
        let settings = match ctx.home {
            Some(home) => claude_settings(
                &crate::account::harness_dir(self.describe(), home, ctx.config_dir, ctx.vars),
                ctx.project,
            ),
            None => Vec::new(),
        };
        let compacts_as_set = claude_compacts_as_set(ctx.vars, &settings);
        Ok(Start::new(ClaudeCodeStart {
            afresh: ctx.afresh,
            compact_at: ctx.compact_at.filter(|_| !compacts_as_set),
            compacts_as_set,
            wrap_up_at: ctx.wrap_up_at.filter(|_| !compacts_as_set),
            spending: claude_spending(ctx.vars, &settings, ctx.model, ctx.cache_ttl),
            instructions_file: None,
            server_file: None,
            configured: false,
        }))
    }

    /// A workflow's instructions and the server named, each in a file of
    /// the session's own, so no line of either is on the command line, and
    /// whether its own configuration already names the server.
    fn terminal_start(&self, start: &mut Start, ctx: TerminalCtx) -> Result<(), String> {
        let Some(own) = start.get_mut::<ClaudeCodeStart>() else {
            return Ok(());
        };
        own.configured = ctx.configured.is_some();
        let (Some(text), Some(write)) = (ctx.instructions, ctx.write) else {
            return Ok(());
        };
        own.instructions_file = Some(write("md", text)?);
        if let Some(daemon) = ctx.server {
            own.server_file = Some(write("json", &claude_server_config(daemon))?);
        }
        Ok(())
    }

    fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
        Some(&crate::claude_stream::CLAUDE_STREAM)
    }

    fn records(&self) -> Option<&dyn crate::records::Records> {
        Some(&crate::claude_records::CLAUDE_CODE_RECORDS)
    }

    fn agents(&self) -> Option<&dyn crate::agents::Agents> {
        Some(&crate::agents::CLAUDE_CODE_AGENTS)
    }

    fn installer(&self) -> Option<&dyn crate::installer::Installer> {
        Some(&crate::claude_install::CLAUDE_CODE_INSTALLER)
    }

    fn limits(&self) -> Option<&dyn crate::limits::Reader> {
        Some(&crate::limits::CLAUDE_CODE_LIMITS)
    }
}

/// Codex CLI: a full-screen TUI like Claude Code, run the same way, or an
/// integrated session through its app-server. It mints its own session ids
/// and resumes by `codex resume <id>`.
pub struct Codex;

impl Codex {
    pub(crate) fn is_mcp_client(name: Option<&str>) -> bool {
        name == Some("codex-mcp-client") || name == Some(Codex.id())
    }

    fn command(&self, ctx: &LaunchCtx, args: &[&str]) -> Result<Surface, String> {
        let binary = self.detect(ctx.env).ok_or_else(|| {
            "codex was not found on your PATH. Install Codex CLI, or check that it is on \
             the PATH your login shell sets up."
                .to_string()
        })?;

        let mut command = program(binary, args, ctx.env)?;
        prepare(&mut command, ctx.project, ctx.env);
        name_session(&mut command, ctx);
        if let Some(dir) = ctx.config_dir {
            command.env(CODEX_HOME_VAR, dir);
        }

        Ok(Surface::Pty(command))
    }

    /// Refuses a session that follows a workflow on a Codex too old to name
    /// itself to its tools. A Codex whose version cannot be read is let
    /// through: its calls naming no session cost it its starts and sends,
    /// nothing more.
    fn names_itself(&self, ctx: &LaunchCtx) -> Result<(), String> {
        if ctx.instructions.is_none() {
            return Ok(());
        }
        let Some(binary) = self.detect(ctx.env) else {
            return Ok(());
        };
        match codex_version(&binary, ctx.project, ctx.env) {
            Some(version) if version < CODEX_NAMES_ITSELF => Err(CODEX_TOO_OLD.into()),
            _ => Ok(()),
        }
    }

    /// The flag that keeps the session's threads in its own process. The
    /// Codex TUI otherwise runs them in a background server shared by
    /// every TUI under the same `CODEX_HOME`, which starts the tool server
    /// and runs the hooks with the variables of the process that started
    /// it, so a session's calls and hooks would carry another session's
    /// `CHORD_SESSION`, `CHORD_ROLE` and `CHORD_WAKE`. A Codex too old for
    /// the flag refuses it, so one older than [`CODEX_NO_DAEMON`], or whose
    /// version cannot be read, is not given it.
    fn own_process(&self, ctx: &LaunchCtx) -> Option<&'static str> {
        let binary = self.detect(ctx.env)?;
        codex_version(&binary, ctx.project, ctx.env)
            .is_some_and(|version| version >= CODEX_NO_DAEMON)
            .then_some("--no-daemon")
    }

    /// Whether the Codex found is a script Windows runs through the
    /// command interpreter.
    fn script(&self, ctx: &LaunchCtx) -> bool {
        self.detect(ctx.env)
            .is_some_and(|binary| cmd_shim::through_cmd(&binary, ctx.env))
    }
}

/// A start of Codex as it is given one: its own default model, the one
/// model it names, is no model on its command line, where Codex reads it as
/// one of that name.
fn own_default<'a>(ctx: &LaunchCtx<'a>) -> LaunchCtx<'a> {
    LaunchCtx {
        model: ctx
            .model
            .filter(|model| *model != crate::workflow::HARNESS_DEFAULT),
        ..*ctx
    }
}

/// A change detector only. These claims are not authenticated.
fn reviewer_member(token: &serde_json::Value) -> Option<String> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let body = token.as_str()?.split('.').nth(1)?;
    let claims: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).ok()?).ok()?;
    let auth = &claims["https://api.openai.com/auth"];
    ["chatgpt_user_id", "user_id"]
        .into_iter()
        .find_map(|k| auth[k].as_str().filter(|s| !s.is_empty()).map(String::from))
}

impl Harness for Codex {
    fn carry(&self) -> Option<&dyn crate::carry::Carry> {
        Some(self)
    }

    fn goals(&self) -> Option<&dyn crate::goals::Engine> {
        self.integrated()?.goals()
    }

    fn judge(&self) -> Option<&dyn crate::judge::Runner> {
        Some(&crate::codex_judge::CODEX_JUDGE)
    }

    fn reviewer_models(
        &self,
        ctx: &crate::models::ModelsCtx,
        cancel: &crate::short_lived::Cancel,
    ) -> Result<Vec<String>, String> {
        Ok(codex_catalogue(ctx, Some(cancel.clone()))?
            .models
            .into_iter()
            .map(|m| m.value)
            .collect())
    }

    fn reviewer_login_vars(&self) -> &[&str] {
        &["OPENAI_API_KEY", "CODEX_API_KEY"]
    }

    fn reviewer_login(&self, ctx: &AccountCtx<'_>) -> serde_json::Value {
        let dir = crate::account::harness_dir(&CODEX_HARNESS, ctx.home, None, ctx.vars);
        let login = read_json(&dir.join("auth.json"));
        serde_json::json!({
            "mode":login["auth_mode"],
            "key":login["OPENAI_API_KEY"],
            "account":login["tokens"]["account_id"],
            "member":reviewer_member(&login["tokens"]["id_token"]),
            "destination":ctx.vars.get("OPENAI_BASE_URL"),
        })
    }

    fn reviewer_account(&self, ctx: &AccountCtx<'_>) -> Option<serde_json::Value> {
        let login = self.reviewer_login(ctx);
        let identified = login["key"].as_str().is_some_and(|key| !key.is_empty())
            || (login["member"].is_string()
                && login["account"].as_str().is_some_and(|id| !id.is_empty()));
        let supplied = self
            .reviewer_login_vars()
            .iter()
            .any(|name| ctx.vars.get(*name).is_some_and(|v| !v.is_empty()));
        (identified || supplied).then_some(login)
    }

    fn signed_in(&self, ctx: &AccountCtx<'_>) -> Option<bool> {
        codex_signed_in(ctx.home, ctx.vars)
    }

    fn signed_out_for_move(&self, dir: &Path, vars: &HashMap<String, String>) -> bool {
        // A config can select another provider, profile or credential store.
        !vars.contains_key("OPENAI_API_KEY")
            && !vars.contains_key("CODEX_API_KEY")
            && matches!(dir.join("config.toml").try_exists(), Ok(false))
            && matches!(dir.join("auth.json").try_exists(), Ok(false))
    }

    fn describe(&self) -> &Description {
        &CODEX_HARNESS
    }

    fn detect(&self, vars: &HashMap<String, String>) -> Option<PathBuf> {
        find_on_path(vars, &self.describe().binary)
    }

    fn launch(&self, ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
        let ctx = &own_default(ctx);
        let workflow = codex_workflow(ctx, cfg!(windows), self.script(ctx))?;
        self.names_itself(ctx)?;
        let mode = codex_mode(ctx)?;
        let mut args: Vec<&str> = self.own_process(ctx).into_iter().collect();
        args.extend(workflow.iter().map(String::as_str));
        args.extend(mode.iter().map(String::as_str));
        self.command(ctx, &with_prompt(ctx, args))
    }

    fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
        let ctx = &own_default(ctx);
        let workflow = codex_workflow(ctx, cfg!(windows), self.script(ctx))?;
        self.names_itself(ctx)?;
        let mode = codex_mode(ctx)?;
        let mut args = vec!["resume", session];
        args.extend(self.own_process(ctx));
        args.extend(workflow.iter().map(String::as_str));
        args.extend(mode.iter().map(String::as_str));
        self.command(ctx, &with_prompt(ctx, args))
    }

    fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
        Some(&crate::codex_app_server::CODEX_APP_SERVER)
    }

    fn records(&self) -> Option<&dyn crate::records::Records> {
        Some(&crate::codex_records::CODEX_RECORDS)
    }

    fn models(&self) -> Option<&dyn crate::models::Models> {
        Some(&CodexModels)
    }

    fn profiles(&self) -> Option<&dyn crate::profiles::Profiles> {
        Some(&crate::codex_profiles::CodexProfiles)
    }

    fn agents(&self) -> Option<&dyn crate::agents::Agents> {
        Some(&crate::agents::CODEX_AGENTS)
    }

    fn installer(&self) -> Option<&dyn crate::installer::Installer> {
        Some(&crate::codex_install::CODEX_INSTALLER)
    }

    fn limits(&self) -> Option<&dyn crate::limits::Reader> {
        Some(&crate::limits::CODEX_LIMITS)
    }

    /// The settings of the profile named, from the account's Codex home.
    fn start(&self, ctx: &StartCtx) -> Result<Start, String> {
        let profile = match ctx.profile.filter(|name| !name.is_empty()) {
            Some(name) => {
                let home = ctx.home.ok_or("there is no home folder")?;
                crate::codex_profiles::settings(
                    &crate::account::harness_dir(self.describe(), home, ctx.config_dir, ctx.vars),
                    name,
                )?
            }
            None => Vec::new(),
        };
        Ok(Start::new(CodexStart {
            profile,
            trust: None,
            configured: None,
            settings: Vec::new(),
        }))
    }

    /// The server its own configuration names, which it is told again, and
    /// the speed, the summary and the web search chosen for new sessions.
    /// A session under a profile takes those of its profile alone.
    fn terminal_start(&self, start: &mut Start, ctx: TerminalCtx) -> Result<(), String> {
        if let Some(own) = start.get_mut::<CodexStart>() {
            own.configured = ctx.configured.map(Path::to_path_buf);
            if own.profile.is_empty() {
                own.settings = crate::codex_settings::config(ctx.settings);
            }
        }
        Ok(())
    }

    /// From its rollout under the account's Codex home: the session's id,
    /// where Codex mints it, and its turns' starts and ends, with the model
    /// each runs on.
    fn watch_terminal(&self, ctx: WatchCtx) -> Option<Watch> {
        let home = crate::account::harness_dir(
            self.describe(),
            &ctx.home,
            ctx.config_dir.as_deref(),
            &crate::env::environment().vars,
        );
        Some(crate::codex::watch(ctx, home))
    }

    /// As a `-c` setting for the session, under the key Codex looks the
    /// folder up by.
    fn trust_start(&self, start: &mut Start, folder: &Path) -> bool {
        let Some(own) = start.get_mut::<CodexStart>() else {
            return false;
        };
        own.trust = Some(crate::codex_install::codex_trust_setting(folder));
        true
    }
}

/// A harness Chord does not drive, described as a third would be, for the
/// tests that show its modes are offered, fitted and kept with no edit to
/// the code that reads them.
#[cfg(test)]
pub(crate) const MADE_UP_HARNESS: Description = Description {
    id: Cow::Borrowed("gemini"),
    product: Cow::Borrowed("Gemini CLI"),
    name: Cow::Borrowed("Gemini"),
    binary: Cow::Borrowed("gemini"),
    dir_var: Cow::Borrowed("GEMINI_CLI_HOME"),
    default_dir: Cow::Borrowed(".gemini"),
    setup: crate::adapter::Setup {
        command: None,
        link: Cow::Borrowed("https://example.test/install"),
        oldest: None,
    },
    sign_in: crate::adapter::SignIn {
        terminal: Cow::Borrowed("gemini"),
        ..crate::adapter::SignIn::GENERIC
    },
    models: Cow::Borrowed(&[]),
    efforts: Cow::Borrowed(&[]),
    model_list_complete: false,
    model_prefix: Cow::Borrowed(""),
    judge_models: Cow::Borrowed(&[]),
    profiles: ProfileWords::NONE,
    agent_alias: false,
    trust_scope: None,
    goal_check: Cow::Borrowed(""),
    goal_met_checked: false,
    reads_only: ReadsOnlyHold::Edits,
    caps: Caps {
        resumable: true,
        acp: true,
        ..Caps::NONE
    },
    conversation_policies: None,
    modes: Cow::Borrowed(&[
        PermissionMode {
            asks_first: true,
            id: Cow::Borrowed("default"),
            label: Cow::Borrowed("Default"),
            standing: 1,
            startable: true,
            kept: true,
            description: None,
            stored_as: None,
        },
        said_mode(
            "auto_edit",
            "Auto edit",
            2,
            true,
            true,
            "Edits files without asking",
        ),
        said_mode("plan", "Plan", 0, true, false, "Changes nothing"),
        said_mode("yolo", "YOLO", 5, false, false, "Asks nothing"),
    ]),
};

/// The current immutable registry shared by a core's services. A snapshot
/// keeps its adapters alive independently of later publications.
#[derive(Clone, Debug)]
pub struct SharedRegistry {
    current: std::sync::Arc<RegistryCell>,
}

type RegistryCell = std::sync::RwLock<std::sync::Arc<Registry>>;

impl From<Registry> for SharedRegistry {
    fn from(registry: Registry) -> Self {
        Self::new(registry)
    }
}

impl SharedRegistry {
    pub fn new(mut registry: Registry) -> Self {
        Self {
            current: std::sync::Arc::new_cyclic(|owner| {
                registry.owner = Some(owner.clone());
                std::sync::RwLock::new(std::sync::Arc::new(registry))
            }),
        }
    }

    pub fn snapshot(&self) -> std::sync::Arc<Registry> {
        self.current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn publish(&self, mut registry: Registry) {
        registry.owner = Some(std::sync::Arc::downgrade(&self.current));
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = std::sync::Arc::new(registry);
    }
}

/// The harnesses available to one core, in the order they are offered.
/// An immutable snapshot whose clones retain the same adapters. Services
/// obtain a current snapshot from the shared owner for each operation.
#[derive(Clone)]
pub struct Registry {
    owner: Option<std::sync::Weak<RegistryCell>>,
    harnesses: Vec<std::sync::Arc<dyn Harness>>,
    manifest_hashes: std::collections::BTreeMap<String, String>,
    tool_manifests: std::collections::BTreeMap<String, String>,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("harnesses", &self.agent_ids())
            .finish()
    }
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            owner: None,
            manifest_hashes: Default::default(),
            tool_manifests: Default::default(),
            harnesses: vec![
                std::sync::Arc::new(ClaudeCode),
                std::sync::Arc::new(Codex),
                std::sync::Arc::new(crate::antigravity::Antigravity),
            ],
        }
    }
}

impl Registry {
    #[cfg(test)]
    pub(crate) fn for_test(harnesses: Vec<std::sync::Arc<dyn Harness>>) -> Self {
        Self {
            harnesses,
            ..Self::default()
        }
    }

    /// The owner's current snapshot, or this standalone registry's snapshot.
    pub fn current(&self) -> std::sync::Arc<Self> {
        self.owner
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .map(|owner| owner.read().unwrap_or_else(|e| e.into_inner()).clone())
            .unwrap_or_else(|| std::sync::Arc::new(self.clone()))
    }

    /// The built-in harnesses, then each manifest harness turned on on the
    /// machine whose home is `home`, in its file's order. One whose id is
    /// taken is left out, as the settings say.
    pub fn with_manifests(home: Option<&Path>) -> Self {
        let mut registry = Self::default();
        for (file, manifest) in home.map(crate::manifest::turned_on).unwrap_or_default() {
            let harness = crate::manifest_harness::ManifestHarness::new(&file, manifest);
            if let Err(error) = registry.register(std::sync::Arc::new(harness)) {
                eprintln!("{file}: {error}");
            }
        }
        if let Some(home) = home {
            for file in crate::manifest::found(home) {
                if let (Ok(manifest), Some(hash)) = (file.manifest, file.hash) {
                    if registry.adapter_for(&manifest.id).is_some() {
                        if let Ok(text) =
                            std::fs::read_to_string(crate::manifest::folder(home).join(&file.file))
                        {
                            if crate::manifest::hash(text.as_bytes()) == hash {
                                registry.tool_manifests.insert(file.file, text);
                            }
                        }
                        registry.manifest_hashes.insert(manifest.id, hash);
                    }
                }
            }
        }
        registry
    }

    pub(crate) fn restore_file(&self, approved: &Self, file: &str) -> Self {
        let mut next = self.clone();
        next.owner = None;
        next.harnesses.retain(|h| h.source() != Some(file));
        for h in approved
            .harnesses
            .iter()
            .filter(|h| h.source() == Some(file))
        {
            next.harnesses.push(h.clone());
            if let Some(hash) = approved.manifest_hashes.get(h.id()) {
                next.manifest_hashes
                    .insert(h.id().to_string(), hash.clone());
            }
        }
        if let Some(text) = approved.tool_manifests.get(file) {
            next.tool_manifests.insert(file.to_string(), text.clone());
        }
        next.harnesses.sort_by(|a, b| a.source().cmp(&b.source()));
        next
    }

    pub(crate) fn tool_manifests(&self) -> &std::collections::BTreeMap<String, String> {
        &self.tool_manifests
    }

    pub(crate) fn for_tools(&self, home: &Path) -> std::sync::Arc<Self> {
        if self
            .owner
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .is_some()
        {
            return self.current();
        }
        type Cached =
            std::collections::HashMap<std::path::PathBuf, (Vec<u8>, std::sync::Arc<Registry>)>;
        static CACHE: std::sync::LazyLock<std::sync::Mutex<Cached>> =
            std::sync::LazyLock::new(Default::default);
        let path = crate::home::dir(home).join("harness-registry.json");
        let Ok(bytes) = std::fs::read(&path) else {
            return self.current();
        };
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((before, registry)) = cache.get(&path) {
            if *before == bytes {
                return registry.clone();
            }
        }
        let Ok(files) =
            serde_json::from_slice::<std::collections::BTreeMap<String, (String, String)>>(&bytes)
        else {
            return self.current();
        };
        let mut registry = Self::default();
        let switches = crate::manifest::switches(home);
        for (file, (hash, text)) in files {
            let Some(stem) = file.strip_suffix(".toml") else {
                continue;
            };
            if crate::manifest::hash(text.as_bytes()) != hash
                || !(switches.on.get(stem) == Some(&hash)
                    || self.manifest_hash(stem) == Some(hash.as_str()))
            {
                continue;
            }
            let Ok(manifest) = crate::manifest::parse(&text, stem) else {
                continue;
            };
            let _ = registry.register(std::sync::Arc::new(
                crate::manifest_harness::ManifestHarness::new(&file, manifest),
            ));
        }
        let registry = std::sync::Arc::new(registry);
        cache.insert(path, (bytes, registry.clone()));
        registry
    }

    pub(crate) fn signature(&self) -> Vec<(String, Option<String>)> {
        self.adapters()
            .map(|h| {
                (
                    h.id().to_string(),
                    self.manifest_hash(h.id()).map(str::to_string),
                )
            })
            .collect()
    }

    pub(crate) fn approved_file(
        &self,
        home: &Path,
        file: &str,
        remove: bool,
    ) -> Result<Self, String> {
        let mut next = self.clone();
        next.owner = None;
        let old_ids: Vec<_> = next
            .harnesses
            .iter()
            .filter(|h| h.source() == Some(file))
            .map(|h| h.id().to_string())
            .collect();
        let found = crate::manifest::found(home)
            .into_iter()
            .find(|f| f.file == file);
        let replacement = if remove {
            None
        } else if let Some(found) = found {
            let manifest = found
                .manifest
                .as_ref()
                .map_err(|why| format!("{file}: {why}"))?;
            if crate::manifest::is_on(&crate::manifest::switches(home), &found) {
                Some((manifest.clone(), found.hash.expect("read manifest")))
            } else {
                None
            }
        } else {
            None
        };
        next.harnesses.retain(|h| h.source() != Some(file));
        next.tool_manifests.remove(file);
        for id in old_ids {
            next.manifest_hashes.remove(&id);
        }
        if let Some((manifest, hash)) = replacement {
            let id = manifest.id.clone();
            let text = std::fs::read_to_string(crate::manifest::folder(home).join(file))
                .map_err(|why| format!("{file}: {why}"))?;
            if crate::manifest::hash(text.as_bytes()) != hash {
                return Err(format!("{file}: the file changed; check it again"));
            }
            next.tool_manifests.insert(file.to_string(), text);
            next.register(std::sync::Arc::new(
                crate::manifest_harness::ManifestHarness::new(file, manifest),
            ))?;
            next.manifest_hashes.insert(id, hash);
        }
        next.harnesses.sort_by(|a, b| a.source().cmp(&b.source()));
        Ok(next)
    }

    pub(crate) fn pinned(
        &self,
        desired: &Self,
        in_use: &std::collections::HashSet<String>,
    ) -> Self {
        let mut next = desired.clone();
        next.owner = None;
        for old in self.harnesses.iter().filter(|h| in_use.contains(h.id())) {
            if let Some(file) = old.source() {
                if let Some(text) = self.tool_manifests.get(file) {
                    next.tool_manifests.insert(file.to_string(), text.clone());
                }
            }
            if let Some(at) = next.harnesses.iter().position(|h| h.id() == old.id()) {
                next.harnesses[at] = old.clone();
            } else {
                next.harnesses.push(old.clone());
            }
            if let Some(hash) = self.manifest_hashes.get(old.id()) {
                next.manifest_hashes
                    .insert(old.id().to_string(), hash.clone());
            }
        }
        next
    }

    pub(crate) fn manifest_hash(&self, id: &str) -> Option<&str> {
        self.manifest_hashes.get(id).map(String::as_str)
    }

    /// Adds a harness after the others, or names its id when already registered.
    pub fn register(&mut self, harness: std::sync::Arc<dyn Harness>) -> Result<(), String> {
        if self.adapter_for(harness.id()).is_some() {
            return Err(format!(
                "harness id {:?} is already registered",
                harness.id()
            ));
        }
        self.harnesses.push(harness);
        Ok(())
    }

    /// Every harness's adapter, in the order they are offered.
    pub fn adapters(&self) -> impl Iterator<Item = &dyn Harness> {
        self.harnesses.iter().map(|harness| harness.as_ref())
    }

    /// Every harness the workbench drives, described, in the order they are
    /// offered. What the window learns them from.
    pub fn harnesses(&self) -> Vec<Description> {
        self.adapters()
            .map(|adapter| adapter.describe().clone().with_sign_in_defaults())
            .collect()
    }

    /// The harnesses as they stand on the machine whose home is `home`: each
    /// mode's standing is what a session in it really does under the user's own
    /// settings, as its harness describes it.
    pub fn harnesses_at(&self, home: Option<&Path>) -> Vec<Description> {
        self.adapters()
            .map(|harness| harness.describe_at(home).with_sign_in_defaults())
            .collect()
    }

    /// Every harness's id, in the order they are offered.
    pub fn agent_ids(&self) -> Vec<&str> {
        self.adapters().map(|adapter| adapter.id()).collect()
    }

    /// The harnesses whose turns Chord can hear, described, in the order they
    /// are offered: the ones another session starts and a workflow names.
    pub fn heard_harnesses(&self) -> Vec<Description> {
        self.harnesses()
            .into_iter()
            .filter(|harness| harness.caps.heard)
            .collect()
    }

    /// The ids of [`Self::heard_harnesses`].
    pub fn heard_ids(&self) -> Vec<&str> {
        self.adapters()
            .filter(|adapter| adapter.caps().heard)
            .map(|adapter| adapter.id())
            .collect()
    }

    /// Why a session of `harness`, whose turns Chord cannot hear, is not
    /// started by another session nor named by a workflow.
    pub fn unheard(&self, harness: &Description) -> String {
        let described = self.heard_harnesses();
        let heard: Vec<&str> = described
            .iter()
            .map(|harness| harness.product.as_ref())
            .collect();
        let choose = match heard.split_last() {
            None => String::new(),
            Some((last, [])) => format!(" Choose {last}."),
            Some((last, rest)) => format!(" Choose {} or {last}.", rest.join(", ")),
        };
        format!(
        "Chord cannot hear when a turn of {} ends and gives it none of its tools, so no session can start it or wait on it, and a workflow cannot name it.{choose}",
        harness.product
    )
    }

    /// The agents whose sessions can run integrated: the ones whose adapter
    /// drives them in messages. Asked here alone, so the settings, the window
    /// and every start agree.
    pub fn integrated_agents(&self) -> Vec<&str> {
        self.adapters()
            .filter(|adapter| adapter.caps().integrated)
            .map(|adapter| adapter.id())
            .collect()
    }

    pub fn adapter_for(&self, id: &str) -> Option<&dyn Harness> {
        self.adapters().find(|adapter| adapter.id() == id)
    }
}

#[cfg(test)]
mod shared_registry_tests {
    use super::{Registry, SharedRegistry};

    #[test]
    fn publication_reaches_clones_without_changing_held_snapshots() {
        let owner = SharedRegistry::new(Registry::default());
        let other = owner.clone();
        let running = owner.snapshot();
        let mut next = (*running).clone();
        next.harnesses.pop();
        owner.publish(next);
        assert_eq!(running.adapters().count(), 3);
        assert_eq!(owner.snapshot().adapters().count(), 2);
        assert!(std::sync::Arc::ptr_eq(&owner.snapshot(), &other.snapshot()));
        assert!(!std::sync::Arc::ptr_eq(&running, &other.snapshot()));
    }
}

#[cfg(test)]
pub(crate) fn test_registry() -> &'static Registry {
    static REGISTRY: std::sync::LazyLock<Registry> = std::sync::LazyLock::new(Registry::default);
    &REGISTRY
}

/// The variables that sign Claude Code in without a sign-in of its own: an
/// API key, a token, or a cloud provider's credentials.
const CLAUDE_SIGNED_IN_VARS: [&str; 5] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
];

/// Whether Claude Code has credentials: a variable that signs it in, the
/// credentials file in its directory, the account its state file records,
/// or the item it keeps in the system's keychain.
fn claude_signed_in(
    home: &Path,
    vars: &HashMap<String, String>,
    keychain: &(dyn Fn(&str) -> bool + Sync),
) -> bool {
    if CLAUDE_SIGNED_IN_VARS.iter().any(|name| {
        vars.get(*name)
            .is_some_and(|value| !value.trim().is_empty())
    }) {
        return true;
    }
    if crate::account::harness_dir(&CLAUDE_CODE_HARNESS, home, None, vars)
        .join(".credentials.json")
        .is_file()
    {
        return true;
    }
    records_account(&claude_state(home, vars)) || keychain(CLAUDE_KEYCHAIN)
}

/// The file Claude Code records its login in.
fn claude_state(home: &Path, vars: &HashMap<String, String>) -> PathBuf {
    crate::claude_install::claude_json(home, None, vars)
}

/// A file's JSON, null where there is none to read.
fn read_json(path: &Path) -> serde_json::Value {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Whether Claude Code's state file records an account. The file is read as
/// it is parsed and the account is passed over, never held.
fn records_account(path: &Path) -> bool {
    #[derive(serde::Deserialize)]
    struct State {
        #[serde(rename = "oauthAccount")]
        oauth_account: Option<serde::de::IgnoredAny>,
    }
    std::fs::File::open(path)
        .ok()
        .and_then(|file| serde_json::from_reader::<_, State>(std::io::BufReader::new(file)).ok())
        .is_some_and(|state| state.oauth_account.is_some())
}

/// The keychain service Claude Code keeps its credentials under.
pub(crate) const CLAUDE_KEYCHAIN: &str = "Claude Code-credentials";

/// Whether Codex has credentials: the file its sign-in writes. Codex can be
/// set to keep them in the system's keyring instead, which is not looked
/// into, so with any store but the file it cannot be told and is None.
fn codex_signed_in(home: &Path, vars: &HashMap<String, String>) -> Option<bool> {
    let codex_home = crate::account::harness_dir(&CODEX_HARNESS, home, None, vars);
    if codex_home.join("auth.json").is_file() {
        return Some(true);
    }
    let store = std::fs::read_to_string(codex_home.join("config.toml"))
        .ok()
        .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
        .and_then(|config| {
            config
                .get("cli_auth_credentials_store")
                .and_then(|item| item.as_str())
                .map(str::to_string)
        });
    match store.as_deref() {
        None | Some("file") => Some(false),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use serde_json::json;

    #[test]
    fn alternative_credentials_do_not_mean_signed_out_for_a_move() {
        let home = Scratch::new("other-provider");
        let empty = HashMap::new();
        assert!(Codex.signed_out_for_move(home.path(), &empty));
        for key in ["OPENAI_API_KEY", "CODEX_API_KEY"] {
            let vars = HashMap::from([(key.into(), "fixture".into())]);
            assert!(!Codex.signed_out_for_move(home.path(), &vars));
        }
        std::fs::write(home.join("config.toml"), "model_provider = 'local'").unwrap();
        assert!(!Codex.signed_out_for_move(home.path(), &empty));
        std::fs::write(home.join("settings.json"), r#"{"apiKeyHelper":"fixture"}"#).unwrap();
        assert!(!ClaudeCode.signed_out_for_move(home.path(), &empty));
    }

    #[test]
    fn a_harness_names_its_profiles_exactly_when_it_has_them() {
        for description in Registry::default().harnesses() {
            let words = &description.profiles;
            assert_eq!(
                description.caps.has_profiles,
                !words.noun.is_empty(),
                "{}",
                description.id
            );
            if description.caps.has_profiles {
                assert!(words.file.contains("{name}"), "{}", description.id);
                assert!(!words.base.is_empty(), "{}", description.id);
            } else {
                assert!(
                    words.file.is_empty() && words.base.is_empty(),
                    "{}",
                    description.id
                );
            }
        }
    }

    #[test]
    fn a_registry_owns_runtime_data_and_borrows_a_part_without_leaking_it() {
        struct Reader(String);
        impl crate::limits::Reader for Reader {
            fn read(
                &self,
                _env: &HashMap<String, String>,
                _config_dir: Option<&Path>,
                _folder: &Path,
                _deadline: std::time::Instant,
            ) -> Result<crate::integrated::Event, crate::limits::Unread> {
                Err(crate::limits::Unread::failed(self.0.clone()))
            }
        }
        struct Owned {
            description: Description,
            reader: Reader,
        }
        impl Harness for Owned {
            fn describe(&self) -> &Description {
                &self.description
            }
            fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
                None
            }
            fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
                Err("no terminal".into())
            }
            fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
                self.launch(ctx, session)
            }
            fn limits(&self) -> Option<&dyn crate::limits::Reader> {
                Some(&self.reader)
            }
        }
        let owned = |product: &str| {
            let mut description = CODEX_HARNESS.clone();
            description.id = Cow::Owned(String::from("owned"));
            description.binary = Cow::Owned(String::from("owned-cli"));
            description.sign_in = SignIn {
                terminal: "owned-cli login".into(),
                ..SignIn::GENERIC
            };
            description.product = Cow::Owned(product.to_string());
            description.modes = Cow::Owned(description.modes.to_vec());
            description.modes.to_mut()[0].label = Cow::Owned(String::from("Owned mode"));
            Owned {
                description,
                reader: Reader(String::from("owned limits")),
            }
        };
        let mut registry = Registry::default();
        registry
            .register(std::sync::Arc::new(owned("Owned CLI")))
            .unwrap();
        let error = registry
            .register(std::sync::Arc::new(owned("Duplicate")))
            .unwrap_err();
        assert!(error.contains("owned"), "{error}");
        for descriptions in [registry.harnesses(), registry.harnesses_at(None)] {
            let description = descriptions
                .iter()
                .find(|description| description.id == "owned")
                .unwrap();
            assert_eq!(description.sign_in.setup_command, "owned-cli");
            assert_eq!(description.sign_in.hint, SignIn::GENERIC.hint);
        }
        let harness = registry.adapter_for("owned").unwrap();
        assert_eq!(harness.describe().product, "Owned CLI");
        assert_eq!(harness.describe().modes[0].label, "Owned mode");
        let error = harness
            .limits()
            .unwrap()
            .read(
                &HashMap::new(),
                None,
                Path::new("."),
                std::time::Instant::now(),
            )
            .unwrap_err();
        assert_eq!(error, crate::limits::Unread::failed("owned limits"));
    }

    #[test]
    fn workflow_presets_follow_the_first_heard_harness_and_its_tiers() {
        struct Described(Description);
        impl Harness for Described {
            fn describe(&self) -> &Description {
                &self.0
            }
            fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
                None
            }
            fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
                Err("unused".into())
            }
            fn resume(&self, ctx: &LaunchCtx, id: &str) -> Result<Surface, String> {
                self.launch(ctx, id)
            }
        }
        let mut description = MADE_UP_HARNESS.clone();
        description.caps.heard = true;
        description.models = vec![
            crate::models::ModelEntry {
                id: "big".into(),
                label: "Big".into(),
                tier: Some(0),
            },
            crate::models::ModelEntry {
                id: "review".into(),
                label: "Review".into(),
                tier: Some(1),
            },
            crate::models::ModelEntry {
                id: "work".into(),
                label: "Work".into(),
                tier: Some(2),
            },
        ]
        .into();
        let mut quiet = MADE_UP_HARNESS.clone();
        quiet.id = "quiet".into();
        let registry = Registry {
            harnesses: vec![
                std::sync::Arc::new(Described(quiet)),
                std::sync::Arc::new(Described(description)),
            ],
            ..Registry::default()
        };
        let defaults = crate::workflow::Workflows::for_registry(&registry);
        assert_eq!(defaults.list[0].orchestrator.agent, "gemini");
        assert_eq!(defaults.list[0].orchestrator.model, "big");
        assert_eq!(defaults.list[0].steps[0].models()[0].model, "work");
        assert_eq!(defaults.list[0].steps[1].models()[0].model, "review");
        let agent = crate::agents::find(&registry, &[], "Reviewer").unwrap();
        assert_eq!(agent.model.unwrap().model, "review");
        let home = Scratch::new("described-settings-defaults");
        let store = crate::settings::Store::with_registry(
            &home,
            std::sync::Arc::new(crate::events::testing::Recorder::default()),
            registry.clone(),
        );
        assert_eq!(store.load().settings.workflows, defaults);
        assert_eq!(
            store.set(&json!({ "notesOn": false })).unwrap().workflows,
            defaults
        );

        let codex = Registry {
            harnesses: vec![std::sync::Arc::new(Codex)],
            ..Registry::default()
        };
        assert_eq!(
            crate::workflow::Workflows::for_registry(&codex).list[0]
                .orchestrator
                .model,
            "default"
        );
    }

    #[test]
    fn a_harness_providing_carry_round_trips_a_conversation_through_the_contract() {
        use crate::carry::{
            read_regular_under, CanPlace, Carried, CarriedFile, Carry, CarryCtx, Content,
            Conversation, Entry, Error, Growth, Origin, Placed, Platform, Receipt, RelativePath,
            TakenOut, Target, Version,
        };

        struct ToyCarry(Version);

        fn valid_id(raw: &str) -> Result<&str, Error> {
            let ok = !raw.is_empty()
                && !raw.starts_with('-')
                && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
            ok.then_some(raw).ok_or_else(|| Error::InvalidPath {
                path: raw.into(),
                reason: "invalid conversation id".into(),
            })
        }

        impl Carry for ToyCarry {
            fn conversation(
                &self,
                ctx: &CarryCtx,
                session: &str,
                _folder: &Path,
            ) -> Result<Conversation, Error> {
                let id = valid_id(session)?;
                if !ctx.account_dir.join(format!("{id}.log")).is_file() {
                    return Err(Error::NotFound(format!("{id} not found")));
                }
                Ok(Conversation::new(1, json!(id)))
            }

            fn version(&self, _ctx: &CarryCtx) -> Result<Version, Error> {
                Ok(self.0.clone())
            }

            fn can_place(&self, from: &Version, here: &Version) -> CanPlace {
                if from.format != here.format {
                    CanPlace::No("incompatible format".into())
                } else {
                    CanPlace::Yes
                }
            }

            fn take_out(&self, ctx: &CarryCtx, conv: &Conversation) -> Result<TakenOut, Error> {
                let id = valid_id(conv.data().as_str().unwrap_or(""))?;
                Ok(TakenOut {
                    root: ctx.account_dir.to_path_buf(),
                    entries: vec![
                        Entry {
                            path: RelativePath::new(format!("{id}.log"))?,
                            growth: Growth::Append,
                            content: Content::File,
                        },
                        Entry {
                            path: RelativePath::new(format!("{id}.snap"))?,
                            growth: Growth::Replace,
                            content: Content::Bytes(b"snap".to_vec()),
                        },
                    ],
                })
            }

            fn place(
                &self,
                ctx: &CarryCtx,
                carried: &Carried,
                _from: &Origin,
                _to: &Target,
                record_receipt: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
            ) -> Result<Placed, Error> {
                carried.check_unique_paths()?;
                let id = valid_id(carried.conversation.data().as_str().unwrap_or(""))?;
                let allowed = [format!("{id}.log"), format!("{id}.snap")];
                for file in &carried.files {
                    if !allowed.iter().any(|ok| ok == file.path.as_str()) {
                        return Err(Error::InvalidPath {
                            path: file.path.as_str().into(),
                            reason: "path is outside this conversation".into(),
                        });
                    }
                }
                let log = &carried.files[0];
                let dest = log.path.join_under(ctx.account_dir);
                let previous = if dest.exists() {
                    let local = read_regular_under(ctx.account_dir, &log.path)?;
                    if !log.bytes.starts_with(&local) {
                        return Err(Error::Conflict("local conversation diverged".into()));
                    }
                    Some(String::from_utf8_lossy(&local).into_owned())
                } else {
                    None
                };
                let receipt = Receipt::new(
                    1,
                    json!({ "file": log.path.as_str(), "len": log.bytes.len(), "prev": previous }),
                );
                record_receipt(&receipt)?;
                std::fs::write(&dest, &log.bytes).map_err(|e| Error::io("write", e))?;
                Ok(Placed {
                    conversation: carried.conversation.clone(),
                    session: id.into(),
                    receipt,
                })
            }

            fn unplace(&self, ctx: &CarryCtx, receipt: &Receipt) -> Result<(), Error> {
                let path = receipt.data()["file"].as_str().unwrap_or_default();
                let expected = receipt.data()["len"].as_u64().unwrap_or(0) as usize;
                let dest = RelativePath::new(path)?.join_under(ctx.account_dir);
                if std::fs::read(&dest).is_ok_and(|b| b.len() > expected) {
                    return Ok(());
                }
                match receipt.data()["prev"].as_str() {
                    Some(old) => std::fs::write(&dest, old).map_err(|e| Error::io("restore", e))?,
                    None if dest.exists() => {
                        std::fs::remove_file(&dest).map_err(|e| Error::io("remove", e))?
                    }
                    None => {}
                }
                Ok(())
            }
        }

        struct ToyHarness(Description, ToyCarry);
        impl Harness for ToyHarness {
            fn describe(&self) -> &Description {
                &self.0
            }
            fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
                None
            }
            fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
                Err("no terminal".into())
            }
            fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
                self.launch(ctx, session)
            }
            fn carry(&self) -> Option<&dyn Carry> {
                Some(&self.1)
            }
        }

        let mut description = MADE_UP_HARNESS.clone();
        description.id = Cow::Borrowed("carrier");
        description.caps.carries = true;
        let mut registry = Registry::default();
        registry
            .register(std::sync::Arc::new(ToyHarness(
                description,
                ToyCarry(Version::new("2.0.0")),
            )))
            .unwrap();

        let harness = registry.adapter_for("carrier").unwrap();
        assert!(harness.caps().carries);
        let carry = harness.carry().unwrap();

        let (origin_dir, target_dir) = (Scratch::new("carry-a"), Scratch::new("carry-b"));
        let vars = HashMap::new();
        let origin_ctx = CarryCtx {
            account_dir: origin_dir.path(),
            state_dir: &crate::scratch::Scratch::new("carry-state"),
            vars: &vars,
        };
        let target_ctx = CarryCtx {
            account_dir: target_dir.path(),
            state_dir: &crate::scratch::Scratch::new("carry-state"),
            vars: &vars,
        };

        std::fs::write(origin_dir.join("conv-1.log"), b"t1\nt2\n").unwrap();
        let conv = carry
            .conversation(&origin_ctx, "conv-1", Path::new("/p"))
            .unwrap();
        let version = carry.version(&origin_ctx).unwrap();
        assert_eq!(carry.can_place(&version, &version), CanPlace::Yes);

        let taken = carry.take_out(&origin_ctx, &conv).unwrap();
        let files = taken
            .entries
            .iter()
            .map(|e| CarriedFile {
                path: e.path.clone(),
                bytes: match &e.content {
                    Content::File => read_regular_under(&taken.root, &e.path).unwrap(),
                    Content::Bytes(bytes) => bytes.clone(),
                },
            })
            .collect();
        let carried = Carried {
            conversation: conv,
            version,
            files,
        };
        let origin = Origin {
            project_root: "/Users/sam/chord".into(),
            folder: "/Users/sam/chord".into(),
            home: "/Users/sam".into(),
            platform: Platform::Macos,
        };
        let target = Target {
            project_root: PathBuf::from("/home/alex/chord"),
            folder: PathBuf::from("/home/alex/chord"),
            home: PathBuf::from("/home/alex"),
            platform: Platform::Linux,
            agreed: Vec::new(),
        };

        // Untrusted path outside the allow-list is refused before writing or recording a receipt.
        let mut bad = carried.clone();
        bad.files.push(CarriedFile {
            path: RelativePath::new("settings.json").unwrap(),
            bytes: b"{}".to_vec(),
        });
        assert!(matches!(
            carry.place(&target_ctx, &bad, &origin, &target, &mut |_| Ok(())),
            Err(Error::InvalidPath { .. })
        ));
        assert!(!target_dir.join("settings.json").exists());

        // Older local prefix is replaced after recording the receipt, and restored by unplace.
        std::fs::write(target_dir.join("conv-1.log"), b"t1\n").unwrap();
        let mut receipt_before_write = false;
        let placed = carry
            .place(&target_ctx, &carried, &origin, &target, &mut |_| {
                receipt_before_write =
                    std::fs::read(target_dir.join("conv-1.log")).unwrap() == b"t1\n";
                Ok(())
            })
            .unwrap();
        assert!(receipt_before_write);
        assert_eq!(
            std::fs::read(target_dir.join("conv-1.log")).unwrap(),
            b"t1\nt2\n"
        );
        carry.unplace(&target_ctx, &placed.receipt).unwrap();
        assert_eq!(
            std::fs::read(target_dir.join("conv-1.log")).unwrap(),
            b"t1\n"
        );

        // A grown conversation is left untouched by unplace and refused by place as a conflict.
        let placed = carry
            .place(&target_ctx, &carried, &origin, &target, &mut |_| Ok(()))
            .unwrap();
        std::fs::write(target_dir.join("conv-1.log"), b"t1\nt2\nt3\n").unwrap();
        carry.unplace(&target_ctx, &placed.receipt).unwrap();
        assert_eq!(
            std::fs::read(target_dir.join("conv-1.log")).unwrap(),
            b"t1\nt2\nt3\n"
        );
        assert!(matches!(
            carry.place(&target_ctx, &carried, &origin, &target, &mut |_| Ok(())),
            Err(Error::Conflict(_))
        ));
    }

    #[test]
    fn the_agents_that_run_integrated_are_the_ones_whose_adapter_drives_them() {
        let registry = crate::adapter::Registry::default();
        assert_eq!(
            registry.integrated_agents(),
            vec!["claude-code", "codex", "antigravity"]
        );
        for id in registry.integrated_agents() {
            assert!(
                registry.adapter_for(id).unwrap().integrated().is_some(),
                "{id}"
            );
        }
    }

    fn vars_with_path(dir: &Path) -> HashMap<String, String> {
        HashMap::from([("PATH".to_string(), dir.to_string_lossy().to_string())])
    }

    /// The settings that let each tool of [`crate::mcp::RUN_UNASKED`] run
    /// without asking, as the command line gives them.
    fn tool_approvals() -> Vec<String> {
        crate::mcp::RUN_UNASKED
            .iter()
            .flat_map(|tool| {
                [
                    "-c".to_string(),
                    format!("mcp_servers.chord.tools.{tool}.approval_mode=\"approve\""),
                ]
            })
            .collect()
    }

    /// A Claude Code command line without the rules that let the server's
    /// own tools run unasked, which it holds once, in one piece.
    fn unasked_dropped(args: &[String]) -> Vec<String> {
        let rules = claude_unasked(true);
        let at = args
            .windows(rules.len())
            .position(|held| held == rules.as_slice())
            .unwrap_or_else(|| panic!("no rules in {args:?}"));
        let rest = [&args[..at], &args[at + rules.len()..]].concat();
        assert!(!rest.iter().any(|arg| arg == "--allowedTools"), "{args:?}");
        rest
    }

    fn fake_claude(label: &str) -> Scratch {
        let dir = Scratch::new(label);
        let bin = dir.join("claude");
        crate::executable::write(&bin, b"#!/bin/sh\n").unwrap();
        dir
    }

    /// The harnesses as the core describes them, which the window's fake
    /// core is held to as well.
    const DESCRIBED: &str = include_str!("../../../../tests/fixtures/harnesses.json");

    #[test]
    fn generic_sign_in_defaults_to_the_described_binary_without_a_slash_command() {
        let description = Description {
            binary: Cow::Owned("custom-cli".to_string()),
            sign_in: SignIn::GENERIC,
            ..MADE_UP_HARNESS
        }
        .with_sign_in_defaults();
        let sign_in = description.sign_in;
        assert_eq!(sign_in.setup_command, "custom-cli");
        let explicit = Description {
            sign_in: SignIn {
                setup_command: "custom-cli setup".into(),
                ..SignIn::GENERIC
            },
            ..MADE_UP_HARNESS
        }
        .with_sign_in_defaults();
        assert_eq!(explicit.sign_in.setup_command, "custom-cli setup");
        assert_eq!(sign_in.hint, SignIn::GENERIC.hint);
        assert_eq!(sign_in.page, SignIn::GENERIC.page);
        assert_eq!(sign_in.setup_hint, SignIn::GENERIC.setup_hint);
        assert_eq!(sign_in.no_plan, "This account has no plan limits to show. A login with an API key or a cloud provider has none.");
        assert!(sign_in.terminal.is_empty());
        assert!(sign_in.browser.is_empty());
        assert!(sign_in.status.is_empty());
        assert!(!sign_in.one_at_a_time);
    }

    #[test]
    fn each_harness_is_described_by_its_adapter() {
        let registry = crate::adapter::Registry::default();
        assert_eq!(
            registry.agent_ids(),
            vec!["claude-code", "codex", "antigravity"]
        );
        let described = serde_json::to_value(registry.harnesses()).unwrap();
        let mut fixed: Value = serde_json::from_str(DESCRIBED).unwrap();
        // Antigravity CLI's hooks are not installed on Windows, so its
        // turns are not heard there.
        if cfg!(windows) {
            fixed[2]["caps"]["heard"] = Value::Bool(false);
        }
        if cfg!(windows) {
            fixed[0]["setup"]["command"] = "irm https://claude.ai/install.ps1 | iex".into();
        }
        if cfg!(target_os = "macos") {
            fixed[2]["setup"]["command"] = "brew install --cask antigravity-cli".into();
            // An Antigravity CLI account is a home of its own on macOS.
            fixed[2]["dirVar"] = "HOME".into();
        }
        assert_eq!(described, fixed);
        // The rest of what a description says of its parts, the
        // conformance suite holds every harness to.
        for adapter in registry.adapters() {
            let unheard_here = cfg!(windows) && adapter.id() == "antigravity";
            assert_eq!(
                adapter.caps().heard,
                adapter.installer().is_some() && !unheard_here,
                "{}",
                adapter.id()
            );
        }
    }

    #[test]
    fn only_a_harness_whose_turns_are_heard_is_offered_to_another_session() {
        let registry = crate::adapter::Registry::default();
        if cfg!(windows) {
            assert_eq!(registry.heard_ids(), vec!["claude-code", "codex"]);
            assert!(registry
                .unheard(&crate::antigravity::ANTIGRAVITY_HARNESS)
                .ends_with("Choose Claude Code or Codex."));
            return;
        }
        assert_eq!(
            registry.heard_ids(),
            vec!["claude-code", "codex", "antigravity"]
        );
        assert_eq!(
            registry.unheard(&MADE_UP_HARNESS),
            "Chord cannot hear when a turn of Gemini CLI ends and gives it none of its tools, so no session can start it or wait on it, and a workflow cannot name it. Choose Claude Code, Codex or Antigravity CLI."
        );
    }

    #[test]
    fn a_harness_that_says_nothing_of_its_terminal_or_cache_gets_none_of_it() {
        let caps = MADE_UP_HARNESS.caps;
        assert!(!caps.draws_turn_bullets && !caps.asks_before_start);
        assert_eq!(caps.quit_presses, 0);
        assert_eq!(caps.cold_after_minutes, None);
        assert_eq!(caps.started_cold_after_minutes, None);
    }

    #[test]
    fn resolves_by_id() {
        let registry = crate::adapter::Registry::default();
        assert!(registry.adapter_for("claude-code").is_some());
        assert!(registry.adapter_for("codex").is_some());
        assert!(registry.adapter_for("antigravity").is_some());
        assert!(registry.adapter_for("some-other-agent").is_none());
        for id in ["claude-code", "codex", "antigravity"] {
            assert_eq!(registry.adapter_for(id).unwrap().id(), id);
        }
    }

    #[test]
    fn codex_mints_its_own_ids_and_resumes_by_subcommand() {
        assert!(ClaudeCode.takes_id());
        assert!(!Codex.takes_id());

        let dir = Scratch::new("adapter-codex");
        let bin = dir.join("codex");
        crate::executable::write(&bin, b"#!/bin/sh\n").unwrap();
        let vars = vars_with_path(&dir);
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let Surface::Pty(resumed) = Codex.resume(&ctx, "abc").unwrap();
        let argv: Vec<String> = resumed
            .get_argv()
            .iter()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        assert_eq!(&argv[1..], ["resume", "abc"]);
        let Surface::Pty(fresh) = Codex.launch(&ctx, "ignored").unwrap();
        assert_eq!(fresh.get_argv().len(), 1, "no id is handed to codex");
    }

    /// A Codex that takes `--no-daemon` is started and resumed with it, so
    /// its threads run in the session's own process with the session's
    /// variables. One too old for the flag, or whose version cannot be
    /// read, is started without it.
    #[cfg(unix)]
    #[test]
    fn codex_runs_its_threads_in_its_own_process_where_it_can() {
        for (says, flag) in [
            ("codex-cli 0.173.0", true),
            ("codex-cli 0.156.0", true),
            ("codex-cli 0.155.0", false),
            ("", false),
        ] {
            let dir = Scratch::new("adapter-codex-daemon");
            let bin = dir.join("codex");
            crate::executable::write(&bin, format!("#!/bin/sh\necho '{says}'\n").as_bytes())
                .unwrap();
            let vars = vars_with_path(&dir);
            let ctx = LaunchCtx {
                project: Path::new("/tmp"),
                env: &vars,
                config_dir: None,
                session: None,
                token: None,
                prompt: None,
                model: None,
                effort: None,
                mode: None,
                orchestrator: false,
                instructions: None,
                start_only: false,
                server: None,
                wakes: false,
                start: &crate::adapter::NO_START,
            };
            let argv = |surface: Surface| {
                let Surface::Pty(command) = surface;
                command
                    .get_argv()
                    .iter()
                    .map(|arg| arg.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
            };
            let own: &[&str] = if flag { &["--no-daemon"] } else { &[] };
            assert_eq!(argv(Codex.launch(&ctx, "").unwrap())[1..], *own, "{says}");
            assert_eq!(
                argv(Codex.resume(&ctx, "abc").unwrap())[1..],
                [&["resume", "abc"][..], own].concat(),
                "{says}"
            );
        }
    }

    /// A Codex whose version cannot be read is asked once, like one whose
    /// version can, until the binary changes.
    #[cfg(unix)]
    #[test]
    fn a_codex_that_gives_no_version_is_asked_once() {
        let dir = Scratch::new("adapter-codex-no-version");
        let bin = dir.join("codex");
        let asked = dir.join("asked");
        let script = format!("#!/bin/sh\necho once >> '{}'\n", asked.display());
        crate::executable::write(&bin, script.as_bytes()).unwrap();
        let vars = vars_with_path(&dir);
        assert_eq!(codex_version(&bin, &dir, &vars), None);
        assert_eq!(codex_version(&bin, &dir, &vars), None);
        assert_eq!(std::fs::read_to_string(&asked).unwrap(), "once\n");
    }

    /// A Codex that does not answer in time is asked again, not remembered
    /// as one that gives no version.
    #[cfg(unix)]
    #[test]
    fn a_codex_that_does_not_answer_in_time_is_asked_again() {
        let dir = Scratch::new("adapter-codex-slow-version");
        let bin = dir.join("codex");
        let script = r#"#!/bin/sh
if [ -f answer ]; then
    echo 'codex-cli 0.169.0'
else
    exec /bin/sleep 300
fi
"#;
        crate::executable::write(&bin, script.as_bytes()).unwrap();
        let vars = vars_with_path(&dir);
        let first = codex_version_within(&bin, &dir, &vars, std::time::Duration::from_millis(100));
        assert_eq!(first, None);

        // The same binary can answer the next probe without changing its cache key.
        std::fs::write(dir.join("answer"), "").unwrap();
        let second = codex_version_within(&bin, &dir, &vars, std::time::Duration::from_secs(60));
        assert_eq!(second, Some((0, 169, 0)));
    }

    #[test]
    fn reports_what_claude_code_can_do() {
        let caps = ClaudeCode.caps();
        assert!(caps.resumable);
        assert!(caps.titles);
        assert!(!caps.acp, "phase 5 turns this on, not before");
    }

    #[test]
    fn a_first_prompt_follows_the_flags_and_cannot_be_one() {
        let dir = Scratch::new("adapter-prompt");
        for name in ["claude", "codex"] {
            let bin = dir.join(name);
            crate::executable::write(&bin, "#!/bin/sh\n").unwrap();
        }
        let vars = vars_with_path(&dir);
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: Some("abc"),
            token: None,
            prompt: Some("--dangerously-skip-permissions and fix it"),
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let argv = |surface: Surface| {
            let Surface::Pty(command) = surface;
            command
                .get_argv()
                .iter()
                .map(|arg| arg.to_string_lossy().to_string())
                .collect::<Vec<_>>()
        };
        let claude = argv(ClaudeCode.launch(&ctx, "abc").unwrap());
        assert_eq!(
            &claude[1..],
            [
                "--session-id",
                "abc",
                "--",
                "--dangerously-skip-permissions and fix it"
            ]
        );
        let codex = argv(Codex.launch(&ctx, "").unwrap());
        assert_eq!(
            &codex[1..],
            ["--", "--dangerously-skip-permissions and fix it"]
        );
    }

    #[test]
    fn an_account_s_directory_reaches_each_agent_as_its_own_variable() {
        let dir = Scratch::new("adapter-account");
        for name in ["claude", "codex"] {
            let bin = dir.join(name);
            crate::executable::write(&bin, "#!/bin/sh\n").unwrap();
        }
        let vars = vars_with_path(&dir);
        let own = Path::new("/home/ada/.claude-work");
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: Some(own),
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let Surface::Pty(claude) = ClaudeCode.launch(&ctx, "abc").unwrap();
        assert_eq!(claude.get_env(CLAUDE_CONFIG_VAR), Some(own.as_os_str()));
        assert!(claude.get_env(CODEX_HOME_VAR).is_none());
        let Surface::Pty(codex) = Codex.launch(&ctx, "").unwrap();
        assert_eq!(codex.get_env(CODEX_HOME_VAR), Some(own.as_os_str()));
        assert!(codex.get_env(CLAUDE_CONFIG_VAR).is_none());

        // Without one, neither variable is set by the workbench.
        let ctx = LaunchCtx {
            config_dir: None,
            ..ctx
        };
        let Surface::Pty(claude) = ClaudeCode.launch(&ctx, "abc").unwrap();
        assert!(claude.get_env(CLAUDE_CONFIG_VAR).is_none());
    }

    #[test]
    fn the_model_goes_on_the_command_line_before_the_prompt_for_a_launch_and_a_resume() {
        let dir = Scratch::new("adapter-model");
        for name in ["claude", "codex"] {
            let bin = dir.join(name);
            crate::executable::write(&bin, "#!/bin/sh\n").unwrap();
        }
        let vars = vars_with_path(&dir);
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: Some("abc"),
            token: None,
            prompt: Some("Go on with the cache test"),
            model: Some("sonnet"),
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let argv = |surface: Surface| {
            let Surface::Pty(command) = surface;
            command
                .get_argv()
                .iter()
                .map(|arg| arg.to_string_lossy().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            &argv(ClaudeCode.launch(&ctx, "abc").unwrap())[1..],
            [
                "--session-id",
                "abc",
                "--model",
                "sonnet",
                "--",
                "Go on with the cache test"
            ]
        );
        assert_eq!(
            &argv(ClaudeCode.resume(&ctx, "abc").unwrap())[1..],
            [
                "--resume",
                "abc",
                "--model",
                "sonnet",
                "--",
                "Go on with the cache test"
            ]
        );
        assert_eq!(
            &argv(Codex.launch(&ctx, "").unwrap())[1..],
            ["--model", "sonnet", "--", "Go on with the cache test"]
        );
        assert_eq!(
            &argv(Codex.resume(&ctx, "abc").unwrap())[1..],
            [
                "resume",
                "abc",
                "--model",
                "sonnet",
                "--",
                "Go on with the cache test"
            ]
        );
    }

    #[test]
    fn a_resume_starts_in_the_mode_named_as_each_agent_spells_it_and_never_in_another() {
        let dir = Scratch::new("adapter-mode");
        for name in ["claude", "codex"] {
            let bin = dir.join(name);
            crate::executable::write(&bin, "#!/bin/sh\n").unwrap();
        }
        let vars = vars_with_path(&dir);
        let with = |mode| LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: Some("abc"),
            token: None,
            prompt: None,
            model: Some("sonnet"),
            mode: Some(mode),
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let argv = |surface: Surface| {
            let Surface::Pty(command) = surface;
            command
                .get_argv()
                .iter()
                .map(|arg| arg.to_string_lossy().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            &argv(ClaudeCode.resume(&with("default"), "abc").unwrap())[1..],
            [
                "--resume",
                "abc",
                "--permission-mode",
                "default",
                "--model",
                "sonnet"
            ]
        );
        assert_eq!(
            &argv(Codex.resume(&with("read-only"), "abc").unwrap())[1..],
            [
                "resume",
                "abc",
                "--ask-for-approval",
                "on-request",
                "--sandbox",
                "read-only",
                "--model",
                "sonnet"
            ]
        );
        // Bypassing permissions, a mode of the other agent's or anything a
        // session cannot switch to is refused rather than passed on.
        for mode in [
            "bypassPermissions",
            "read-only",
            "--dangerously-skip-permissions",
        ] {
            assert!(ClaudeCode.resume(&with(mode), "abc").is_err(), "{mode}");
        }
        for mode in ["acceptEdits", "danger-full-access", "-c x=y"] {
            assert!(Codex.resume(&with(mode), "abc").is_err(), "{mode}");
        }
    }

    #[test]
    fn a_session_under_a_workflow_is_told_it_and_delegates_only_through_start() {
        let dir = Scratch::new("adapter-workflow");
        for name in ["claude", "codex"] {
            let bin = dir.join(name);
            crate::executable::write(&bin, "#!/bin/sh\n").unwrap();
        }
        let vars = vars_with_path(&dir);
        let server = Path::new("/home/ada/.chord/bin/chord-remote");
        let told = Path::new("/home/ada/.chord/sessions/abc.md");
        let named = Path::new("/home/ada/.chord/sessions/abc.json");
        let claude = |afresh: bool, instructions: bool, server: bool| {
            Start::new(ClaudeCodeStart {
                afresh,
                instructions_file: instructions.then(|| told.to_path_buf()),
                server_file: server.then(|| named.to_path_buf()),
                ..Default::default()
            })
        };
        let given = claude(false, true, true);
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: Some("abc"),
            token: None,
            prompt: Some("Fix the flaky test"),
            model: Some("fable"),
            mode: None,
            orchestrator: true,
            instructions: Some("1. Direct the work.\n2. Say \"done\"."),
            start_only: true,
            server: Some(server),
            wakes: false,
            effort: None,
            start: &given,
        };
        let argv = |surface: Surface| {
            let Surface::Pty(command) = surface;
            command
                .get_argv()
                .iter()
                .map(|arg| arg.to_string_lossy().to_string())
                .collect::<Vec<_>>()
        };
        // Claude Code reads the server and the instructions from the
        // session's files, so nothing on its command line has a line break
        // or a quote for a command interpreter to cut at.
        let claude_after = |first: &str| {
            [
                first,
                "abc",
                "--mcp-config",
                "/home/ada/.chord/sessions/abc.json",
                "--disallowedTools",
                "Agent",
                "Workflow",
                "SendMessage",
                "ListAgents",
                "RemoteTrigger",
                "--append-system-prompt-file",
                "/home/ada/.chord/sessions/abc.md",
                "--model",
                "fable",
                "--",
                "Fix the flaky test",
            ]
            .map(str::to_string)
            .to_vec()
        };
        let launched = argv(ClaudeCode.launch(&ctx, "abc").unwrap());
        assert_eq!(
            unasked_dropped(&launched)[1..],
            claude_after("--session-id")
        );
        assert!(launched.iter().all(|arg| !arg.contains(['\n', '"'])));
        assert_eq!(
            unasked_dropped(&argv(ClaudeCode.resume(&ctx, "abc").unwrap()))[1..],
            claude_after("--resume")
        );
        assert_eq!(
            claude_server_config(server),
            format!(
                r#"{{"mcpServers":{{"chord":{{"args":["mcp"],"command":"{}","type":"stdio"}}}}}}"#,
                server.display()
            )
        );

        // What the tool server tells an orchestrator, then the workflow's
        // instructions, as one TOML string on one line. What the server says
        // holds nothing such a string escapes, so it goes in as it is, and
        // the workflow's line breaks and quotes are escaped.
        assert!(
            !crate::mcp::for_codex(crate::mcp::ORCHESTRATOR_INSTRUCTIONS)
                .contains(['"', '\\', '\n'])
        );
        let directed = format!(
            r#"developer_instructions="{}\n\n1. Direct the work.\n2. Say \"done\".""#,
            crate::mcp::for_codex(crate::mcp::ORCHESTRATOR_INSTRUCTIONS)
        );
        let codex_settings = [
            vec![
                "-c".to_string(),
                format!("mcp_servers.chord.command=\"{}\"", server.display()),
                "-c".to_string(),
                "mcp_servers.chord.args=[\"mcp\"]".to_string(),
                "-c".to_string(),
                "mcp_servers.chord.env_vars=[\"CHORD_SESSION\", \"CHORD_ROLE\", \"CHORD_WAKE\"]"
                    .to_string(),
                "-c".to_string(),
                "mcp_servers.chord.tool_timeout_sec=1860".to_string(),
            ],
            tool_approvals(),
            vec![
                "-c".to_string(),
                "features.multi_agent=false".to_string(),
                "-c".to_string(),
                "features.multi_agent_v2.disable_native_tools=true".to_string(),
                "-c".to_string(),
                directed.clone(),
            ],
        ]
        .concat();
        assert_eq!(codex_workflow(&ctx, false, false).unwrap(), codex_settings);
        let tail = ["--model", "fable", "--", "Fix the flaky test"].map(str::to_string);
        if !cfg!(windows) {
            assert_eq!(
                argv(Codex.launch(&ctx, "").unwrap())[1..],
                [codex_settings.to_vec(), tail.to_vec()].concat()
            );
            assert_eq!(
                argv(Codex.resume(&ctx, "abc").unwrap())[1..],
                [
                    vec!["resume".to_string(), "abc".to_string()],
                    codex_settings.to_vec(),
                    tail.to_vec()
                ]
                .concat()
            );
        }
        // On Windows the instructions would be cut at their first line, and
        // the refusal names the way that keeps the workflow on Codex.
        assert_eq!(
            codex_workflow(&ctx, true, false).unwrap_err(),
            CODEX_WORKFLOW_ON_WINDOWS
        );
        assert!(CODEX_WORKFLOW_ON_WINDOWS
            .contains("Set Codex to run integrated in the settings' Sessions tab"));

        // With its own tools left alone and the server already configured,
        // the session is told the workflow and nothing else changes.
        let unnamed = claude(false, true, false);
        let ctx = LaunchCtx {
            start_only: false,
            server: None,
            effort: None,
            start: &unnamed,
            model: None,
            mode: None,
            prompt: None,
            ..ctx
        };
        assert_eq!(
            argv(ClaudeCode.launch(&ctx, "abc").unwrap())[1..],
            [
                "--session-id",
                "abc",
                "--append-system-prompt-file",
                "/home/ada/.chord/sessions/abc.md"
            ]
        );
        assert_eq!(
            codex_workflow(&ctx, false, false).unwrap(),
            ["-c".to_string(), directed]
        );
        // Resumed with instructions other than those it was first given,
        // Claude Code is told to read them rather than the record it keeps.
        let afresh = claude(true, true, false);
        let changed = LaunchCtx {
            effort: None,
            start: &afresh,
            ..ctx
        };
        assert_eq!(
            argv(ClaudeCode.resume(&changed, "abc").unwrap())[1..],
            [
                "--resume",
                "abc",
                "--append-system-prompt-file",
                "/home/ada/.chord/sessions/abc.md",
                "--system-prompt-snapshot",
                "off"
            ]
        );
        let ctx = LaunchCtx {
            effort: None,
            start: &unnamed,
            ..changed
        };
        // A session with no workflow starts on Windows as anywhere.
        let told_nothing = claude(false, false, false);
        let plain = LaunchCtx {
            instructions: None,
            effort: None,
            start: &told_nothing,
            ..ctx
        };
        assert!(codex_workflow(&plain, true, false).unwrap().is_empty());
        // Resumed with no workflow where its conversation was first given
        // one, Claude Code is told to let go of what it recorded, and given
        // nothing in its place.
        let let_go = claude(true, false, false);
        let without = LaunchCtx {
            start_only: false,
            effort: None,
            start: &let_go,
            ..plain
        };
        assert_eq!(
            argv(ClaudeCode.resume(&without, "abc").unwrap())[1..],
            ["--resume", "abc", "--system-prompt-snapshot", "off"]
        );
    }

    /// Codex's own subagent tools are gone from what the model is given
    /// with the settings the workbench passes, and there without them. Run
    /// where Codex is installed, on a home of its own; a machine without it
    /// has nothing to check.
    #[test]
    fn codex_lists_no_subagent_tools_with_the_settings() {
        let vars: HashMap<String, String> = std::env::vars().collect();
        let Some(codex) = find_on_path(&vars, "codex") else {
            return;
        };
        let home = Scratch::new("codex-home");
        let input = |settings: &[&str]| {
            let mut command = std::process::Command::new(&codex);
            command
                .args(["debug", "prompt-input"])
                .env(CODEX_HOME_VAR, home.path())
                .current_dir(&home);
            for setting in settings {
                command.args(["-c", setting]);
            }
            let output = command.arg("hi").output().unwrap();
            String::from_utf8_lossy(&output.stdout).to_string()
        };
        let tools = ["spawn_agent", "send_message", "wait_agent", "list_agents"];
        let with = input(&[]);
        let without = input(CODEX_NO_SUBAGENTS);
        assert!(!with.is_empty(), "codex debug prompt-input answered");
        assert!(!without.is_empty(), "codex debug prompt-input answered");
        for tool in tools {
            assert!(names(&with, tool), "{tool} is there without the settings");
            assert!(!names(&without, tool), "{tool} is gone with them");
        }
    }

    /// What the tool server tells an orchestrator and its workflow's
    /// instructions reach Codex's model whole, as one developer message,
    /// from the setting the workbench passes. Run where Codex is installed,
    /// on a home of its own; a machine without it has nothing to check.
    #[test]
    fn codex_gives_its_model_the_developer_instructions_whole() {
        let vars: HashMap<String, String> = std::env::vars().collect();
        let Some(codex) = find_on_path(&vars, "codex") else {
            return;
        };
        let home = Scratch::new("codex-home-developer");
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: Some("token-1"),
            prompt: None,
            model: None,
            mode: None,
            orchestrator: true,
            instructions: Some("1. Direct the work.\n2. Say \"done\"."),
            start_only: true,
            server: None,
            wakes: true,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let settings = codex_workflow(&ctx, false, false).unwrap();
        let setting = settings
            .iter()
            .find(|setting| setting.starts_with("developer_instructions="))
            .unwrap();
        let output = std::process::Command::new(&codex)
            .args(["debug", "prompt-input", "-c", setting, "hi"])
            .env(CODEX_HOME_VAR, home.path())
            .current_dir(&home)
            .output()
            .unwrap();
        let input: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let told = format!(
            "{}\n\n1. Direct the work.\n2. Say \"done\".",
            crate::mcp::for_codex(crate::mcp::ORCHESTRATOR_WOKEN_INSTRUCTIONS)
        );
        let given = input.as_array().unwrap().iter().any(|item| {
            item["role"] == "developer"
                && item["content"]
                    .as_array()
                    .is_some_and(|parts| parts.iter().any(|part| part["text"] == told))
        });
        assert!(given, "{input}");
    }

    /// Whether `text` names the tool `name` whole, not as the start or end
    /// of a longer name such as `send_message_to_user_async`.
    fn names(text: &str, name: &str) -> bool {
        let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
        text.match_indices(name).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + name.len()..].chars().next();
            !before.is_some_and(part) && !after.is_some_and(part)
        })
    }

    /// Codex's configuration as its app-server reads it in `cwd`, under the
    /// home given and with `settings` on its command line, or null where it
    /// gives none within a minute.
    fn effective_config(
        codex: &Path,
        home: &Path,
        cwd: &Path,
        settings: &[String],
    ) -> serde_json::Value {
        use std::io::{BufRead, Write};
        let mut child = std::process::Command::new(codex)
            .args(settings)
            .arg("app-server")
            .env(CODEX_HOME_VAR, home)
            .current_dir(cwd)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for message in [
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "clientInfo": { "name": "workbench-test", "version": "0" } } }),
            serde_json::json!({ "jsonrpc": "2.0", "method": "initialized" }),
            serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "config/read",
                "params": { "includeLayers": false, "cwd": cwd } }),
        ] {
            writeln!(stdin, "{message}").unwrap();
        }
        let stdout = child.stdout.take().unwrap();
        let (send, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let message: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
                if message["id"] == 2 {
                    let _ = send.send(message["result"]["config"].clone());
                    break;
                }
            }
        });
        let config = answer
            .recv_timeout(std::time::Duration::from_secs(60))
            .unwrap_or_default();
        let _ = child.kill();
        let _ = child.wait();
        config
    }

    /// Codex reads the workbench's server, as the command line names it and
    /// as the hooks write it into a project's configuration, with each tool
    /// of [`crate::mcp::RUN_UNASKED`] given its own approval to run without
    /// asking, no other tool any, and nothing for the whole server. A
    /// tool's approval the user set in the project's entry holds under the
    /// command line that names the server again. A Codex from before
    /// per-tool approvals starts all the same. Run where Codex is
    /// installed, on a home of its own; a machine without it has nothing to
    /// check.
    #[test]
    fn codex_runs_only_the_listed_tools_of_the_workbench_without_asking() {
        /// The first Codex that reads a tool's own approval.
        const KNOWS_TOOL_APPROVAL: (u64, u64, u64) = (0, 117, 0);
        let vars: HashMap<String, String> = std::env::vars().collect();
        let Some(codex) = find_on_path(&vars, "codex") else {
            return;
        };
        let workbench = Scratch::new("codex-approval-workbench");
        let codex_home = Scratch::new("codex-approval-codex-home");
        let project = Scratch::new("codex-approval-project");
        let knows = codex_version(&codex, &project, &vars)
            .is_some_and(|version| version >= KNOWS_TOOL_APPROVAL);
        // Codex starts with the settings, whatever its version.
        let starts = |settings: &[String]| {
            let output = std::process::Command::new(&codex)
                .args(settings)
                .args(["mcp", "get", CODEX_SERVER_KEY])
                .env(CODEX_HOME_VAR, codex_home.path())
                .current_dir(&project)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&output.stdout).to_string();
            assert!(
                output.status.success(),
                "{said}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            said
        };
        // The server's entry as Codex reads it says the approvals the hooks
        // write, but for the tools the user gave one of their own.
        let approves = |settings: &[String], theirs: &[(&str, &str)]| {
            if !knows {
                return;
            }
            let config = effective_config(&codex, codex_home.path(), &project, settings);
            let entry = &config["mcp_servers"][CODEX_SERVER_KEY];
            assert!(entry.is_object(), "{config}");
            assert!(entry[CODEX_APPROVAL_SETTING].is_null(), "{entry}");
            for tool in crate::mcp::RUN_UNASKED {
                let mode = theirs
                    .iter()
                    .find(|(named, _)| named == tool)
                    .map_or(CODEX_APPROVE, |(_, mode)| mode);
                assert_eq!(
                    entry[CODEX_TOOLS][tool][CODEX_TOOL_APPROVAL], *mode,
                    "{tool}"
                );
            }
            for tool in crate::mcp::ASK_AS_POLICY_SAYS {
                assert!(entry[CODEX_TOOLS][tool].is_null(), "{tool}");
            }
        };

        let daemon = crate::hook::daemon_path(&workbench);
        let named = LaunchCtx {
            project: &project,
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: Some(&daemon),
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let named_settings = codex_workflow(&named, false, false).unwrap();
        let said = starts(&named_settings);
        assert!(said.contains(&*daemon.to_string_lossy()), "{said}");
        approves(&named_settings, &[]);

        std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
        std::fs::write(&daemon, "").unwrap();
        crate::hook::test_install(&workbench, &project, &[], &HashMap::new()).unwrap();
        crate::codex_install::codex_trust(&codex_home.join("config.toml"), &project).unwrap();
        let said = starts(&[]);
        assert!(said.contains(&*daemon.to_string_lossy()), "{said}");
        approves(&[], &[]);

        // A session in that project is told the server again, for the
        // variables, and the approvals are the project entry's: the hooks'
        // own, or one the user chose there.
        let pointed = Start::new(CodexStart {
            configured: Some(daemon.clone()),
            ..Default::default()
        });
        let configured = LaunchCtx {
            server: None,
            effort: None,
            start: &pointed,
            ..named
        };
        let again = codex_workflow(&configured, false, false).unwrap();
        starts(&again);
        approves(&again, &[]);
        let config = project.join(".codex").join("config.toml");
        let theirs = std::fs::read_to_string(&config).unwrap().replace(
            &format!("tools.notify.{CODEX_TOOL_APPROVAL} = \"{CODEX_APPROVE}\""),
            &format!("tools.notify.{CODEX_TOOL_APPROVAL} = \"prompt\""),
        );
        std::fs::write(&config, theirs).unwrap();
        approves(&again, &[("notify", "prompt")]);
        // And the variables are still passed on.
        if knows {
            let read = std::process::Command::new(&codex)
                .args(&again)
                .args(["mcp", "get", CODEX_SERVER_KEY, "--json"])
                .env(CODEX_HOME_VAR, codex_home.path())
                .current_dir(&project)
                .output()
                .unwrap();
            let entry: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
            assert_eq!(
                entry["transport"]["env_vars"],
                serde_json::json!([SESSION_VAR, ROLE_VAR, WAKE_VAR])
            );
        }
    }

    /// Claude Code is given an allow rule for each tool of
    /// [`crate::mcp::RUN_UNASKED`] by its full name, and for no other tool of
    /// the server, at every terminal start and resume in each mode it starts
    /// in, and in none, where the server named `chord` is the workbench's:
    /// named in the session's own file, or where Claude Code's configuration
    /// for the folder points at it. Elsewhere the name may be a server of
    /// the project's own, and it is given none. The list is ended before the
    /// prompt, so the prompt is never read as a rule.
    #[test]
    fn claude_code_runs_only_the_listed_tools_of_the_workbench_without_asking() {
        assert!(claude_unasked(false).is_empty());
        let rules = claude_unasked(true);
        assert_eq!(rules[0], "--allowedTools");
        let named: Vec<&str> = rules[1..].iter().map(String::as_str).collect();
        let expected: Vec<String> = crate::mcp::RUN_UNASKED
            .iter()
            .map(|tool| format!("mcp__chord__{tool}"))
            .collect();
        assert_eq!(named, expected);
        for tool in crate::mcp::ASK_AS_POLICY_SAYS {
            let full = format!("mcp__chord__{tool}");
            assert!(!named.contains(&full.as_str()), "{tool}");
        }
        assert!(!named.contains(&"mcp__chord"));

        let dir = fake_claude("adapter-claude-unasked");
        let vars = vars_with_path(&dir);
        let chosen = crate::integrated::AgentValues::new();
        let daemon = Path::new("/home/ada/.chord/bin/chord-remote");
        let started = |configured: Option<&Path>| {
            let mut start = Start::new(ClaudeCodeStart::default());
            ClaudeCode
                .terminal_start(
                    &mut start,
                    TerminalCtx {
                        instructions: None,
                        server: None,
                        configured,
                        write: None,
                        env: None,
                        settings: &chosen,
                    },
                )
                .unwrap();
            start
        };
        let named_in_file = Start::new(ClaudeCodeStart {
            server_file: Some(PathBuf::from("/home/ada/.chord/sessions/abc.json")),
            ..Default::default()
        });
        let starts = [
            (started(Some(daemon)), true),
            (named_in_file, true),
            (started(None), false),
            (Start::default(), false),
        ];
        let modes: Vec<Option<&str>> = std::iter::once(None)
            .chain(
                CLAUDE_CODE_HARNESS
                    .modes
                    .iter()
                    .filter(|mode| mode.startable)
                    .map(|mode| Some(mode.id.as_ref())),
            )
            .collect();
        assert!(modes.contains(&Some("default")) && modes.contains(&Some("plan")));
        for (start, attached) in &starts {
            for mode in &modes {
                let ctx = LaunchCtx {
                    project: Path::new("/tmp"),
                    env: &vars,
                    config_dir: None,
                    session: Some("abc"),
                    token: None,
                    prompt: Some("Name this row"),
                    model: None,
                    mode: *mode,
                    orchestrator: false,
                    instructions: None,
                    start_only: false,
                    server: None,
                    wakes: false,
                    effort: None,
                    start,
                };
                for surface in [
                    ClaudeCode.launch(&ctx, "abc").unwrap(),
                    ClaudeCode.resume(&ctx, "abc").unwrap(),
                ] {
                    let Surface::Pty(command) = surface;
                    let argv: Vec<String> = command
                        .get_argv()
                        .iter()
                        .map(|arg| arg.to_string_lossy().to_string())
                        .collect();
                    let rest = if *attached {
                        unasked_dropped(&argv)
                    } else {
                        assert!(!argv.iter().any(|arg| arg == "--allowedTools"), "{argv:?}");
                        argv
                    };
                    let end = &rest[rest.len() - 2..];
                    assert_eq!(end, ["--", "Name this row"], "{mode:?} {attached}");
                }
            }
        }
    }

    #[test]
    fn finds_the_binary_on_the_given_path() {
        let dir = fake_claude("adapter-detect");
        let vars = vars_with_path(&dir);
        assert_eq!(ClaudeCode.detect(&vars), Some(dir.join("claude")));
    }

    #[test]
    fn detects_nothing_when_the_path_does_not_hold_it() {
        let vars = HashMap::from([("PATH".to_string(), "/nowhere".to_string())]);
        assert_eq!(ClaudeCode.detect(&vars), None);
    }

    #[test]
    fn names_the_session_to_its_tools_by_the_workbench_s_token() {
        let dir = fake_claude("adapter-session");
        let codex = dir.join("codex");
        crate::executable::write(&codex, b"#!/bin/sh\n").unwrap();
        let vars = vars_with_path(&dir);
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: Some("abc-123"),
            token: Some("token-1"),
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let Surface::Pty(command) = ClaudeCode.launch(&ctx, "abc-123").unwrap();
        assert_eq!(
            command
                .get_env(SESSION_VAR)
                .map(|v| v.to_string_lossy().to_string()),
            Some("token-1".to_string())
        );
        // An agent that mints its own id has the token all the same, from
        // the start.
        let fresh = LaunchCtx {
            session: None,
            ..ctx
        };
        let Surface::Pty(command) = Codex.launch(&fresh, "").unwrap();
        assert_eq!(
            command
                .get_env(SESSION_VAR)
                .map(|v| v.to_string_lossy().to_string()),
            Some("token-1".to_string())
        );
        let unnamed = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: Some("abc-123"),
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let Surface::Pty(command) = ClaudeCode.launch(&unnamed, "abc-123").unwrap();
        assert!(command.get_env(SESSION_VAR).is_none());
    }

    /// A Codex session's context in `project`, in `mode`, under the Codex
    /// home given.
    fn codex_in<'a>(
        project: &'a Path,
        mode: Option<&'a str>,
        home: &'a Path,
        env: &'a HashMap<String, String>,
    ) -> LaunchCtx<'a> {
        LaunchCtx {
            project,
            env,
            config_dir: Some(home),
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &NO_START,
        }
    }

    #[test]
    fn codex_s_reviewer_goes_on_the_command_line_of_auto_review() {
        let home = Scratch::new("adapter-codex-reviewer");
        let env = HashMap::new();
        let flags =
            |mode| codex_mode(&codex_in(Path::new("/tmp"), Some(mode), home.path(), &env)).unwrap();
        assert_eq!(
            flags("auto-review"),
            [
                "--ask-for-approval",
                "on-request",
                "--sandbox",
                "workspace-write",
                "-c",
                "approvals_reviewer=\"auto_review\""
            ]
        );
        assert_eq!(
            flags("auto"),
            [
                "--ask-for-approval",
                "on-request",
                "--sandbox",
                "workspace-write"
            ]
        );
        assert_eq!(
            flags("full-access"),
            [
                "--ask-for-approval",
                "never",
                "--sandbox",
                "danger-full-access"
            ]
        );
    }

    #[test]
    fn a_terminal_codex_starts_on_the_settings_chosen_unless_a_profile_says_its_own() {
        let vars = HashMap::new();
        let chosen: crate::integrated::AgentValues = [("speed", "priority"), ("search", "live")]
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        let started = |profile: Vec<String>| {
            let mut start = Start::new(CodexStart {
                profile,
                ..Default::default()
            });
            Codex
                .terminal_start(
                    &mut start,
                    TerminalCtx {
                        instructions: None,
                        server: None,
                        configured: None,
                        write: None,
                        env: None,
                        settings: &chosen,
                    },
                )
                .unwrap();
            let ctx = LaunchCtx {
                project: Path::new("/tmp"),
                env: &vars,
                config_dir: None,
                session: None,
                token: None,
                prompt: None,
                model: None,
                mode: None,
                orchestrator: false,
                instructions: None,
                start_only: false,
                server: None,
                wakes: false,
                effort: None,
                start: &start,
            };
            codex_workflow(&ctx, false, false).unwrap()
        };
        assert_eq!(
            started(Vec::new()),
            [
                "-c",
                "service_tier=\"priority\"",
                "-c",
                "web_search=\"live\""
            ]
        );
        assert_eq!(
            started(vec!["model=gpt-6.1-terra".to_string()]),
            ["-c", "model=gpt-6.1-terra"]
        );
    }

    #[test]
    fn codex_is_given_its_profile_s_settings_before_the_workbench_s_own() {
        let vars = HashMap::new();
        let daemon = Path::new("/tmp/chord-remote");
        let profile = [
            "model=gpt-6.1-terra".to_string(),
            "model_provider=ollama".to_string(),
        ];
        let start = Start::new(CodexStart {
            profile: profile.to_vec(),
            trust: Some("projects={\"/tmp\"={trust_level=\"trusted\"}}".to_string()),
            configured: Some(daemon.to_path_buf()),
            settings: Vec::new(),
        });
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: Some("token-1"),
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &start,
        };
        let given = ["-c", "model=gpt-6.1-terra", "-c", "model_provider=ollama"];
        let settings = codex_workflow(&ctx, false, false).unwrap();
        assert_eq!(settings[..4], given);
        // The folder's trust for the session, where the workbench gives it.
        assert_eq!(
            settings[4..6],
            ["-c", "projects={\"/tmp\"={trust_level=\"trusted\"}}"]
        );
        let after = &settings[6..];
        assert!(after
            .iter()
            .any(|s| s.starts_with("mcp_servers.chord.command=")));
        assert!(after
            .iter()
            .any(|s| s.starts_with("developer_instructions=")));
        // A script on Windows is told no server, and still runs under it.
        let script = codex_workflow(&ctx, true, true).unwrap();
        assert_eq!(script, given);
    }

    #[test]
    fn codex_passes_the_session_s_variables_to_the_tool_server_it_has() {
        let vars = HashMap::new();
        let daemon = Path::new("/home/ada/.chord/bin/chord-remote");
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: Some("token-1"),
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        // No server anywhere: nothing is said of one, since an entry Codex
        // cannot start would stop the session from starting.
        assert!(codex_workflow(&ctx, false, false).unwrap().is_empty());
        // The project's configuration names it: it is named again, whole,
        // with the variables Codex is to pass on, and nothing of its tools'
        // approval, so the one the project's entry says holds. What the
        // server tells the session goes with it, whole, as developer
        // instructions.
        let pointed = Start::new(CodexStart {
            configured: Some(daemon.to_path_buf()),
            ..Default::default()
        });
        let configured = LaunchCtx {
            effort: None,
            start: &pointed,
            ..ctx
        };
        // What the server says holds nothing a TOML string escapes, so the
        // setting quotes it as it is.
        for said in [
            crate::mcp::for_codex(crate::mcp::INSTRUCTIONS),
            crate::mcp::for_codex(crate::mcp::WOKEN_INSTRUCTIONS),
            crate::mcp::for_codex(crate::mcp::ORCHESTRATOR_WOKEN_INSTRUCTIONS),
        ] {
            assert!(!said.contains(['"', '\\', '\n']));
        }
        let told = |instructions: &str| {
            [
                "-c".to_string(),
                format!("developer_instructions=\"{instructions}\""),
            ]
        };
        let server = [
            "-c".to_string(),
            format!("mcp_servers.chord.command=\"{}\"", daemon.display()),
            "-c".to_string(),
            "mcp_servers.chord.args=[\"mcp\"]".to_string(),
            "-c".to_string(),
            "mcp_servers.chord.env_vars=[\"CHORD_SESSION\", \"CHORD_ROLE\", \"CHORD_WAKE\"]"
                .to_string(),
            "-c".to_string(),
            "mcp_servers.chord.tool_timeout_sec=1860".to_string(),
        ];
        let whole = [
            server.to_vec(),
            told(&crate::mcp::for_codex(crate::mcp::INSTRUCTIONS)).to_vec(),
        ]
        .concat();
        assert_eq!(codex_workflow(&configured, false, false).unwrap(), whole);
        // A session the workbench hears from at each turn's end is told the
        // rule for that, and an orchestrator its own, with the workflow's
        // instructions after them.
        let woken = LaunchCtx {
            wakes: true,
            ..configured
        };
        assert_eq!(
            codex_workflow(&woken, false, false).unwrap(),
            [
                server.to_vec(),
                told(&crate::mcp::for_codex(crate::mcp::WOKEN_INSTRUCTIONS)).to_vec()
            ]
            .concat()
        );
        let directing = LaunchCtx {
            orchestrator: true,
            instructions: Some("Direct the work."),
            ..woken
        };
        let directed = format!(
            r"{}\n\nDirect the work.",
            crate::mcp::for_codex(crate::mcp::ORCHESTRATOR_WOKEN_INSTRUCTIONS)
        );
        assert_eq!(
            codex_workflow(&directing, false, false).unwrap()[8..],
            told(&directed)
        );
        // Named where no configuration names it, the tools that read, show
        // or are asked about by the window run without asking, each by an
        // approval of its own, and the rest ask as the user's approval
        // policy says: nothing is said for the whole server. No other
        // server and no approval policy of the user's is spoken of either.
        let named = LaunchCtx {
            server: Some(daemon),
            ..ctx
        };
        let approving = [server.to_vec(), tool_approvals()].concat();
        assert_eq!(
            codex_workflow(&named, false, false).unwrap(),
            [
                approving.clone(),
                told(&crate::mcp::for_codex(crate::mcp::INSTRUCTIONS)).to_vec()
            ]
            .concat()
        );
        assert!(
            approving.contains(&"mcp_servers.chord.tools.notify.approval_mode=\"approve\"".into())
        );
        assert!(approving
            .iter()
            .all(|arg| arg == "-c" || arg.starts_with("mcp_servers.chord.")));
        assert!(approving
            .iter()
            .all(|arg| !arg.contains("default_tools_approval_mode")));
        for tool in crate::mcp::ASK_AS_POLICY_SAYS {
            assert!(
                approving
                    .iter()
                    .all(|arg| !arg.contains(&format!(".{tool}."))),
                "{tool}"
            );
        }
        assert_eq!(codex_workflow(&configured, true, false).unwrap(), whole);
        // On Windows the settings are quoted into one command line, which
        // holds 32767 characters; the longest instructions a terminal there
        // is given take a fraction of it.
        let line = |settings: &[String]| -> usize {
            settings
                .iter()
                .map(|arg| arg.len() + arg.matches('"').count() + 3)
                .sum()
        };
        let longest = LaunchCtx {
            server: Some(daemon),
            ..woken
        };
        let longest = codex_workflow(&longest, true, false).unwrap();
        assert!(line(&longest) < 32767 / 4, "{}", line(&longest));
        // A script on Windows is told nothing of it: the interpreter would
        // cut the script's path short at the settings' quotes.
        assert!(codex_workflow(&configured, true, true).unwrap().is_empty());
        // Nor is it given developer instructions where the workbench names
        // the server: the interpreter would take the `<` and `>` in them for
        // redirections.
        let named_script = LaunchCtx {
            server: Some(daemon),
            ..woken
        };
        let script_settings = codex_workflow(&named_script, true, true).unwrap();
        assert!(script_settings
            .iter()
            .any(|arg| arg.starts_with("mcp_servers.chord.command=")));
        assert!(script_settings
            .iter()
            .all(|arg| !arg.starts_with("developer_instructions=")));
        // Elsewhere a script is run as itself and takes the settings.
        assert_eq!(codex_workflow(&configured, false, true).unwrap(), whole);
        // Claude Code passes its servers its whole environment, so it is
        // told nothing more.
        let dir = fake_claude("adapter-configured");
        let path = vars_with_path(&dir);
        let claude = LaunchCtx {
            env: &path,
            ..configured
        };
        let Surface::Pty(command) = ClaudeCode.launch(&claude, "abc").unwrap();
        let argv: Vec<String> = command
            .get_argv()
            .iter()
            .map(|arg| arg.to_string_lossy().to_string())
            .collect();
        assert!(argv.iter().all(|arg| !arg.contains("mcp")));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_workflow_on_a_codex_too_old_to_name_its_session() {
        let dir = Scratch::new("adapter-codex-version");
        let bin = dir.join("codex");
        let vars = vars_with_path(&dir);
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: Some("token-1"),
            prompt: None,
            model: None,
            mode: None,
            orchestrator: true,
            instructions: Some("Direct the work."),
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let says = |text: &str| {
            crate::executable::write(&bin, format!("#!/bin/sh\necho '{text}'\n")).unwrap();
        };
        says("codex-cli 0.46.0");
        assert_eq!(
            Codex.launch(&ctx, "").err(),
            Some(CODEX_TOO_OLD.to_string())
        );
        assert_eq!(
            Codex.resume(&ctx, "abc").err(),
            Some(CODEX_TOO_OLD.to_string())
        );
        // Without a workflow it starts, its calls naming no session.
        let plain = LaunchCtx {
            instructions: None,
            orchestrator: false,
            ..ctx
        };
        assert!(Codex.launch(&plain, "").is_ok());
        for version in [
            "codex-cli 0.47.0",
            "codex-cli 0.169.0",
            "codex-cli 1.0.0-alpha.1",
        ] {
            says(version);
            assert!(Codex.launch(&ctx, "").is_ok(), "{version}");
        }
        // A version it cannot read lets it through.
        says("");
        assert!(Codex.launch(&ctx, "").is_ok());
    }

    #[test]
    fn tells_the_agent_its_role_only_when_it_directs_the_others() {
        let dir = Scratch::new("adapter-role");
        for name in ["claude", "codex"] {
            let bin = dir.join(name);
            crate::executable::write(&bin, b"#!/bin/sh\n").unwrap();
        }
        let vars = vars_with_path(&dir);
        let role = |orchestrator: bool, adapter: &dyn Harness| {
            let ctx = LaunchCtx {
                project: Path::new("/tmp"),
                env: &vars,
                config_dir: None,
                session: Some("abc"),
                token: None,
                prompt: None,
                model: None,
                mode: None,
                orchestrator,
                instructions: None,
                start_only: false,
                server: None,
                wakes: false,
                effort: None,
                start: &crate::adapter::NO_START,
            };
            let Surface::Pty(command) = adapter.launch(&ctx, "abc").unwrap();
            command
                .get_env(ROLE_VAR)
                .map(|value| value.to_string_lossy().to_string())
        };
        for adapter in [&ClaudeCode as &dyn Harness, &Codex] {
            assert_eq!(
                role(true, adapter),
                Some(ORCHESTRATOR_ROLE.to_string()),
                "{}",
                adapter.id()
            );
            assert_eq!(role(false, adapter), None, "{}", adapter.id());
        }
    }

    #[test]
    fn tells_the_agent_the_workbench_wakes_it_only_where_it_hears_the_turns_end() {
        let dir = Scratch::new("adapter-wake");
        for name in ["claude", "codex"] {
            let bin = dir.join(name);
            crate::executable::write(&bin, b"#!/bin/sh\n").unwrap();
        }
        let vars = vars_with_path(&dir);
        let wake = |wakes: bool, adapter: &dyn Harness| {
            let ctx = LaunchCtx {
                project: Path::new("/tmp"),
                env: &vars,
                config_dir: None,
                session: Some("abc"),
                token: None,
                prompt: None,
                model: None,
                mode: None,
                orchestrator: true,
                instructions: None,
                start_only: false,
                server: None,
                wakes,
                effort: None,
                start: &crate::adapter::NO_START,
            };
            let Surface::Pty(command) = adapter.launch(&ctx, "abc").unwrap();
            command
                .get_env(WAKE_VAR)
                .map(|value| value.to_string_lossy().to_string())
        };
        for adapter in [&ClaudeCode as &dyn Harness, &Codex] {
            assert_eq!(
                wake(true, adapter),
                Some(WAKES.to_string()),
                "{}",
                adapter.id()
            );
            assert_eq!(wake(false, adapter), None, "{}", adapter.id());
        }
    }

    #[test]
    fn launching_without_the_binary_explains_itself() {
        let vars = HashMap::from([("PATH".to_string(), "/nowhere".to_string())]);
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };
        let error = ClaudeCode.launch(&ctx, "id").unwrap_err();
        assert!(error.contains("claude"), "names the binary: {error}");
        assert!(error.contains("PATH"), "names the cause: {error}");
    }

    #[test]
    fn launch_builds_a_pty_surface() {
        let dir = fake_claude("adapter-launch");
        let vars = vars_with_path(&dir);
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };

        let Surface::Pty(command) = ClaudeCode.launch(&ctx, "fresh-id").unwrap();
        let argv: Vec<String> = command
            .get_argv()
            .iter()
            .map(|arg| arg.to_string_lossy().to_string())
            .collect();
        assert_eq!(&argv[1..], ["--session-id", "fresh-id"], "{argv:?}");
        assert_eq!(command.get_env("TERM"), Some("xterm-256color".as_ref()));
    }

    #[test]
    fn claude_code_compacts_at_the_context_it_is_given() {
        let dir = fake_claude("adapter-compact-at");
        let vars = vars_with_path(&dir);
        let ctx = |start| LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start,
        };
        let argv = |surface: Surface| {
            let Surface::Pty(command) = surface;
            command
                .get_argv()
                .iter()
                .skip(1)
                .map(|arg| arg.to_string_lossy().to_string())
                .collect::<Vec<_>>()
        };
        let at = Start::new(ClaudeCodeStart {
            compact_at: Some(150_000),
            ..Default::default()
        });
        let with = ctx(&at);
        assert_eq!(
            argv(ClaudeCode.launch(&with, "abc").unwrap()),
            ["--session-id", "abc", "--autocompact", "150000"]
        );
        assert_eq!(
            argv(ClaudeCode.resume(&with, "abc").unwrap()),
            ["--resume", "abc", "--autocompact", "150000"]
        );
        let without = ctx(&NO_START);
        for args in [
            argv(ClaudeCode.launch(&without, "abc").unwrap()),
            argv(ClaudeCode.resume(&without, "abc").unwrap()),
        ] {
            assert!(!args.contains(&"--autocompact".to_string()), "{args:?}");
        }
    }

    fn settings(json: Value) -> Map<String, Value> {
        json.as_object().unwrap().clone()
    }

    #[test]
    fn claude_code_searches_tools_unless_the_user_or_the_model_says_otherwise() {
        let on = vec![(TOOL_SEARCH_VAR.to_string(), "true".to_string())];
        let none = HashMap::new();
        assert_eq!(claude_spending(&none, &[], None, None), on);
        assert_eq!(claude_spending(&none, &[], Some("opus"), None), on);
        assert_eq!(
            claude_spending(&none, &[], Some("claude-opus-4-1"), None),
            on
        );

        // The user's own value, in the environment or in a settings file,
        // whatever it says.
        let theirs = HashMap::from([(TOOL_SEARCH_VAR.to_string(), "auto:5".to_string())]);
        assert_eq!(claude_spending(&theirs, &[], None, None), []);
        let file = settings(json!({ "env": { "ENABLE_TOOL_SEARCH": "false" } }));
        assert_eq!(claude_spending(&none, &[file], None, None), []);
        let elsewhere = settings(json!({ "env": { "OTHER": "1" }, "ENABLE_TOOL_SEARCH": "x" }));
        assert_eq!(claude_spending(&none, &[elsewhere], None, None), on);

        // A model that does not search tools, named for the session, in
        // the environment, or in a settings file.
        assert_eq!(
            claude_spending(&none, &[], Some("claude-3-5-haiku-20241022"), None),
            []
        );
        assert_eq!(
            claude_spending(
                &none,
                &[],
                Some("us.anthropic.claude-3-7-sonnet-20250219-v1:0"),
                None
            ),
            []
        );
        let old = HashMap::from([("ANTHROPIC_MODEL".to_string(), "claude-3-opus".to_string())]);
        assert_eq!(claude_spending(&old, &[], None, None), []);
        let file = settings(json!({ "model": "claude-3-5-sonnet-latest" }));
        assert_eq!(
            claude_spending(&none, std::slice::from_ref(&file), None, None),
            []
        );
        // The model the session names wins over the user's.
        assert_eq!(claude_spending(&old, &[file], Some("sonnet"), None), on);
    }

    #[test]
    fn the_users_own_compaction_window_is_left_to_win() {
        let none = HashMap::new();
        assert!(!claude_compacts_as_set(&none, &[]));
        let theirs = HashMap::from([(
            "CLAUDE_CODE_AUTO_COMPACT_WINDOW".to_string(),
            "300000".to_string(),
        )]);
        assert!(claude_compacts_as_set(&theirs, &[]));
        for file in [
            json!({ "env": { "CLAUDE_CODE_AUTO_COMPACT_WINDOW": "300000" } }),
            json!({ "autoCompactWindow": 300000 }),
            json!({ "modelSettings": { "claude-opus-4-6": { "autoCompactWindow": 300000 } } }),
        ] {
            assert!(
                claude_compacts_as_set(&none, &[settings(file.clone())]),
                "{file}"
            );
        }
        for file in [
            json!({ "env": { "OTHER": "1" }, "CLAUDE_CODE_AUTO_COMPACT_WINDOW": "1" }),
            json!({ "modelSettings": { "claude-opus-4-6": { "other": 1 } } }),
            json!({ "env": { "autoCompactWindow": 300000 } }),
        ] {
            assert!(
                !claude_compacts_as_set(&none, &[settings(file.clone())]),
                "{file}"
            );
        }
    }

    #[test]
    fn claude_code_on_vertex_searches_tools_from_claude_4_5() {
        let on = vec![(TOOL_SEARCH_VAR.to_string(), "true".to_string())];
        let none = HashMap::new();
        let vertex = HashMap::from([("CLAUDE_CODE_USE_VERTEX".to_string(), "1".to_string())]);
        let in_file = settings(json!({ "env": { "CLAUDE_CODE_USE_VERTEX": "true" } }));
        for older in [
            "claude-sonnet-4@20250514",
            "claude-opus-4-1@20250805",
            "claude-opus-4-20250514",
            "claude-3-5-haiku@20241022",
        ] {
            assert_eq!(
                claude_spending(&vertex, &[], Some(older), None),
                [],
                "{older}"
            );
            assert_eq!(
                claude_spending(&none, std::slice::from_ref(&in_file), Some(older), None),
                [],
                "{older}"
            );
            // Elsewhere only Claude 3 is left out.
            let elsewhere = if older.starts_with("claude-3") {
                vec![]
            } else {
                on.clone()
            };
            assert_eq!(
                claude_spending(&none, &[], Some(older), None),
                elsewhere,
                "{older}"
            );
        }
        for newer in [
            "claude-sonnet-4-5@20250929",
            "claude-opus-4-6[1m]",
            "sonnet",
            "claude-haiku-4-5",
        ] {
            assert_eq!(
                claude_spending(&vertex, &[], Some(newer), None),
                on,
                "{newer}"
            );
        }
        assert_eq!(claude_spending(&vertex, &[], None, None), on);
        let off = HashMap::from([("CLAUDE_CODE_USE_VERTEX".to_string(), "0".to_string())]);
        assert_eq!(
            claude_spending(&off, &[], Some("claude-sonnet-4@20250514"), None),
            on
        );
    }

    #[test]
    fn a_started_claude_code_session_keeps_its_cache_for_the_lifetime_asked_unless_the_user_set_one(
    ) {
        let none = HashMap::new();
        let short = (CACHE_TTL_VAR.to_string(), "5m".to_string());
        let lifetime = |vars: &HashMap<String, String>, files: &[Map<String, Value>]| {
            claude_spending(vars, files, None, Some("5m"))
                .into_iter()
                .find(|(var, _)| var == CACHE_TTL_VAR)
        };
        assert_eq!(lifetime(&none, &[]), Some(short.clone()));
        // The user's own session is given none, and nor is a lifetime
        // Claude Code does not take.
        assert!(claude_spending(&none, &[], None, None)
            .iter()
            .all(|(var, _)| var != CACHE_TTL_VAR));
        assert_eq!(claude_spending(&none, &[], None, Some("2h")).len(), 1);

        // A lifetime the user set, in the environment, in a settings
        // file's environment, or as Claude Code's own setting.
        for var in [CACHE_TTL_VAR, "ENABLE_PROMPT_CACHING_1H"] {
            let theirs = HashMap::from([(var.to_string(), "1".to_string())]);
            assert_eq!(lifetime(&theirs, &[]), None, "{var}");
            let file = settings(json!({ "env": { var: "1h" } }));
            assert_eq!(lifetime(&none, &[file]), None, "{var}");
        }
        let file = settings(json!({ "promptCacheTtl": "1h" }));
        assert_eq!(lifetime(&none, &[file]), None);
        let elsewhere = settings(json!({ "env": { "OTHER": "1" } }));
        assert_eq!(lifetime(&none, &[elsewhere]), Some(short));
    }

    #[test]
    fn claude_settings_are_read_from_the_project_and_the_configuration_directory() {
        let root = Scratch::new("adapter-settings");
        let (project, config) = (root.join("project"), root.join("config"));
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            project.join(".claude").join("settings.local.json"),
            r#"{"env":{"A":"local"}}"#,
        )
        .unwrap();
        std::fs::write(project.join(".claude").join("settings.json"), "not json").unwrap();
        std::fs::write(config.join("settings.json"), r#"{"env":{"A":"user"}}"#).unwrap();
        let read = claude_settings(&config, &project);
        let ours: Vec<_> = read
            .iter()
            .filter_map(|file| file.get("env")?.get("A")?.as_str())
            .collect();
        assert_eq!(ours, ["local", "user"]);
    }

    #[test]
    fn claude_code_is_given_the_variables_that_spend_fewer_tokens() {
        let dir = fake_claude("adapter-spending");
        let vars = vars_with_path(&dir);
        let start = Start::new(ClaudeCodeStart {
            spending: vec![
                (TOOL_SEARCH_VAR.to_string(), "true".to_string()),
                (CACHE_TTL_VAR.to_string(), "5m".to_string()),
            ],
            ..Default::default()
        });
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &start,
        };
        for surface in [
            ClaudeCode.launch(&ctx, "abc").unwrap(),
            ClaudeCode.resume(&ctx, "abc").unwrap(),
        ] {
            let Surface::Pty(command) = surface;
            assert_eq!(command.get_env(TOOL_SEARCH_VAR), Some("true".as_ref()));
            assert_eq!(command.get_env(CACHE_TTL_VAR), Some("5m".as_ref()));
        }
    }

    #[test]
    fn resume_passes_the_session_id_through() {
        let dir = fake_claude("adapter-resume");
        let vars = vars_with_path(&dir);
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };

        let Surface::Pty(command) = ClaudeCode.resume(&ctx, "abc-123").unwrap();
        let argv: Vec<String> = command
            .get_argv()
            .iter()
            .map(|arg| arg.to_string_lossy().to_string())
            .collect();
        assert!(argv.contains(&"--resume".to_string()), "{argv:?}");
        assert!(argv.contains(&"abc-123".to_string()), "{argv:?}");
    }

    #[test]
    fn drops_the_parent_session_markers() {
        let dir = fake_claude("adapter-markers");
        let mut vars = vars_with_path(&dir);
        vars.insert("CLAUDE_CODE_CHILD_SESSION".to_string(), "1".to_string());
        vars.insert("CLAUDE_CODE_SESSION_ID".to_string(), "abc".to_string());
        vars.insert(
            "CLAUDE_CODE_MESSAGING_SOCKET".to_string(),
            "/tmp/s".to_string(),
        );
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };

        let Surface::Pty(command) = ClaudeCode.launch(&ctx, "id").unwrap();
        for marker in SESSION_SCOPED {
            assert_eq!(
                command.get_env(marker),
                None,
                "{marker} should not be inherited"
            );
        }
    }

    #[test]
    fn keeps_configuration_under_the_same_prefix() {
        // The user's own settings are meant to be inherited; only the parent's
        // session identity is not.
        let dir = fake_claude("adapter-config");
        let mut vars = vars_with_path(&dir);
        vars.insert("CLAUDE_CODE_USE_BEDROCK".to_string(), "1".to_string());
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };

        let Surface::Pty(command) = ClaudeCode.launch(&ctx, "id").unwrap();
        assert_eq!(
            command.get_env("CLAUDE_CODE_USE_BEDROCK"),
            Some("1".as_ref())
        );
    }

    #[test]
    fn carries_the_captured_environment_into_the_command() {
        let dir = fake_claude("adapter-env");
        let mut vars = vars_with_path(&dir);
        vars.insert("NVM_BIN".to_string(), "/home/ada/.nvm/bin".to_string());
        let ctx = LaunchCtx {
            project: Path::new("/tmp"),
            env: &vars,
            config_dir: None,
            session: None,
            token: None,
            prompt: None,
            model: None,
            mode: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            server: None,
            wakes: false,
            effort: None,
            start: &crate::adapter::NO_START,
        };

        let Surface::Pty(command) = ClaudeCode.launch(&ctx, "id").unwrap();
        assert_eq!(
            command.get_env("NVM_BIN"),
            Some("/home/ada/.nvm/bin".as_ref())
        );
    }

    /// Claude Code's start holds the context a conversation is told to wrap
    /// up at, and none where the user's own compaction figure wins; the
    /// window is told the figure it compacts at either way.
    #[test]
    fn claude_code_s_start_holds_its_wrap_up_figure_unless_the_user_s_own_wins() {
        let project = Path::new("/home/ada/dev/demo");
        let started = |vars: &HashMap<String, String>| {
            ClaudeCode
                .start(&StartCtx {
                    home: None,
                    project,
                    config_dir: None,
                    vars,
                    model: None,
                    cache_ttl: None,
                    compact_at: Some(200_000),
                    profile: None,
                    afresh: false,
                    wrap_up_at: Some(180_000),
                    agent: None,
                })
                .unwrap()
        };
        let asked = started(&HashMap::new());
        assert_eq!(ClaudeCodeStart::of(&asked).wrap_up_at, Some(180_000));
        let compaction = asked.compaction(Some(1));
        assert_eq!(compaction.compact_at, Some(200_000));
        assert!(!compaction.compacts_as_set);
        let own = HashMap::from([(COMPACT_VAR.to_string(), "150000".to_string())]);
        let set = started(&own);
        assert_eq!(ClaudeCodeStart::of(&set).wrap_up_at, None);
        let compaction = set.compaction(Some(1));
        assert_eq!(compaction.compact_at, None);
        assert!(compaction.compacts_as_set);
        // A harness that keeps nothing of its own is told the figure asked.
        let empty = Start::empty().compaction(Some(1));
        assert_eq!(empty.compact_at, Some(1));
        assert!(!empty.compacts_as_set);
        assert!(Start::empty().get::<ClaudeCodeStart>().is_none());
        assert!(set.get::<CodexStart>().is_none());
    }

    /// A folder's trust for one session goes only into a start the harness
    /// made, and only for a harness that takes trust so; the rest say they
    /// took none, so the core records it where the harness's own question
    /// would.
    #[test]
    fn a_folder_s_trust_goes_into_a_start_only_where_the_harness_takes_it_so() {
        let folder = Path::new("/home/ada/chats");
        let mut codex = Start::new(CodexStart::default());
        assert!(Codex.trust_start(&mut codex, folder));
        assert_eq!(
            CodexStart::of(&codex).trust,
            Some(crate::codex_install::codex_trust_setting(folder))
        );
        let agy = &crate::antigravity::Antigravity;
        let mut start = Start::new(crate::antigravity::AntigravityStart::default());
        assert!(agy.trust_start(&mut start, folder));
        assert!(crate::antigravity::AntigravityStart::of(&start).trusted);
        let mut claude = Start::new(ClaudeCodeStart::default());
        assert!(!ClaudeCode.trust_start(&mut claude, folder));
        for harness in [&Codex as &dyn Harness, agy] {
            let mut empty = Start::empty();
            assert!(!harness.trust_start(&mut empty, folder));
            assert!(empty.is_empty());
        }
        let mut wrong = Start::new(ClaudeCodeStart::default());
        assert!(!Codex.trust_start(&mut wrong, folder));
    }
}
