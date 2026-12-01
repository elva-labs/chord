//! Antigravity CLI, run full-screen in a terminal as `agy`.
//!
//! It mints a fresh conversation's id itself, and resumes one with
//! `--conversation <id>`. The model goes with `--model`, the mode with
//! `--mode`, or with the session's own settings for Default, and the first
//! prompt with `--prompt-interactive`, the long form of `-i`, which runs it
//! and stays in the TUI. Each value is joined to its flag, so one that
//! begins with a dash is never read as a flag of its own.
//!
//! No start gives it a reasoning effort, so `--effort` is never sent and a
//! session runs at the effort its model and the user's settings give it.
//!
//! Chord installs nothing into its configuration, reads none of its records
//! and gives it no tool server, so its capabilities are those of a program
//! run in a terminal, as [`ANTIGRAVITY_HARNESS`] says.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::adapter::{
    name_session, plain_mode, prepare, program, AgentAdapter, Caps, Harness, LaunchCtx,
    PermissionMode, Surface,
};
use crate::env::find_on_path;

/// The folder under the home where Antigravity CLI keeps its settings, its
/// login's state, its records and the configuration it shares with the
/// Antigravity app. No variable moves it; only the home does.
pub const ANTIGRAVITY_DIR: &str = ".gemini";

/// Why a session that follows a workflow does not start on Antigravity CLI:
/// it is given none of Chord's tools, which a workflow is directed through.
pub const ANTIGRAVITY_NO_WORKFLOW: &str = "Antigravity CLI is not given Chord's tools, so an Antigravity CLI session cannot follow a workflow. Choose Claude Code or Codex for the workflow's orchestrator, or pick Antigravity CLI to start it alone.";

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
/// What is not known of `agy` 1.5.20:
///
/// - The standings hold for the user's `toolPermission` setting left as it
///   comes, `request-review`. Whether `always-proceed` lets a mode go
///   further than its standing, so that Default would ask nothing, is not
///   known.
const ANTIGRAVITY_MODES: &[PermissionMode] = &[
    PermissionMode {
        asks_first: true,
        ..plain_mode("default", "Default", 1, true, true)
    },
    plain_mode("accept-edits", "Accept edits", 2, true, true),
    plain_mode("auto", "Auto", 4, true, true),
    plain_mode("plan", "Plan", 0, true, false),
];

/// What Antigravity CLI is and what Chord can do with it.
///
/// No variable moves its folder, so its directory variable is empty, and
/// an account names no directory for it: a session runs on the user's own
/// login whatever account the project is on.
///
/// Of the capabilities, only `mints_own_id` is true. Every other is false,
/// or the side [`Caps::NONE`] takes:
///
/// - It mints a fresh conversation's id, and nothing tells Chord the id: no
///   hook of Chord's runs in it and none of its records are read. So a
///   session Chord starts is never resumed, and `resumable` is false. A
///   row is not kept across a restart, since it has no id; its conversation
///   is left to `agy`'s own `--conversation` and `-c`. A resume given an id
///   goes as `--conversation <id>`.
/// - `turn_source` is hooks, and no hooks are installed for it, so none of
///   its turns are heard, and `heard` is false.
/// - No title, mode, model, usage or subagent is read of it, since none of
///   its records are read and none of its hooks run.
/// - It runs only in a terminal: there is no integrated session, nothing
///   driven over ACP, no slash commands listed and no going back.
/// - It names the terminal by its state, which is no name the user gave, so
///   `title_from_terminal` is false.
/// - Chord lists none of its models, so a start names one only where the
///   caller gives it, and the user's own default runs otherwise.
/// - It is given no instructions, so none are forgotten on a resume.
pub static ANTIGRAVITY_HARNESS: Harness = Harness {
    id: "antigravity",
    product: "Antigravity CLI",
    name: "Antigravity",
    binary: "agy",
    dir_var: "",
    default_dir: ANTIGRAVITY_DIR,
    sign_in: "agy",
    caps: Caps {
        mints_own_id: true,
        ..Caps::NONE
    },
    modes: ANTIGRAVITY_MODES,
};

pub struct Antigravity;

/// The session's own settings, given as one `--settings`, which `agy` lays
/// over the user's settings file for this session alone and never saves:
///
/// - `notifications` makes it write an OSC 9 message to the terminal when
///   it waits on a permission and when it is ready for input, which no
///   hook of its says.
/// - `agentMode` is the empty string for Default, which has no value of
///   `--mode`.
///
/// A list given here replaces the user's own for the session, where an
/// object is merged key by key. So no `trustedWorkspaces` and no
/// `permissions` are given: a list there would drop the user's own trust,
/// or their own `allow`, `deny` or `ask`, for the session.
fn session_settings(default: bool) -> String {
    let mut settings = serde_json::json!({ "notifications": true });
    if default {
        settings["agentMode"] = serde_json::json!("");
    }
    format!("--settings={settings}")
}

/// The flags for the mode a session starts in: the session's own settings,
/// and `--mode` for a mode that has a value of it. Default, which is also
/// the mode a start that names none begins in, goes in the settings. Any
/// other mode is refused.
fn mode_flags(ctx: &LaunchCtx) -> Result<Vec<String>, String> {
    match ctx.mode {
        None | Some("default") => Ok(vec![session_settings(true)]),
        Some(mode) if ANTIGRAVITY_HARNESS.starts_in(mode) => {
            Ok(vec![session_settings(false), format!("--mode={mode}")])
        }
        Some(mode) => Err(format!("{mode:?} is not a mode Antigravity CLI starts in")),
    }
}

impl Antigravity {
    /// The command for a start or a resume whose own flags are `args`: the
    /// mode, the model and the first prompt follow them.
    fn command(&self, ctx: &LaunchCtx, mut args: Vec<String>) -> Result<Surface, String> {
        if ctx.instructions.is_some() {
            return Err(ANTIGRAVITY_NO_WORKFLOW.into());
        }
        let binary = self.detect(ctx.env).ok_or_else(|| {
            "agy was not found on your PATH. Install Antigravity CLI, or check that it is on \
             the PATH your login shell sets up."
                .to_string()
        })?;
        args.extend(mode_flags(ctx)?);
        if let Some(model) = ctx.model {
            args.push(format!("--model={model}"));
        }
        if let Some(prompt) = ctx.prompt {
            args.push(format!("--prompt-interactive={prompt}"));
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();

        let mut command = program(binary, &args, ctx.env);
        prepare(&mut command, ctx.project, ctx.env);
        name_session(&mut command, ctx);
        Ok(Surface::Pty(command))
    }
}

impl AgentAdapter for Antigravity {
    fn harness(&self) -> &'static Harness {
        &ANTIGRAVITY_HARNESS
    }

    fn detect(&self, vars: &HashMap<String, String>) -> Option<PathBuf> {
        find_on_path(vars, self.harness().binary)
    }

    fn launch(&self, ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
        self.command(ctx, vec![])
    }

    fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
        self.command(ctx, vec![format!("--conversation={session}")])
    }
}

#[cfg(test)]
#[path = "antigravity_tests.rs"]
mod tests;
