//! Claude Code as a harness: what it is called, the program that runs it,
//! where it keeps its configuration, its modes and models, and what it can
//! do.

use std::borrow::Cow;

use crate::adapter::{
    said_mode, Caps, Description, PermissionMode, ProfileWords, SendNow, TurnSource,
    CLAUDE_CONFIG_VAR,
};

/// What settings, stored sessions and the tools name Claude Code by.
pub const ID: &str = "claude-code";

/// The key an account's directory for Claude Code had in the settings file
/// before its `directories` table.
pub const EARLIER_KEY: &str = "claude";

/// Claude Code's modes. Don't ask refuses what Default would ask about, so
/// neither does more unasked and they stand on one step. Auto has a
/// classifier answer what it would ask, and has no sandbox. Bypassing
/// permissions is taken only when the agent is started with a flag of its
/// own, so no session starts in it or switches to it.
const CLAUDE_CODE_MODES: &[PermissionMode] = &[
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
        "acceptEdits",
        "Accept edits",
        2,
        true,
        true,
        "Edits files, asks before commands",
    ),
    said_mode(
        "plan",
        "Plan",
        0,
        true,
        false,
        "Reads and plans, changes nothing",
    ),
    said_mode(
        "auto",
        "Auto",
        4,
        true,
        true,
        "Works alone, a classifier stops risky steps",
    ),
    said_mode(
        "dontAsk",
        "Don't ask",
        1,
        true,
        true,
        "Refuses what it would have asked about",
    ),
    said_mode(
        "bypassPermissions",
        "Bypass permissions",
        5,
        false,
        false,
        "Runs anything without asking",
    ),
];

pub const CLAUDE_CODE_HARNESS: Description = Description {
    id: Cow::Borrowed(ID),
    product: Cow::Borrowed("Claude Code"),
    name: Cow::Borrowed("Claude"),
    binary: Cow::Borrowed("claude"),
    dir_var: Cow::Borrowed(CLAUDE_CONFIG_VAR),
    default_dir: Cow::Borrowed(".claude"),
    setup: crate::adapter::Setup {
        command: Some(Cow::Borrowed(if cfg!(windows) {
            "irm https://claude.ai/install.ps1 | iex"
        } else {
            "curl -fsSL https://claude.ai/install.sh | bash"
        })),
        link: Cow::Borrowed("https://code.claude.com/docs/en/setup"),
        oldest: None,
    },
    sign_in: crate::adapter::SignIn {
        terminal: Cow::Borrowed("claude auth login"),
        browser: Cow::Borrowed(&[Cow::Borrowed("auth"), Cow::Borrowed("login")]),
        status: Cow::Borrowed(&[Cow::Borrowed("auth"), Cow::Borrowed("status")]),
        one_at_a_time: false,
        hint: Cow::Borrowed("Not signed in to {product} on this account. Sign in with /login in a session of it."),
        no_plan: Cow::Borrowed("This account has no plan limits to show. A login with an API key or a cloud provider has none, nor has {product} with no login; sign in with /login to see a plan's."),
        page: Cow::Borrowed("a sign-in page"),
        setup_command: Cow::Borrowed("claude"),
        setup_hint: Cow::Borrowed("Run it once in a terminal and sign in."),
    },
    models: Cow::Borrowed(&[
        crate::models::ModelEntry {
            id: Cow::Borrowed("fable"),
            label: Cow::Borrowed("Fable"),
            tier: Some(0),
        },
        crate::models::ModelEntry {
            id: Cow::Borrowed("opus"),
            label: Cow::Borrowed("Opus"),
            tier: Some(1),
        },
        crate::models::ModelEntry {
            id: Cow::Borrowed("sonnet"),
            label: Cow::Borrowed("Sonnet"),
            tier: Some(2),
        },
        crate::models::ModelEntry {
            id: Cow::Borrowed("haiku"),
            label: Cow::Borrowed("Haiku"),
            tier: Some(3),
        },
    ]),
    efforts: Cow::Borrowed(&[
        Cow::Borrowed("low"),
        Cow::Borrowed("medium"),
        Cow::Borrowed("high"),
        Cow::Borrowed("xhigh"),
        Cow::Borrowed("max"),
    ]),
    model_list_complete: false,
    model_prefix: Cow::Borrowed("claude-"),
    judge_models: Cow::Borrowed(&[Cow::Borrowed("haiku")]),
    profiles: ProfileWords::NONE,
    agent_alias: true,
    trust_scope: Some("This includes folders inside it."),
    goal_check: Cow::Borrowed("{product} checks at each stop"),
    goal_met_checked: true,
    reads_only: crate::adapter::ReadsOnlyHold::Edits,
    caps: Caps {
        resumable: true,
        titles: true,
        acp: false,
        integrated: true,
        mints_own_id: false,
        turn_source: TurnSource::Hooks,
        heard: true,
        reports_mode: true,
        goes_back: true,
        forks: true,
        forks_at_message: true,
        fork_command: Some("/branch"),
        files_back: true,
        restarts_on_going_back: true,
        goes_on_after_limit: true,
        goes_on_from_notes: true,
        resumes_across_accounts: true,
        has_profiles: false,
        lists_models: false,
        default_model_only: false,
        knows_subagents: true,
        subagent_threads: false,
        title_from_terminal: true,
        commands: true,
        compacts_when_asked: true,
        reviews: false,
        compacts_at_figure: true,
        offers_step_tools: true,
        message_closes_questions: true,
        turn_models: true,
        send_now: SendNow::Interrupts,
        turn_usage: true,
        forgets_instructions: true,
        keeps_subagent_tools: false,
        draws_turn_bullets: true,
        terminal_effort: false,
        quit_presses: 5,
        asks_before_start: false,
        // Its cache lasts an hour, and five minutes where another session
        // started it, which is told to keep it that long. Each is taken to
        // have lapsed a little short of that.
        cold_after_minutes: Some(58),
        started_cold_after_minutes: Some(4),
        carries: true,
        goals: Some(crate::goals::GoalEngine::Native),
        goal_budget: false,
    },
    conversation_policies: None,
    modes: Cow::Borrowed(CLAUDE_CODE_MODES),
};
