//! The agents that speak the Agent Client Protocol, as the generic driver
//! needs to know them. None is a harness of the workbench's on this alone:
//! an agent's adapter names the protocol its integrated sessions take.

use crate::acp::{Acp, Busy, Meta, Profile, Uses};

/// Antigravity CLI, started as `agy acp`. A prompt sent while a turn runs
/// steers that turn. It updates itself only when the user asks, so that a
/// session's binary does not change under it.
///
/// A tool that writes a file names it under `Path`.
pub static ANTIGRAVITY: Profile = Profile {
    name: "antigravity",
    label: "Antigravity CLI",
    binary: "agy",
    args: &["acp"],
    env: &[("AGY_CLI_DISABLE_AUTO_UPDATE", "true")],
    busy: Busy::Steers,
    uses: Uses {
        resume: true,
        load: true,
        close: true,
    },
    meta: Meta {
        system_prompt_append: Some(&["antigravity", "systemPrompt", "append"]),
    },
    modes: crate::antigravity::ANTIGRAVITY_MODES,
    path_keys: &["Path"],
};

pub static ANTIGRAVITY_ACP: Acp = Acp::new(&ANTIGRAVITY);
