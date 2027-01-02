//! Chord core.
//!
//! Every pty, git query, filesystem watch, session index and hook lives here,
//! with no window attached: the desktop app wraps it in Tauri commands, the
//! remote daemon in a stream of JSON lines, and both hear from it through a
//! [`Sink`]. Rust owns state; whatever is on the other side owns pixels.
// Helpers used only by the unix tests are dead code in a Windows test build, which CI compiles with warnings denied.
#![cfg_attr(all(test, not(unix)), allow(dead_code))]

pub mod account;
pub mod account_logins;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub use chord_link::account_api;
pub use chord_link::account_crypto;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub use chord_link::account_devices;
#[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
pub mod account_here;
pub mod account_home;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub use chord_link::account_join;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub use chord_link::account_keys;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub use chord_link::account_phone;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub use chord_link::account_removals;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub use chord_link::account_signin;
pub use chord_link::account_store;
#[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
pub mod account_sync;
pub mod acp;
pub mod acp_rpc;
pub mod activity;
pub mod adapter;
pub mod agents;
pub mod antigravity;
pub mod antigravity_acp;
pub mod antigravity_agents;
mod antigravity_carry;
pub mod antigravity_history;
pub mod antigravity_index;
pub mod antigravity_install;
pub mod antigravity_limits;
pub mod antigravity_models;
pub mod antigravity_pty;
pub mod antigravity_records;
pub mod api;
pub mod briefings;
pub mod browser;
pub mod browser_stream;
pub mod caller;
pub mod carry;
mod carry_files;
pub mod chats;
mod claude_carry;
pub mod claude_goals;
pub mod claude_harness;
pub mod claude_history;
pub mod claude_install;
mod claude_judge;
mod claude_place;
pub mod claude_records;
mod claude_steps;
pub mod claude_stream;
pub mod client;
pub mod cloning;
pub mod cmd_shim;
pub mod codex;
pub mod codex_app_server;
mod codex_carry;
mod codex_commands;
mod codex_elicitation;
pub mod codex_harness;
pub mod codex_history;
pub mod codex_install;
mod codex_judge;
pub mod codex_models;
mod codex_place;
pub mod codex_profiles;
pub mod codex_records;
pub mod codex_rollout;
pub(crate) mod codex_settings;
pub mod conduct_questions;
pub mod continue_work;
pub mod conversation_policy;
pub mod cwd;
#[cfg(unix)]
pub mod daemon;
pub mod default_branch;
pub mod desktop_host;
pub mod document_images;
pub mod env;
pub mod events;
pub mod executable;
pub mod files;
pub mod foreign_db;
pub mod git;
mod git_untracked;
pub mod goal_loop;
pub mod goal_watch;
pub mod goals;
pub mod going_on;
#[cfg(test)]
mod harness_conformance;
#[cfg(test)]
mod harness_literals;
mod held_moves;
mod history_chain;
pub mod history_part;
mod history_picture;
mod history_repair;
pub mod home;
pub mod hook;
pub mod hub;
pub mod installer;
pub mod integrated;
pub(crate) mod json_text;
pub mod judge;
pub mod kept_asks;
pub mod kept_name;
pub mod known;
pub mod last_end;
mod late;
pub mod limits;
mod listeners;
pub mod mailbox;
pub mod manifest;
pub mod manifest_harness;
mod manifest_hooks;
mod manifest_records;
pub mod manifest_save;
#[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
pub mod manifest_sync;
pub mod mcp;
mod mcp_apps;
pub mod media_copies;
mod message_authors;
pub mod migrate;
mod needs_user;
pub mod network;
mod newer_keys;
pub mod notes;
mod notifications;
mod one_at_a_time;
mod one_row;
#[cfg(all(test, unix))]
mod one_row_tests;
pub mod page_files;
pub mod plugins;
mod presentations;
mod process_tree;
pub mod processes;
pub mod project;
pub mod protocol;
pub mod pty;
pub mod records;
pub(crate) mod review_worker;
pub mod reviewer;
pub(crate) mod reviewer_here;
pub(crate) mod reviewer_pool;
mod row_limits;
mod trust;
pub use chord_link::relay;
pub mod push_hook;
#[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
pub mod relay_client;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub mod relay_host;
pub mod remote_path;
#[cfg(unix)]
pub mod remote_service;
#[cfg(all(
    unix,
    any(target_os = "macos", target_os = "windows", target_os = "linux")
))]
pub mod remote_signin;
#[cfg(unix)]
pub mod remote_update;
pub mod rewind;
pub mod run;
pub mod running;
#[cfg(any(test, feature = "test-support"))]
pub mod scratch;
pub mod secret_channel;
pub mod secrets;
pub mod selection;
pub mod served;
pub mod session_store;
pub mod sessions_held;
pub mod settings;
pub mod setup;
pub mod shell;
pub(crate) mod short_lived;
pub mod show;
pub mod sign_in;
pub mod ssh_alias;
pub mod ssh_leftovers;
mod stores;
mod stream_bytes;
pub mod styles;
pub mod take_work;
pub mod taken;
mod tally;
pub mod team;
pub mod transcripts;
pub mod tree_read;
pub mod usage;
pub mod user_command;
pub mod version;
mod vt;
mod wait_words;
pub mod watch;
// Fetched by the app on the user's machine only. A build against musl,
// which is the daemon's, has no HTTPS client and serves no web images.
#[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
pub mod web_images;
pub mod window_records;
pub mod work_snapshot;
pub mod work_state;
pub mod workflow;

pub use api::{Core, DetectReport, DirEntry, SessionIdentified, Spawned, SESSION_IDENTIFIED};
pub use client::Connection;
pub use events::{Output, Sink};

pub mod models;
pub mod profiles;

#[cfg(test)]
mod history_paging_tests;

mod history_read_cache;

pub mod command_effects;
pub(crate) mod command_review;
#[cfg(test)]
mod history_subagent_paging_tests;
