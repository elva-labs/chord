//! Codex CLI as a harness: what it is called, the program that runs it,
//! where it keeps its configuration, its modes and models, and what it can
//! do.

use std::borrow::Cow;

use crate::adapter::{
    Caps, Description, PermissionMode, ProfileWords, SendNow, StoredMode, TurnSource,
    CODEX_HOME_VAR,
};

/// What settings, stored sessions and the tools name Codex by.
pub const ID: &str = "codex";

/// The key an account's directory for Codex had in the settings file before
/// its `directories` table.
pub const EARLIER_KEY: &str = "codex";

/// Codex's modes, each an approval policy and a sandbox together and who
/// answers what the policy asks, which its driver holds. Read only asks
/// before it changes anything, as Claude Code's Default does. Auto changes
/// files and runs commands without asking, but only inside its sandbox,
/// which takes it past Accept edits and short of Claude Code's Auto. Auto
/// review has Codex's reviewer answer what goes beyond the sandbox, as
/// Claude Code's Auto has a classifier answer what it would ask, so the two
/// stand on one step. It is kept as Auto with Codex's reviewer beside it,
/// which a version that does not know Auto review reads as Auto.
const CODEX_MODES: &[PermissionMode] = &[
    PermissionMode {
        id: Cow::Borrowed("read-only"),
        label: Cow::Borrowed("Read only"),
        description: Some(Cow::Borrowed(
            "Reads files, and asks before it changes anything or runs a command that would",
        )),
        standing: 1,
        startable: true,
        kept: true,
        asks_first: true,
        stored_as: None,
    },
    PermissionMode {
        id: Cow::Borrowed("auto"),
        label: Cow::Borrowed("Auto"),
        description: Some(Cow::Borrowed(
            "Changes files and runs commands in the project, and asks you before going beyond it",
        )),
        standing: 3,
        startable: true,
        kept: true,
        asks_first: false,
        stored_as: None,
    },
    PermissionMode {
        id: Cow::Borrowed("auto-review"),
        label: Cow::Borrowed("Auto review"),
        description: Some(Cow::Borrowed(
            "Changes files and runs commands in the project, and Codex's reviewer decides what \
             goes beyond it",
        )),
        standing: 4,
        startable: true,
        kept: true,
        asks_first: false,
        stored_as: Some(StoredMode {
            mode: Cow::Borrowed("auto"),
            reviewer: Cow::Borrowed("auto_review"),
        }),
    },
    PermissionMode {
        id: Cow::Borrowed("full-access"),
        label: Cow::Borrowed("Full access"),
        description: Some(Cow::Borrowed(
            "Changes anything and runs anything without asking",
        )),
        standing: 5,
        startable: true,
        kept: false,
        asks_first: false,
        stored_as: None,
    },
];

pub const CODEX_HARNESS: Description = Description {
    id: Cow::Borrowed(ID),
    product: Cow::Borrowed("Codex"),
    name: Cow::Borrowed("Codex"),
    binary: Cow::Borrowed("codex"),
    dir_var: Cow::Borrowed(CODEX_HOME_VAR),
    default_dir: Cow::Borrowed(".codex"),
    setup: crate::adapter::Setup {
        command: Some(Cow::Borrowed("npm install -g @openai/codex")),
        link: Cow::Borrowed("https://developers.openai.com/codex/cli"),
        oldest: None,
    },
    sign_in: crate::adapter::SignIn {
        terminal: Cow::Borrowed("codex login"),
        browser: Cow::Borrowed(&[Cow::Borrowed("login")]),
        status: Cow::Borrowed(&[Cow::Borrowed("login"), Cow::Borrowed("status")]),
        one_at_a_time: true,
        hint: Cow::Borrowed("This account is not signed in to {product}. Run {binary} login in a terminal and sign in."),
        no_plan: Cow::Borrowed("This account has no plan limits to show. A login with an API key or a cloud provider has none, nor has {product} with no login; sign in with /login to see a plan's."),
        page: Cow::Borrowed("a sign-in page"),
        setup_command: Cow::Borrowed("codex"),
        setup_hint: Cow::Borrowed("Run it once in a terminal and sign in."),
    },
    models: Cow::Borrowed(&[crate::models::ModelEntry {
        id: Cow::Borrowed("default"),
        label: Cow::Borrowed("Codex"),
        tier: None,
    }]),
    efforts: Cow::Borrowed(&[
        Cow::Borrowed("minimal"),
        Cow::Borrowed("low"),
        Cow::Borrowed("medium"),
        Cow::Borrowed("high"),
        Cow::Borrowed("xhigh"),
    ]),
    model_list_complete: true,
    model_prefix: Cow::Borrowed(""),
    judge_models: Cow::Borrowed(&[Cow::Borrowed("gpt-6-luna"), Cow::Borrowed("gpt-5.6-luna")]),
    profiles: ProfileWords {
        noun: Cow::Borrowed("Codex profile"),
        file: Cow::Borrowed("{name}.config.toml"),
        base: Cow::Borrowed("config.toml"),
    },
    agent_alias: true,
    trust_scope: Some("Trust in a repository root also applies to its folders and linked worktrees without their own record."),
    goal_check: Cow::Borrowed("{product} checks its own work"),
    goal_met_checked: false,
    reads_only: crate::adapter::ReadsOnlyHold::Sandbox,
    caps: Caps {
        resumable: true,
        titles: true,
        acp: false,
        integrated: true,
        mints_own_id: true,
        turn_source: TurnSource::Log,
        heard: true,
        reports_mode: false,
        goes_back: true,
        forks: true,
        forks_at_message: true,
        fork_command: Some("/fork"),
        files_back: false,
        restarts_on_going_back: false,
        goes_on_after_limit: true,
        goes_on_from_notes: true,
        resumes_across_accounts: true,
        has_profiles: true,
        lists_models: true,
        default_model_only: true,
        knows_subagents: true,
        subagent_threads: true,
        title_from_terminal: false,
        commands: true,
        compacts_when_asked: true,
        reviews: true,
        compacts_at_figure: false,
        offers_step_tools: false,
        message_closes_questions: true,
        turn_models: false,
        send_now: SendNow::Steers,
        turn_usage: true,
        forgets_instructions: false,
        keeps_subagent_tools: true,
        draws_turn_bullets: false,
        terminal_effort: false,
        quit_presses: 0,
        asks_before_start: true,
        // Codex records no lifetime for its cache, which is taken to be an
        // hour.
        cold_after_minutes: Some(58),
        started_cold_after_minutes: None,
        carries: true,
        goals: Some(crate::goals::GoalEngine::Native),
        goal_budget: true,
    },
    conversation_policies: None,
    modes: Cow::Borrowed(CODEX_MODES),
};
