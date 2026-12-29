//! Antigravity CLI as the generic Agent Client Protocol driver needs to know
//! it. Its adapter names this as the protocol its integrated sessions take.

use crate::acp::{Acp, Busy, Meta, OwnTools, Profile, ReadsOnly, Trust, Uses};

/// Antigravity CLI, started as `agy acp`. A prompt sent while a turn runs
/// steers that turn. It updates itself only when the user asks, so that a
/// session's binary does not change under it.
///
/// `agy acp` opens every conversation, a resumed one too, in Default,
/// whatever the user's `agentMode` says, where its terminal starts in that
/// setting. So a session given no mode is put in the one the setting
/// gives, Auto where it holds none, as the terminal would start.
///
/// Its Plan mode never edits the project (it writes only its own plan,
/// under its own folder), so reading only is held by it. It asks before a
/// command in Default and in Accept edits, but for a command the user's own
/// allow rules for `agy` let run; in Auto it runs one unasked unless its
/// own review judges it irreversible. The global command hook checks
/// held pushes and pull requests in every mode. A tool that writes a file
/// names it under `Path`. It fails a
/// turn by a message that begins with a warning sign, and answers the
/// prompt as an end with no usage.
///
/// It reaches Chord's tools only through the `chord` server of its global
/// configuration, which Chord installs, since a server given in
/// `session/new` cannot be given a timeout and gives up on a call after
/// three minutes, where Chord's waiting tools wait for half an hour. That
/// server inherits the `agy acp` process's environment, so it is the
/// session's own. `agy` asks before each call of it in every mode, and the
/// driver allows a call of Chord's tools that run unasked by the rule
/// Chord's hooks apply in a terminal.
///
/// In ACP it never asks whether the folder is trusted, and runs the
/// folder's own `.agents` hooks and servers regardless, so a session
/// starts only in a folder the user's own settings for it trust, or whose
/// project they do. For a linked worktree Chord offers to add the main
/// checkout to those settings.
///
/// Under an account, which is a home of its own, it runs under that home,
/// and reads its mode from the settings there. A conversation is not
/// started under a home with no login, since `agy acp` would ask for a
/// sign-in with no terminal to ask in.
pub static ANTIGRAVITY: Profile = Profile {
    name: "antigravity",
    label: "Antigravity CLI",
    binary: "agy",
    args: &["acp"],
    start_args: Some(crate::antigravity::start_args),
    env: &[("AGY_CLI_DISABLE_AUTO_UPDATE", "true")],
    busy: Busy::Steers,
    uses: Uses {
        resume: true,
        load: true,
        close: true,
        fork: true,
    },
    meta: Meta {
        system_prompt_append: Some(&["antigravity", "systemPrompt", "append"]),
        tier: Some(&["antigravity", "tier"]),
    },
    modes: crate::antigravity::ANTIGRAVITY_MODES,
    modeless: false,
    settings_mode: Some(crate::antigravity::user_mode),
    reads_only: ReadsOnly::Mode(crate::antigravity::READS_ONLY_MODE),
    asks_commands: &["default", "accept-edits"],
    path_keys: &["Path"],
    config_paths: &[],
    failed_text: Some("\u{26a0}"),
    own_tools: Some(OwnTools {
        missing: crate::antigravity::ANTIGRAVITY_NO_TOOLS,
        without: crate::antigravity::ANTIGRAVITY_TOOLLESS,
        run_hook: crate::integrated::RunHook {
            installed: crate::antigravity_install::check_run_hook,
            supported: crate::antigravity::check_hold,
        },
        approves: crate::antigravity_install::approves_in_conversation,
        names_call: Some(crate::antigravity_history::mcp_call),
        server_tool: crate::antigravity_install::server_tool,
        own_server: crate::antigravity_install::own_server,
        names_asked: Some(crate::antigravity_history::asked_call),
    }),
    trust: Some(Trust {
        project: crate::antigravity::trust_project,
        trusted: crate::antigravity::user_trusts,
        record: crate::antigravity::record_checked,
    }),
    compact: Some("/compact"),
    account_home: Some(crate::antigravity::conversation_signed_in),
};

pub static ANTIGRAVITY_ACP: Acp = Acp::new(&ANTIGRAVITY);
