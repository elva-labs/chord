//! Chord, the desktop app.
//!
//! The core lives in its own crate with no window attached; this is the
//! window. Every command is a thin wrapper that routes by the path or id it
//! was given: a plain one goes to the core here, a `chord://<machine id>`
//! one to the same core on that machine (see `remote`). Either way the work
//! runs on the blocking pool, since a synchronous Tauri command runs on the
//! main thread, the one that paints the window, and a `git status` on a
//! large tree or a slow `.zshrc` would freeze the UI for as long as it took.
// Helpers used only by the unix tests are dead code in a Windows test build, which CI compiles with warnings denied.
#![cfg_attr(all(test, not(unix)), allow(dead_code))]

mod account_key;
mod browser;
mod browser_keys;
mod browser_page;
mod chrome;
mod earlier;
mod ending;
mod frame_guard;
#[cfg(target_os = "macos")]
mod frame_ipc;
mod keep_awake;
mod launch;
mod leaving;
mod local_daemon;
mod menu;
mod notices;
#[cfg(target_os = "macos")]
mod only_copy;
mod page_files;
mod page_watch;
mod power;
#[cfg(all(debug_assertions, target_os = "macos"))]
mod probe;
mod relay;
mod remote;
mod remote_files;
mod welcome;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chord_core::account::Dirs;
use chord_core::events::Both;
use chord_core::hub::Hub;
use chord_core::reviewer::services::KeyChange;
use chord_core::served::Served;
use chord_core::{Core, Output, Sink};
use serde::Serialize;
use serde_json::{json, Value};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager, State};

use local_daemon::LocalDaemon;
use remote::{route, with_host, with_host_id, Remotes, Route};

/// The core's events, straight to the window.
struct TauriSink(AppHandle);

impl Sink for TauriSink {
    fn emit(&self, event: &str, payload: Value) {
        if event == chord_core::account_here::ACCOUNT_CHANGED {
            if let Some(relay) = self.0.try_state::<Arc<relay::Relay>>() {
                relay.lists.changed();
                relay.account_changed(&self.0);
            }
        }
        let _ = self.0.emit(event, payload);
    }
}

/// Of the events the hub over this desktop's core makes itself, the one
/// the window hears from it: the size a terminal runs at. Which machines
/// are attached and the questions they put reach the window otherwise.
struct SizesToWindow(Arc<dyn Sink>);

impl Sink for SizesToWindow {
    fn emit(&self, event: &str, payload: Value) {
        if event == chord_core::hub::PTY_SIZED {
            self.0.emit(event, payload);
        }
    }
}

/// A pty's bytes to the window on a Tauri `Channel`. Channels are built for
/// ordered, high-throughput delivery and are what Tauri itself uses for child
/// process output; the event system is explicitly not for low latency or high
/// throughput, so it carries lifecycle only.
fn to_channel(channel: Channel) -> Output {
    Box::new(move |bytes| {
        channel
            .send(InvokeResponseBody::Raw(bytes.to_vec()))
            .is_ok()
    })
}

/// A pty this window started: its bytes to the window's channel and to the
/// hub's ring, from which a machine attached to this desktop follows it.
/// The ring keeps reading across a reload. Reattaching replaces the old
/// channel, whose callback id may have been reused by the new document.
fn to_window_and_hub(channel: Channel, hub: Arc<Hub>, id: &str) -> Output {
    hub.ring_here(id);
    let id = id.to_string();
    let _ = hub.attach_here(&id, to_channel(channel));
    Box::new(move |bytes| {
        hub.output(&id, bytes);
        hub.followed(&id)
    })
}

/// Runs a closure on the blocking pool and waits for it.
async fn blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| format!("the task failed: {e}"))?
}

fn value<T: Serialize>(result: T) -> Result<Value, String> {
    serde_json::to_value(result).map_err(|e| format!("could not encode the result: {e}"))
}

/// Runs a command against the core here, or forwards it to the host the
/// route names, with the same parameters.
async fn routed<T, F>(
    core: Arc<Core>,
    remotes: Arc<Remotes>,
    route: Route,
    method: &'static str,
    params: impl FnOnce(String) -> Value + Send + 'static,
    local: F,
) -> Result<Value, String>
where
    T: Serialize + Send + 'static,
    F: FnOnce(&Core, &str) -> Result<T, String> + Send + 'static,
{
    match route {
        Route::Local(rest) => blocking(move || local(&core, &rest).and_then(value)).await,
        Route::Remote { host, rest } => {
            blocking(move || remotes.connection(&host)?.call(method, params(rest))).await
        }
    }
}

/// [`routed`], for an answer that names paths: one from another machine goes
/// through `homeward`, which puts its host back on them.
async fn routed_homeward<T, F>(
    core: Arc<Core>,
    remotes: Arc<Remotes>,
    route: Route,
    method: &'static str,
    params: impl FnOnce(String) -> Value + Send + 'static,
    homeward: fn(&str, Value) -> Value,
    local: F,
) -> Result<Value, String>
where
    T: Serialize + Send + 'static,
    F: FnOnce(&Core, &str) -> Result<T, String> + Send + 'static,
{
    let host = match &route {
        Route::Local(_) => None,
        Route::Remote { host, .. } => Some(host.clone()),
    };
    let answer = routed(core, remotes, route, method, params, local).await?;
    Ok(match host {
        Some(host) => homeward(&host, answer),
        None => answer,
    })
}

/// What the app found on the machine: the agents, git, and how to install
/// each that is missing. `fresh` reads the login shell again first.
#[tauri::command]
async fn setup_checks(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    fresh: Option<bool>,
    path: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let fresh = fresh.unwrap_or(false);
    blocking(move || match path.as_deref().map(route) {
        None | Some(Route::Local(_)) => core.setup_checks(fresh).and_then(value),
        Some(Route::Remote { host, .. }) => remotes
            .connection(&host)?
            .call("setup_checks", json!({"fresh": fresh})),
    })
    .await
}

/// The manifest files on this machine, as the Setup tab lists them.
#[tauri::command]
async fn manifest_harnesses(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    path: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match path.as_deref().map(route) {
        None | Some(Route::Local(_)) => core.manifest_harnesses().and_then(value),
        Some(Route::Remote { host, .. }) => remotes
            .connection(&host)?
            .call("manifest_harnesses", Value::Null),
    })
    .await
}

/// Turns the manifest in `file` on or off for the next start. Turning it
/// on takes `hash`, the hash its listing gave.
#[tauri::command]
async fn manifest_harness_set(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    path: Option<String>,
    file: String,
    on: bool,
    hash: Option<String>,
) -> Result<(), String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match path.as_deref().map(route) {
        None | Some(Route::Local(_)) => core.manifest_harness_set(&file, on, hash.as_deref()),
        Some(Route::Remote { host, .. }) => remotes
            .connection(&host)?
            .call(
                "manifest_harness_set",
                json!({"file": file, "on": on, "hash": hash}),
            )
            .map(|_| ()),
    })
    .await
}

/// Removes the manifest in `file` from this machine, where it still has
/// `hash`, the hash its listing gave.
#[tauri::command]
async fn manifest_harness_remove(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    path: Option<String>,
    file: String,
    hash: String,
) -> Result<(), String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match path.as_deref().map(route) {
        None | Some(Route::Local(_)) => core.manifest_harness_remove(&file, &hash),
        Some(Route::Remote { host, .. }) => remotes
            .connection(&host)?
            .call(
                "manifest_harness_remove",
                json!({"file": file, "hash": hash}),
            )
            .map(|_| ()),
    })
    .await
}

/// Checks a manifest an agent asked to save: the file it would be written
/// to and its text, or why it will not do.
#[tauri::command]
async fn manifest_check(
    core: State<'_, Arc<Core>>,
    fields: Value,
    replaces: Option<String>,
    today: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || {
        core.manifest_check(&fields, replaces.as_deref(), &today)
            .and_then(value)
    })
    .await
}

/// Writes a manifest as it was checked, off.
#[tauri::command]
async fn manifest_write(
    core: State<'_, Arc<Core>>,
    file: String,
    text: String,
    hash: String,
    previous: Option<String>,
) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || core.manifest_write(&file, &text, &hash, previous.as_deref())).await
}

/// Takes back a manifest written as `hash`, while it is still so.
#[tauri::command]
async fn manifest_undo(
    core: State<'_, Arc<Core>>,
    file: String,
    hash: String,
    previous: Option<String>,
) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || core.manifest_undo(&file, &hash, previous.as_deref())).await
}

/// The folder the manifest files are kept in, made where it is missing.
#[tauri::command]
async fn manifest_folder(core: State<'_, Arc<Core>>) -> Result<String, String> {
    let core = Arc::clone(&core);
    blocking(move || core.manifest_folder()).await
}

/// The harnesses the core on the machine `path` is on drives, described:
/// this machine's when no path is given.
#[tauri::command]
async fn agent_harnesses(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    path: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        let mut list = match path.as_deref().map(route) {
            None | Some(Route::Local(_)) => value(core.harnesses()),
            Some(Route::Remote { host, .. }) => remotes
                .connection(&host)?
                .call("agent_harnesses", Value::Null),
        }?;
        chord_core::conversation_policy::prepare_catalogue(&mut list);
        Ok(list)
    })
    .await
}

#[tauri::command]
async fn agent_detect(core: State<'_, Arc<Core>>, id: String) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.detect(&id).and_then(value)).await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn pty_spawn(
    core: State<'_, Arc<Core>>,
    hub: State<'_, Arc<Hub>>,
    remotes: State<'_, Arc<Remotes>>,
    app: AppHandle,
    agent: String,
    project: String,
    cwd: Option<String>,
    session: Option<String>,
    token: Option<String>,
    prompt: Option<String>,
    model: Option<String>,
    mode: Option<String>,
    most_mode: Option<String>,
    effort: Option<String>,
    config_dir: Option<String>,
    profile: Option<String>,
    instructions: Option<String>,
    start_only: Option<bool>,
    afresh: Option<bool>,
    compact_at: Option<u64>,
    cache_ttl: Option<String>,
    bring_back: Option<bool>,
    delegated: Option<bool>,
    starter: Option<String>,
    made_worktree: Option<bool>,
    plugin_start: Option<String>,
    continues: Option<String>,
    name: Option<String>,
    harness_agent: Option<String>,
    agent_settings: Option<chord_core::integrated::AgentValues>,
    cols: u16,
    rows: u16,
    about: Option<Value>,
    on_output: Channel,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let hub = Arc::clone(&hub);
    let remotes = Arc::clone(&remotes);
    // A working directory is on the project's machine, with or without the
    // host on it.
    let cwd = cwd.map(|cwd| match route(&cwd) {
        Route::Remote { rest, .. } => rest,
        Route::Local(cwd) => cwd,
    });
    blocking(move || match route(&project) {
        Route::Local(project) => {
            let spawned = core.spawn(
                &agent,
                Path::new(&project),
                cwd.as_deref().map(Path::new),
                session,
                token.as_deref(),
                prompt.as_deref(),
                model.as_deref(),
                mode.as_deref(),
                effort.as_deref(),
                config_dir.as_deref(),
                profile.as_deref(),
                instructions.as_deref(),
                start_only.unwrap_or(false),
                afresh.unwrap_or(false),
                compact_at,
                cache_ttl.as_deref(),
                bring_back.unwrap_or(false),
                delegated.unwrap_or(false),
                starter.as_deref(),
                made_worktree.unwrap_or(false),
                plugin_start.as_deref(),
                continues.as_deref(),
                name.as_deref(),
                harness_agent.as_deref(),
                &agent_settings.clone().unwrap_or_default(),
                chord_core::api::StartHold {
                    kept: None,
                    most: most_mode.clone(),
                    precaution: false,
                },
                cols,
                rows,
                |id| to_window_and_hub(on_output, hub, id),
            )?;
            value(spawned)
        }
        Route::Remote { host, rest } => {
            let connection = remotes.connection(&host)?;
            let spawned = connection.call(
                "pty_spawn",
                json!({ "agent": agent, "project": rest, "cwd": cwd, "session": session, "token": token, "prompt": prompt, "model": model, "mode": mode, "mostMode": most_mode, "effort": effort, "configDir": config_dir, "profile": profile, "instructions": instructions, "startOnly": start_only.unwrap_or(false), "afresh": afresh.unwrap_or(false), "compactAt": compact_at, "cacheTtl": cache_ttl, "bringBack": bring_back.unwrap_or(false), "delegated": delegated.unwrap_or(false), "starter": starter, "madeWorktree": made_worktree.unwrap_or(false), "pluginStart": plugin_start, "continues": continues, "name": name, "harnessAgent": harness_agent, "agentSettings": agent_settings.unwrap_or_default(), "cols": cols, "rows": rows, "about": remote::about_outward(about, &rest) }),
            )?;
            let id = spawned["ptyId"].as_str().ok_or("no pty id")?.to_string();
            connection.attach_terminal(
                &id,
                to_channel(on_output.clone()),
                Some(remote::reset_to(app.clone(), &host, &id, on_output)),
            );
            Ok(json!({ "ptyId": with_host_id(&host, &id), "sessionId": spawned["sessionId"], "mostMode": spawned["mostMode"] }))
        }
    })
    .await
}

/// Starts an agent as an integrated session, on the machine the project is
/// on. Its news arrives as `integrated_event`, with the host on its id for
/// a session elsewhere.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn integrated_start(
    briefing: Option<chord_core::briefings::Briefing>,
    policy: Option<chord_core::conversation_policy::Selection>,
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    cwd: Option<String>,
    session: Option<String>,
    token: Option<String>,
    model: Option<String>,
    mode: Option<String>,
    most_mode: Option<String>,
    effort: Option<String>,
    config_dir: Option<String>,
    profile: Option<String>,
    instructions: Option<String>,
    start_only: Option<bool>,
    afresh: Option<bool>,
    compact_at: Option<u64>,
    cache_ttl: Option<String>,
    reads_only: Option<bool>,
    starter: Option<String>,
    made_worktree: Option<bool>,
    plugin_start: Option<String>,
    continues: Option<String>,
    name: Option<String>,
    team: Option<String>,
    again: Option<bool>,
    from_here: Option<bool>,
    last_chosen: Option<chord_core::api::LastChosen>,
    joining: Option<chord_core::run::Joining>,
    wrap_up_at: Option<u64>,
    account: Option<chord_core::account::Dirs>,
    about: Option<Value>,
    fork: Option<chord_core::api::ForkFrom>,
    forked: Option<chord_core::api::UnsaidFork>,
    harness_agent: Option<String>,
    agent_settings: Option<chord_core::integrated::AgentValues>,
) -> Result<Value, String> {
    let agent_settings = agent_settings.unwrap_or_default();
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    // The session forked runs on the same machine as the fork, which knows
    // it without the host on its id.
    let fork = fork.map(|fork| chord_core::api::ForkFrom {
        run: match route(&fork.run) {
            Route::Remote { rest, .. } => rest,
            Route::Local(run) => run,
        },
        ..fork
    });
    let cwd = cwd.map(|cwd| match route(&cwd) {
        Route::Remote { rest, .. } => rest,
        Route::Local(cwd) => cwd,
    });
    blocking(move || match route(&project) {
        Route::Local(project) => value(core.integrated_start(
            briefing,
            &agent,
            Path::new(&project),
            cwd.as_deref().map(Path::new),
            session,
            token.as_deref(),
            model.as_deref(),
            mode.as_deref(),
            effort.as_deref(),
            config_dir.as_deref(),
            profile.as_deref(),
            instructions.as_deref(),
            start_only.unwrap_or(false),
            afresh.unwrap_or(false),
            compact_at,
            cache_ttl.as_deref(),
            reads_only,
            starter.as_deref(),
            made_worktree.unwrap_or(false),
            plugin_start.as_deref(),
            continues.as_deref(),
            name.as_deref(),
            team.as_deref(),
            again.unwrap_or(false),
            from_here.unwrap_or(false),
            last_chosen.unwrap_or_default(),
            joining,
            wrap_up_at,
            account.clone(),
            fork.clone()
                .map(chord_core::api::Forking::From)
                .or(forked.clone().map(chord_core::api::Forking::Again)),
            harness_agent.as_deref(),
            agent_settings.clone(),
            policy,
chord_core::api::StartHold { kept: None, most: most_mode.clone(), precaution: false },
)?),
        Route::Remote { host, rest } => {
            let connection = remotes.connection(&host)?;
            if policy.is_some() {
                let harnesses = connection.call("agent_harnesses", Value::Null)?;
                if !chord_core::conversation_policy::offered(&harnesses, &agent) {
                    return Err("This host uses native permission modes for this harness".into());
                }
            }
            let started = connection.call(
                "integrated_start",
                json!({ "briefing": briefing, "policy": policy, "agent": agent, "project": rest, "cwd": cwd, "session": session, "token": token, "model": model, "mode": mode, "mostMode": most_mode, "effort": effort, "configDir": config_dir, "profile": profile, "instructions": instructions, "startOnly": start_only.unwrap_or(false), "afresh": afresh.unwrap_or(false), "compactAt": compact_at, "cacheTtl": cache_ttl, "readsOnly": reads_only, "starter": starter, "madeWorktree": made_worktree.unwrap_or(false), "pluginStart": plugin_start, "continues": continues, "name": name, "team": team, "again": again.unwrap_or(false), "fromHere": from_here.unwrap_or(false), "lastChosen": last_chosen.unwrap_or_default(), "joining": joining, "wrapUpAt": wrap_up_at, "account": account, "fork": fork.as_ref().map(|fork| json!({ "run": fork.run, "message": fork.message })), "forked": forked, "harnessAgent": harness_agent, "agentSettings": agent_settings, "about": remote::about_outward(about, &rest) }),
            )?;
            let id = started["id"].as_str().ok_or("no session id")?;
            let id = with_host_id(&host, id);
            Ok(json!({ "id": id, "sessionId": started["sessionId"], "ledNone": started["ledNone"], "briefing": started["briefing"] }))
        }
    })
    .await
}

fn name_trust_paths(host: &str, status: &mut Value) {
    for key in ["resolved", "target", "moveFolder"] {
        if let Some(path) = status[key].as_str() {
            status[key] = json!(with_host(host, path));
        }
    }
}

/// Reads the folder trust record on the machine that would start the session.
#[tauri::command]
async fn integrated_trust_status(
    move_from: Option<chord_core::account_here::MoveFrom>,
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    cwd: Option<String>,
    config_dir: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let cwd = cwd.map(|cwd| match route(&cwd) {
        Route::Remote { rest, .. } => rest,
        Route::Local(cwd) => cwd,
    });
    blocking(move || match route(&project) {
        Route::Local(project) => match move_from {
            Some(source) => source.trust_status(&core, &agent, Path::new(&project), config_dir.as_deref()),
            None => core.integrated_trust_status(
            &agent,
            Path::new(cwd.as_deref().unwrap_or(&project)),
            config_dir.as_deref(),
        ),
        },
        Route::Remote { host, rest } => {
            let mut status = remotes.connection(&host)?.call(
                "integrated_trust_status",
                json!({ "agent": agent, "project": rest, "cwd": cwd, "configDir": config_dir, "moveFrom": move_from }),
            )?;
            name_trust_paths(&host, &mut status);
            Ok(status)
        }
    })
    .await
}

/// Confirms the folder shown on the card on the project's machine.
#[tauri::command]
async fn integrated_trust(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    cwd: Option<String>,
    config_dir: Option<String>,
    expected: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let cwd = cwd.map(|cwd| match route(&cwd) {
        Route::Remote { rest, .. } => rest,
        Route::Local(cwd) => cwd,
    });
    blocking(move || match route(&project) {
        Route::Local(project) => {
            core.integrated_trust(
                &agent,
                Path::new(cwd.as_deref().unwrap_or(&project)),
                config_dir.as_deref(),
                expected.as_deref().map(Path::new),
            )?;
            Ok(Value::Null)
        }
        Route::Remote { host, rest } => {
            let expected = match expected.as_deref().map(route) {
                None => None,
                Some(Route::Remote { host: shown, rest }) if shown == host => Some(rest),
                _ => return Err("The folder to trust is on a different machine.".into()),
            };
            remotes.connection(&host)?.call(
                "integrated_trust",
                json!({ "agent": agent, "project": rest, "cwd": cwd, "configDir": config_dir, "expected": expected }),
            )
        }
    })
    .await
}

/// Signs an account in to an agent on this machine with the agent's own
/// sign-in command, which opens the browser here. A session on another
/// machine is never signed in from this one: its browser would open there.
#[tauri::command]
async fn sign_in(
    core: State<'_, Arc<Core>>,
    id: String,
    agent: String,
    config_dir: Option<String>,
) -> Result<chord_core::sign_in::Outcome, String> {
    let core = Arc::clone(&core);
    blocking(move || core.sign_in(&id, &agent, config_dir.as_deref())).await
}

/// Cancels a sign-in running on this machine.
#[tauri::command]
fn sign_in_cancel(core: State<'_, Arc<Core>>, id: String) -> bool {
    core.sign_in_cancel(&id)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn integrated_send(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    message: String,
    text: String,
    images: Option<Vec<chord_core::integrated::Image>>,
    answering: Option<Vec<String>>,
    sender: Option<Value>,
    user_request: Option<String>,
) -> Result<Value, String> {
    let images = images.unwrap_or_default();
    let answering = answering.unwrap_or_default();
    let user_request = user_request.filter(|_| sender.is_none());
    let remote_request = user_request.clone();
    let sender = chord_core::integrated::MessageSender::read(sender);
    let author = sender.clone();
    let (named, sent, typed, replying) = (
        message.clone(),
        images.clone(),
        text.clone(),
        answering.clone(),
    );
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_send",
        move |rest| {
            json!({ "id": rest, "message": named, "text": typed, "images": sent, "answering": replying, "sender": author, "userRequest": remote_request })
        },
        move |core, id| core.integrated_take_in(id, &message, &text, &images, &answering, sender, None, None, None, user_request.as_deref()),
    )
    .await
}

#[tauri::command]
async fn integrated_interrupt(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_interrupt",
        |rest| json!({ "id": rest }),
        |core, id| core.integrated_interrupt(id),
    )
    .await
}

#[tauri::command]
async fn integrated_send_now(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_send_now",
        |rest| json!({ "id": rest }),
        |core, id| core.integrated_send_now(id),
    )
    .await
}

#[tauri::command]
async fn integrated_withdraw(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    message: String,
) -> Result<Value, String> {
    let named = message.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_withdraw",
        move |rest| json!({ "id": rest, "message": named }),
        move |core, id| core.integrated_withdraw(id, &message),
    )
    .await
}

#[tauri::command]
async fn integrated_run(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    command: String,
    text: String,
    offered: bool,
) -> Result<Value, String> {
    let (named, typed) = (command.clone(), text.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_run",
        move |rest| json!({ "id": rest, "command": named, "text": typed, "offered": offered }),
        move |core, id| core.integrated_run(id, &command, &text, offered),
    )
    .await
}

#[tauri::command]
async fn integrated_stop_command(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    command: String,
) -> Result<Value, String> {
    let named = command.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_stop_command",
        move |rest| json!({ "id": rest, "command": named }),
        move |core, id| core.integrated_stop_command(id, &command),
    )
    .await
}

#[tauri::command]
async fn integrated_compact(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    instructions: Option<String>,
) -> Result<Value, String> {
    let told = instructions.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_compact",
        move |rest| json!({ "id": rest, "instructions": told }),
        move |core, id| core.integrated_compact(id, instructions.as_deref()),
    )
    .await
}

#[tauri::command]
async fn integrated_review(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    target: chord_core::integrated::ReviewTarget,
) -> Result<Value, String> {
    let told = target.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_review",
        move |rest| json!({ "id": rest, "target": told }),
        move |core, id| core.integrated_review(id, target.clone()),
    )
    .await
}

#[tauri::command]
async fn integrated_mcp_app(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    token: String,
    action: Value,
) -> Result<Value, String> {
    let params = json!({"token":token,"action":action});
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_mcp_app",
        move |rest| {
            let mut p = params;
            p["id"] = json!(rest);
            p
        },
        move |core, id| core.integrated_mcp_app(id, token, action),
    )
    .await
}

#[tauri::command]
async fn integrated_sign_in(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    server: String,
) -> Result<Value, String> {
    let named = server.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_sign_in",
        move |rest| json!({ "id": rest, "server": named }),
        move |core, id| core.integrated_sign_in(id, &server),
    )
    .await
}

#[tauri::command]
async fn integrated_answer(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    request: String,
    choice: chord_core::integrated::Choice,
    message: Option<String>,
    mark: Option<String>,
) -> Result<Value, String> {
    let (asked, said, put) = (request.clone(), message.clone(), mark.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_answer",
        move |rest| json!({ "id": rest, "request": asked, "choice": choice, "message": said, "mark": put }),
        move |core, id| core.integrated_answer(id, &request, choice, message.as_deref(), mark.as_deref()),
    )
    .await
}

#[tauri::command]
async fn integrated_reply(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    request: String,
    answers: Option<Vec<Vec<String>>>,
    mark: Option<String>,
) -> Result<Value, String> {
    let (asked, said, put) = (request.clone(), answers.clone(), mark.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_reply",
        move |rest| json!({ "id": rest, "request": asked, "answers": said, "mark": put }),
        move |core, id| core.integrated_reply(id, &request, answers.as_deref(), mark.as_deref()),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn integrated_configure(
    policy: Option<chord_core::conversation_policy::Policy>,
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    model: Option<String>,
    mode: Option<String>,
    effort: Option<String>,
    reads_only: Option<bool>,
    agent: Option<chord_core::integrated::AgentValues>,
) -> Result<Value, String> {
    let agent = agent.unwrap_or_default();
    let named = json!({ "policy": policy, "model": model, "mode": mode, "effort": effort, "readsOnly": reads_only, "agent": agent });
    let reply = routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_configure",
        move |rest| {
            let mut params = named;
            params["id"] = json!(rest);
            params
        },
        move |core, id| {
            core.integrated_configure(
                id,
                model.as_deref(),
                mode.as_deref(),
                effort.as_deref(),
                reads_only,
                &agent,
                policy,
            )
        },
    )
    .await?;
    confirmed_policy(policy, reply)
}

fn confirmed_policy(
    requested: Option<chord_core::conversation_policy::Policy>,
    reply: Value,
) -> Result<Value, String> {
    if let Some(requested) = requested {
        let state = &reply["policy"];
        if state["selected"] != json!(requested)
            || serde_json::from_value::<chord_core::conversation_policy::Policy>(
                state["effective"].clone(),
            )
            .is_err()
        {
            return Err("The host did not confirm the permission policy. Check the conversation's current mode.".into());
        }
    }
    Ok(reply)
}

#[test]
fn conversation_policy_switch_requires_confirmation_and_returns_the_effective_choice() {
    use chord_core::conversation_policy::Policy;
    let native = json!({"mode":"default"});
    assert!(confirmed_policy(Some(Policy::Auto), native.clone()).is_err());
    assert_eq!(confirmed_policy(None, native.clone()).unwrap(), native);
    let held = json!({"policy":{"selected":"auto","effective":"plan","readsOnly":true}});
    assert_eq!(
        confirmed_policy(Some(Policy::Auto), held.clone()).unwrap(),
        held
    );
    assert!(confirmed_policy(Some(Policy::AskFirst), held).is_err());
}

/// What a window that comes to an integrated session late reads to catch
/// up, with the host put back on its paths for a session elsewhere.
#[tauri::command]
async fn integrated_snapshot(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&id) {
        Route::Local(id) => value(core.integrated_snapshot(&id)?),
        Route::Remote { host, rest } => {
            let snapshot = remotes
                .connection(&host)?
                .call("integrated_snapshot", json!({ "id": rest }))?;
            Ok(remote::snapshot_homeward(&host, snapshot))
        }
    })
    .await
}

/// The usage limits of an account on the machine the project is on, read
/// there first where `read` asks and a read is due, sooner where `worked`
/// says a session of the account worked since the last, and where the
/// newest was taken before `since`. A harness whose read would start a
/// sign-in is read only once `turn_ends`, the count of turns of the account's
/// sessions the window saw end, says one did in this run. With `state`, where the account's reads
/// stand comes beside the figures. Null where there are none.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn account_limits(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    agent: String,
    config_dir: Option<String>,
    read: bool,
    worked: Option<bool>,
    since: Option<u64>,
    turn_ends: Option<u64>,
    turn_run: Option<String>,
    state: Option<bool>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let worked = worked.unwrap_or(false);
    let state = state.unwrap_or(false);
    blocking(move || match route(&project) {
        Route::Local(_) if state => value(core.account_limits_told(
            &agent,
            config_dir.as_deref(),
            read,
            worked,
            since,
            chord_core::limits::Turns::told(turn_run, turn_ends),
        )),
        Route::Local(_) => value(core.account_limits(
            &agent,
            config_dir.as_deref(),
            read,
            worked,
            since,
            chord_core::limits::Turns::told(turn_run, turn_ends),
        )),
        Route::Remote { host, .. } => remotes.connection(&host)?.call(
            "account_limits",
            json!({
                "agent": agent,
                "configDir": config_dir,
                "read": read,
                "worked": worked,
                "since": since,
                "turnEnds": turn_ends,
                "turnRun": turn_run,
                "state": state,
            }),
        ),
    })
    .await
}

/// Reads an account's usage limits on the machine the project is on now,
/// as the user asks: once a minute at most, never beside a read under way,
/// and never where a read would start a sign-in. The figures and where the
/// account's reads stand, with why no read was made where none was. Null
/// where the agent's limits are not read.
#[tauri::command]
async fn refresh_limits(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    agent: String,
    config_dir: Option<String>,
    turn_ends: Option<u64>,
    turn_run: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(_) => value(core.refresh_limits(
            &agent,
            config_dir.as_deref(),
            chord_core::limits::Turns::told(turn_run, turn_ends),
        )),
        Route::Remote { host, .. } => remotes.connection(&host)?.call(
            "refresh_limits",
            json!({
                "agent": agent,
                "configDir": config_dir,
                "turnEnds": turn_ends,
                "turnRun": turn_run,
            }),
        ),
    })
    .await
}

#[tauri::command]
async fn reviewer_status(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    context: Option<Value>,
) -> Result<Value, String> {
    let remote_context = context.clone();
    let result = routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "reviewer_status",
        move |_| json!({"context":remote_context}),
        move |core, _| {
            core.reviewer_status(
                serde_json::from_value(context.unwrap_or_else(|| json!({})))
                    .map_err(|_| "bad reviewer context")?,
            )
        },
    )
    .await;
    match result {
        Err(e) if chord_core::protocol::unknown_method(&e) => Ok(json!({"supported":false})),
        other => other,
    }
}

#[tauri::command]
async fn reviewer_configure(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    change: Value,
) -> Result<Value, String> {
    let remote_change = change.clone();
    let result = routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "reviewer_configure",
        move |_| json!({"change":remote_change}),
        move |core, _| {
            core.reviewer_configure(
                serde_json::from_value(change).map_err(|_| "bad reviewer change")?,
            )
        },
    )
    .await;
    match result {
        Err(e) if chord_core::protocol::unknown_method(&e) => {
            Err("Update Chord on this machine to choose a reviewer.".into())
        }
        other => other,
    }
}

#[tauri::command]
async fn reviewer_get(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(_) => value(core.reviewer_get()?),
        Route::Remote { host, .. } => remotes.connection(&host)?.call("reviewer_get", json!({})),
    })
    .await
}

#[tauri::command]
async fn reviewer_routes(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(_) => value(core.reviewer_routes()?),
        Route::Remote { host, .. } => remotes
            .connection(&host)?
            .call("reviewer_routes", json!({})),
    })
    .await
}

#[tauri::command]
async fn reviewer_set(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    pin: Value,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(_) => {
            value(core.reviewer_set(serde_json::from_value(pin).map_err(|e| e.to_string())?)?)
        }
        Route::Remote { host, .. } => remotes
            .connection(&host)?
            .call("reviewer_set", json!({"pin":pin})),
    })
    .await
}

/// The endpoints and bridges configured on the project's machine.
#[tauri::command]
async fn reviewer_services(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "reviewer_services",
        |_| json!({}),
        |core, _| core.reviewer_services(),
    )
    .await
}

/// Adds an endpoint or a bridge on the project's machine, which alone keeps
/// the endpoint's key.
#[tauri::command]
async fn reviewer_service_add(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    service: Value,
    key: Option<String>,
) -> Result<Value, String> {
    let key = key.map(zeroize::Zeroizing::new);
    let sent = (service.clone(), key.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "reviewer_service_add",
        move |_| json!({ "service": sent.0, "key": sent.1.as_deref().map(String::as_str) }),
        move |core, _| {
            let key = key.map_or(KeyChange::Remove, KeyChange::Set);
            core.reviewer_service_add(service, key)
        },
    )
    .await
}

/// Replaces an endpoint or a bridge on the project's machine. A `key` is
/// the endpoint's new one, `remove_key` takes the one it has away, and with
/// neither it stays.
#[tauri::command]
async fn reviewer_service_change(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    id: String,
    service: Value,
    key: Option<String>,
    remove_key: Option<bool>,
) -> Result<Value, String> {
    let key = key.map(zeroize::Zeroizing::new);
    let remove = remove_key.unwrap_or(false);
    let sent = (id.clone(), service.clone(), key.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "reviewer_service_change",
        move |_| {
            let (id, service, key) = sent;
            let mut params = json!({ "id": id, "service": service });
            if key.is_some() || remove {
                params["key"] = json!(key.as_deref().map(String::as_str));
            }
            params
        },
        move |core, _| {
            let key = match key {
                Some(key) => KeyChange::Set(key),
                None if remove => KeyChange::Remove,
                None => KeyChange::Keep,
            };
            core.reviewer_service_change(&id, service, key)
        },
    )
    .await
}

/// Removes an endpoint or a bridge from the project's machine, and its key.
#[tauri::command]
async fn reviewer_service_remove(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    id: String,
) -> Result<Value, String> {
    let sent = id.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "reviewer_service_remove",
        move |_| json!({ "id": sent }),
        move |core, _| core.reviewer_service_remove(&id),
    )
    .await
}

/// The models a harness offers the account, read on the project's machine.
#[tauri::command]
async fn harness_models(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    config_dir: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(project) => {
            value(core.harness_models(&agent, Path::new(&project), config_dir.as_deref())?)
        }
        Route::Remote { host, rest } => remotes.connection(&host)?.call(
            "harness_models",
            json!({ "agent": agent, "project": rest, "configDir": config_dir }),
        ),
    })
    .await
}

/// The profiles a harness offers the account, read on the project's machine.
#[tauri::command]
async fn harness_profiles(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    config_dir: Option<String>,
) -> Result<Value, String> {
    let for_remote = config_dir.clone();
    let remote_agent = agent.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "harness_profiles",
        move |_| json!({ "agent": remote_agent, "configDir": for_remote }),
        move |core, _| Ok(core.harness_profiles(&agent, config_dir.as_deref())),
    )
    .await
}

/// The accounts of those given that a session of the harness can start
/// under on the machine the project is on.
#[tauri::command]
async fn accounts_here(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    accounts: std::collections::BTreeMap<String, chord_core::account::Dirs>,
) -> Result<Value, String> {
    let for_remote = json!({ "agent": agent.clone(), "accounts": accounts.clone() });
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "accounts_here",
        move |_| for_remote,
        move |core, _| Ok(core.accounts_here(&agent, &accounts)),
    )
    .await
}

/// The agents installed for each harness, read on the machine the project
/// is on, under the account whose directories are given.
#[tauri::command]
async fn installed_agents(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    account: chord_core::account::Dirs,
) -> Result<Value, String> {
    let for_local = account.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "installed_agents",
        move |rest| json!({ "project": rest, "account": account }),
        move |core, project| Ok(core.installed_agents(Path::new(project), &for_local)),
    )
    .await
}

/// What a conversation said and did before, read on the machine the
/// project is on, with the host put back on the paths it names for a
/// project elsewhere. Null for an agent whose history is not read; an
/// error where the agent could not read it. With `images_apart` its
/// images come as refs that `history_images` reads, where the machine
/// reads them so; a machine that does not sends them whole.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn integrated_history(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    cwd: Option<String>,
    session: String,
    config_dir: Option<String>,
    images_apart: Option<bool>,
    part: Option<Value>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let apart = images_apart.unwrap_or(false);
    let cwd = cwd.map(|cwd| match route(&cwd) {
        Route::Remote { rest, .. } => rest,
        Route::Local(cwd) => cwd,
    });
    blocking(move || match route(&project) {
        Route::Local(project) => {
            if let Some(part) = part {
                return chord_core::protocol::dispatch(
                    &core,
                    "integrated_history",
                    json!({
                        "agent": agent, "project": project, "cwd": cwd,
                        "session": session, "configDir": config_dir,
                        "imagesApart": true, "part": part,
                    }),
                    |_| Box::new(|_| true),
                );
            }
            let read = if apart {
                Core::integrated_history_apart
            } else {
                Core::integrated_history
            };
            value(read(
                &core,
                &agent,
                Path::new(&project),
                cwd.as_deref().map(Path::new),
                &session,
                config_dir.as_deref(),
            )?)
        }
        Route::Remote { host, rest } => {
            let history = remotes.connection(&host)?.call(
                "integrated_history",
                json!({
                    "agent": agent,
                    "project": rest,
                    "cwd": cwd,
                    "session": session,
                    "configDir": config_dir,
                    "imagesApart": apart,
                    "part": part,
                }),
            )?;
            Ok(remote::history_homeward(&host, history))
        }
    })
    .await
}

/// The images of a conversation's history that refs from it read with its
/// images apart name, each with its data or null where the history no
/// longer holds it, read on the machine the project is on.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn history_images(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    cwd: Option<String>,
    session: String,
    config_dir: Option<String>,
    refs: Vec<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let cwd = cwd.map(|cwd| match route(&cwd) {
        Route::Remote { rest, .. } => rest,
        Route::Local(cwd) => cwd,
    });
    blocking(move || match route(&project) {
        Route::Local(project) => value(core.history_images(
            &agent,
            Path::new(&project),
            cwd.as_deref().map(Path::new),
            &session,
            config_dir.as_deref(),
            &refs,
        )?),
        Route::Remote { host, rest } => remotes.connection(&host)?.call(
            "history_images",
            json!({
                "agent": agent,
                "project": rest,
                "cwd": cwd,
                "session": session,
                "configDir": config_dir,
                "refs": refs,
            }),
        ),
    })
    .await
}

#[tauri::command]
async fn history_lineage(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    cwd: Option<String>,
    session: String,
    config_dir: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let cwd = cwd.map(|path| match route(&path) {
        Route::Remote { rest, .. } => rest,
        Route::Local(path) => path,
    });
    blocking(move || match route(&project) {
        Route::Local(project) => value(core.history_lineage(
            &agent,Path::new(&project),cwd.as_deref().map(Path::new),&session,config_dir.as_deref())?),
        Route::Remote { host, rest } => remotes.connection(&host)?.call(
            "history_lineage",
            json!({"agent":agent,"project":rest,"cwd":cwd,"session":session,"configDir":config_dir}),
        ),
    }).await
}

/// Which conversation the row at `session` has now, told where its project
/// is.
#[tauri::command]
async fn settle_row(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    session: String,
    by_hand: bool,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(project) => {
            value(core.settle_row(&agent, Path::new(&project), &session, by_hand)?)
        }
        Route::Remote { host, rest } => remotes.connection(&host)?.call(
            "settle_row",
            json!({ "agent": agent, "project": rest, "session": session, "byHand": by_hand }),
        ),
    })
    .await
}

/// How a session's conversation is taken up again, judged where its
/// project is: whole, or fresh from the briefing the answer holds.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn going_on(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    cwd: Option<String>,
    session: String,
    config_dir: Option<String>,
    token: String,
    always: Option<bool>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let always = always.unwrap_or(false);
    let cwd = cwd.map(|cwd| match route(&cwd) {
        Route::Remote { rest, .. } => rest,
        Route::Local(cwd) => cwd,
    });
    blocking(move || match route(&project) {
        Route::Local(project) => value(core.taken_up(
            &agent,
            Path::new(&project),
            cwd.as_deref().map(Path::new),
            &session,
            config_dir.as_deref(),
            &token,
            always,
        )?),
        Route::Remote { host, rest } => remotes.connection(&host)?.call(
            "going_on",
            json!({
                "agent": agent,
                "project": rest,
                "cwd": cwd,
                "session": session,
                "configDir": config_dir,
                "token": token,
                "always": always,
            }),
        ),
    })
    .await
}

/// Where an integrated session's conversation can go back to, read on the
/// machine it runs on.
#[tauri::command]
async fn integrated_rewind_points(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_rewind_points",
        |rest| json!({ "id": rest }),
        |core, id| core.integrated_rewind_points(id),
    )
    .await
}

/// What putting the files back as they were before a message would change,
/// with the host put back on their paths for a session elsewhere.
#[tauri::command]
async fn integrated_rewind_preview(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    message: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&id) {
        Route::Local(id) => value(core.integrated_rewind_preview(&id, &message)?),
        Route::Remote { host, rest } => {
            let preview = remotes.connection(&host)?.call(
                "integrated_rewind_preview",
                json!({ "id": rest, "message": message }),
            )?;
            Ok(remote::files_homeward(&host, preview))
        }
    })
    .await
}

/// Takes an integrated session back to before a message, on the machine it
/// runs on, with the files the user was shown, which reach that machine
/// without the host on their paths: a session started again there comes
/// back with the host on its id, and the files put back with the host on
/// their paths.
#[tauri::command]
async fn integrated_rewind(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    message: String,
    conversation: bool,
    files: Option<Vec<String>>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let files: Option<Vec<String>> = files.map(|files| {
        files
            .iter()
            .map(|file| match route(file) {
                Route::Remote { rest, .. } => rest,
                Route::Local(file) => file,
            })
            .collect()
    });
    blocking(move || match route(&id) {
        Route::Local(id) => value(core.integrated_rewind(
            &id,
            &message,
            conversation,
            files.as_deref(),
        )?),
        Route::Remote { host, rest } => {
            let went = remotes.connection(&host)?.call(
                "integrated_rewind",
                json!({ "id": rest, "message": message, "conversation": conversation, "files": files }),
            )?;
            Ok(remote::went_back_homeward(&host, went))
        }
    })
    .await
}

/// Whether a conversation is held at the point it went back to, on the
/// machine its project is on, so that a terminal resuming it would go on
/// with what was gone back on.
#[tauri::command]
async fn integrated_held(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    project: String,
    cwd: Option<String>,
    session: String,
    config_dir: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let cwd = cwd.map(|cwd| match route(&cwd) {
        Route::Remote { rest, .. } => rest,
        Route::Local(cwd) => cwd,
    });
    blocking(move || match route(&project) {
        Route::Local(project) => value(core.integrated_held(
            &agent,
            Path::new(&project),
            cwd.as_deref().map(Path::new),
            &session,
            config_dir.as_deref(),
        )),
        Route::Remote { host, rest } => remotes.connection(&host)?.call(
            "integrated_held",
            json!({
                "agent": agent,
                "project": rest,
                "cwd": cwd,
                "session": session,
                "configDir": config_dir,
            }),
        ),
    })
    .await
}

/// Undoes the going back that started an integrated session, on the
/// machine it runs on.
#[tauri::command]
async fn integrated_rewind_undo(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&id) {
        Route::Local(id) => value(core.integrated_rewind_undo(&id)?),
        Route::Remote { host, rest } => {
            let went = remotes
                .connection(&host)?
                .call("integrated_rewind_undo", json!({ "id": rest }))?;
            Ok(remote::went_back_homeward(&host, went))
        }
    })
    .await
}

#[tauri::command]
async fn integrated_stop(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "integrated_stop",
        |rest| json!({ "id": rest }),
        |core, id| core.integrated_stop(id),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn pty_shell(
    core: State<'_, Arc<Core>>,
    hub: State<'_, Arc<Hub>>,
    remotes: State<'_, Arc<Remotes>>,
    app: AppHandle,
    project: String,
    cols: u16,
    rows: u16,
    about: Option<Value>,
    on_output: Channel,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let hub = Arc::clone(&hub);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(project) => {
            let id = core.shell(Path::new(&project), cols, rows, |id| {
                to_window_and_hub(on_output, hub, id)
            })?;
            Ok(Value::String(id))
        }
        Route::Remote { host, rest } => {
            let connection = remotes.connection(&host)?;
            let id = connection.call(
                "pty_shell",
                json!({ "project": rest, "cols": cols, "rows": rows, "about": remote::about_outward(about, &rest) }),
            )?;
            let id = id.as_str().ok_or("no pty id")?.to_string();
            connection.attach_terminal(
                &id,
                to_channel(on_output.clone()),
                Some(remote::reset_to(app.clone(), &host, &id, on_output)),
            );
            Ok(Value::String(with_host_id(&host, &id)))
        }
    })
    .await
}

#[tauri::command]
async fn project_info(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    path: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&path) {
        Route::Local(path) => core.project_info(Path::new(&path)).and_then(value),
        Route::Remote { host, rest } => {
            let project = remotes
                .connection(&host)?
                .call_answer("project_info", json!({ "path": rest }))?;
            match project {
                Ok(project) => Ok(remote::project_homeward(&host, project)),
                Err(message) => Ok(json!({ "projectInfoError": message })),
            }
        }
    })
    .await
}

/// Puts this app's daemon build in place on this machine, as far as it is
/// not known to be already.
fn ensure_daemon_here(app: &tauri::AppHandle, core: &Core, daemon: &LocalDaemon) {
    if let Some(home) = core.home() {
        let resources = app.path().resource_dir().ok();
        let _ = daemon.ensure(|| local_daemon::ensure_local_daemon(home, resources.as_deref()));
    }
}

#[tauri::command]
async fn hook_status(
    app: tauri::AppHandle,
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    daemon: State<'_, Arc<LocalDaemon>>,
    project: String,
    accounts: Vec<Dirs>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let daemon = Arc::clone(&daemon);
    // The daemon is put in place before the status is read, so a project
    // with hooks from before there was a server reads as wanting one. The
    // check can wait on the daemon's lock, so it runs off the async runtime.
    blocking(move || {
        let route = route(&project);
        let here = matches!(route, Route::Local(_));
        if here {
            ensure_daemon_here(&app, &core, &daemon);
        }
        let answer = match route {
            Route::Local(path) => core
                .hook_status(Path::new(&path), &accounts)
                .and_then(value),
            Route::Remote { host, rest } => remotes.connection(&host)?.call(
                "hook_status",
                json!({ "project": rest, "accounts": accounts }),
            ),
        };
        if here && answer.is_err() {
            daemon.forget();
        }
        answer
    })
    .await
}

/// Answers a batched command for projects on several machines: the ones on
/// this machine go to `local` as paths, and each host's go to `remote` as
/// the paths on it, one call per host, every host on a thread of its own.
/// `local` runs on the calling thread without waiting for any host, and its
/// error is returned the moment it happens. An answer comes back at the
/// place of its project in the request; a host that fails or answers
/// something other than a list leaves `fill` at its projects' places.
fn batched<L, R>(projects: &[String], fill: Value, local: L, remote: R) -> Result<Value, String>
where
    L: FnOnce(&[PathBuf]) -> Result<Vec<Value>, String>,
    R: Fn(&str, Vec<String>) -> Result<Value, String> + Send + Sync + 'static,
{
    let Routed { here, elsewhere } = split_by_host(projects);
    let remote = Arc::new(remote);
    let (sender, receiver) = std::sync::mpsc::channel();
    for (host, group) in &elsewhere {
        let sender = sender.clone();
        let remote = Arc::clone(&remote);
        let host = host.clone();
        let rests: Vec<String> = group.iter().map(|(_, rest)| rest.clone()).collect();
        std::thread::spawn(move || {
            let _ = sender.send((host.clone(), remote(&host, rests)));
        });
    }
    drop(sender);

    let mut answers = vec![fill; projects.len()];
    if !here.is_empty() {
        let paths: Vec<PathBuf> = here.iter().map(|(_, path)| path.clone()).collect();
        put_back(&mut answers, &here, local(&paths)?);
    }
    for (host, answer) in receiver {
        if let (Ok(Value::Array(answer)), Some((_, group))) =
            (answer, elsewhere.iter().find(|(known, _)| *known == host))
        {
            put_back(&mut answers, group, answer);
        }
    }
    Ok(Value::Array(answers))
}

/// The hook status of several projects at once, in the order given. The
/// projects on this machine are read together, from one read of each
/// account's state, and those on each host go to it as one request. A host
/// that cannot be reached answers null for its projects.
#[tauri::command]
async fn hook_status_many(
    app: tauri::AppHandle,
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    daemon: State<'_, Arc<LocalDaemon>>,
    projects: Vec<String>,
    accounts: Vec<Dirs>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    let daemon = Arc::clone(&daemon);
    blocking(move || {
        let here_accounts = accounts.clone();
        batched(
            &projects,
            Value::Null,
            move |paths| {
                ensure_daemon_here(&app, &core, &daemon);
                match core.hook_status_many(paths, &here_accounts) {
                    Ok(found) => found.into_iter().map(value).collect(),
                    Err(error) => {
                        daemon.forget();
                        Err(error)
                    }
                }
            },
            move |host, rests| {
                remotes.connection(host)?.call(
                    "hook_status_many",
                    json!({ "projects": rests, "accounts": accounts }),
                )
            },
        )
    })
    .await
}

#[tauri::command]
async fn hook_install(
    app: tauri::AppHandle,
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    daemon: State<'_, Arc<LocalDaemon>>,
    project: String,
    accounts: Vec<Dirs>,
) -> Result<Value, String> {
    // The server the hooks point the agents at is the daemon; on this
    // machine the app puts its own build in place first. A remote has it
    // already, since the connection runs it. The check can wait on the
    // daemon's lock, so it runs off the async runtime.
    if let Route::Local(_) = route(&project) {
        let core = Arc::clone(&core);
        let daemon = Arc::clone(&daemon);
        let app = app.clone();
        blocking(move || {
            if let Some(home) = core.home() {
                let resources = app.path().resource_dir().ok();
                daemon.ensure_again(|| {
                    local_daemon::ensure_local_daemon(home, resources.as_deref())
                })?;
            }
            Ok(())
        })
        .await?;
    }
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "hook_install",
        {
            let accounts = accounts.clone();
            move |rest| json!({ "project": rest, "accounts": accounts })
        },
        move |core, project| core.hook_install(Path::new(project), &accounts),
    )
    .await
}

#[tauri::command]
async fn hook_uninstall(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    accounts: Vec<Dirs>,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "hook_uninstall",
        {
            let accounts = accounts.clone();
            move |rest| json!({ "project": rest, "accounts": accounts })
        },
        move |core, project| core.hook_uninstall(Path::new(project), &accounts),
    )
    .await
}

#[tauri::command]
async fn sessions_list(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    agent: String,
    config_dir: Option<String>,
) -> Result<Value, String> {
    let for_local = (agent.clone(), config_dir.clone());
    routed_homeward(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "sessions_list",
        move |rest| json!({ "project": rest, "agent": agent, "configDir": config_dir }),
        remote::transcripts_homeward,
        move |core, project| {
            Ok(core.sessions_list(Path::new(project), &for_local.0, for_local.1.as_deref()))
        },
    )
    .await
}

/// The projects of a request split by where they are: each with its place in
/// the request, the ones on this machine by path and the ones on another by
/// the path there, grouped by host in the order the hosts first appear.
struct Routed {
    here: Vec<(usize, PathBuf)>,
    elsewhere: Vec<(String, Vec<(usize, String)>)>,
}

fn split_by_host(projects: &[String]) -> Routed {
    let mut routed = Routed {
        here: Vec::new(),
        elsewhere: Vec::new(),
    };
    for (at, project) in projects.iter().enumerate() {
        match route(project) {
            Route::Local(path) => routed.here.push((at, PathBuf::from(path))),
            Route::Remote { host, rest } => {
                match routed
                    .elsewhere
                    .iter_mut()
                    .find(|(known, _)| *known == host)
                {
                    Some((_, group)) => group.push((at, rest)),
                    None => routed.elsewhere.push((host, vec![(at, rest)])),
                }
            }
        }
    }
    routed
}

/// Puts each answer at the place in the request of the project it is for.
fn put_back<T>(lists: &mut [Value], group: &[(usize, T)], answers: Vec<Value>) {
    for ((at, _), list) in group.iter().zip(answers) {
        lists[*at] = list;
    }
}

/// The past sessions of several projects at once, in the order given. The
/// projects on this machine are listed together, and those on each host go
/// to it as one request. An unreachable host leaves its projects unread.
#[tauri::command]
async fn sessions_list_many(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    projects: Vec<String>,
    agent: String,
    config_dir: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        let here_agent = agent.clone();
        let here_config = config_dir.clone();
        batched(
            &projects,
            json!({"unread": []}),
            move |paths| {
                core.sessions_list_many(paths, &here_agent, here_config.as_deref())
                    .into_iter()
                    .map(value)
                    .collect()
            },
            move |host, rests| {
                let answer = remotes.connection(host)?.call(
                    "sessions_list_many",
                    json!({ "projects": rests, "agent": agent, "configDir": config_dir, "checked": true }),
                )?;
                Ok(remote::listings_homeward(host, &agent, answer))
            },
        )
    })
    .await
}

/// A session's title has no path to route by, so the core here is asked
/// first and then every host with a connection open.
#[tauri::command]
async fn session_title(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    agent: String,
    id: String,
    config_dir: Option<String>,
) -> Result<Option<String>, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        if let Some(title) = core.session_title(&agent, &id, config_dir.as_deref()) {
            return Ok(Some(title));
        }
        for connection in remotes.all() {
            let params = json!({ "agent": agent, "id": id, "configDir": config_dir });
            if let Ok(Value::String(title)) = connection.call("session_title", params) {
                return Ok(Some(title));
            }
        }
        Ok(None)
    })
    .await
}

#[tauri::command]
async fn git_review_targets(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "git_review_targets",
        |rest| json!({ "root": rest }),
        |core, root| core.git_review_targets(Path::new(root)),
    )
    .await
}

#[tauri::command]
async fn git_status(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "git_status",
        |rest| json!({ "root": rest }),
        |core, root| core.git_status(Path::new(root)),
    )
    .await
}

#[tauri::command]
async fn git_files(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "git_files",
        |rest| json!({ "root": rest }),
        |core, root| core.git_files(Path::new(root)),
    )
    .await
}

/// The file tree's read of a tree, as what changed since the versions the
/// window holds. A machine whose core has no such read answers the whole
/// status and listing (see `read_remote`).
#[tauri::command]
async fn git_tree(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    status_since: Option<u64>,
    files_since: Option<u64>,
    all: bool,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&root) {
        Route::Local(rest) => core
            .git_tree(Path::new(&rest), status_since, files_since, all)
            .and_then(value),
        Route::Remote { host, rest } => {
            let connection = remotes.connection(&host)?;
            chord_core::tree_read::read_remote(
                |method, params| connection.call(method, params),
                &connection.lacking,
                &rest,
                status_since,
                files_since,
                all,
            )
        }
    })
    .await
}

#[tauri::command]
async fn git_grep(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    query: String,
    scope: String,
) -> Result<Value, String> {
    let (q, s) = (query.clone(), scope.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "git_grep",
        move |rest| json!({ "root": rest, "query": query, "scope": scope }),
        move |core, root| core.git_grep(Path::new(root), &q, &s),
    )
    .await
}

#[tauri::command]
async fn git_diff(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    file: String,
) -> Result<Value, String> {
    let f = file.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "git_diff",
        move |rest| json!({ "root": rest, "file": file }),
        move |core, root| core.git_diff(Path::new(root), &f),
    )
    .await
}

#[tauri::command]
async fn git_range_status(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    range: chord_core::git::Range,
) -> Result<Value, String> {
    let r = range.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "git_range_status",
        move |rest| json!({ "root": rest, "range": range }),
        move |core, root| core.git_range_status(Path::new(root), &r),
    )
    .await
}

#[tauri::command]
async fn git_range_diff(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    range: chord_core::git::Range,
    file: String,
) -> Result<Value, String> {
    let (r, f) = (range.clone(), file.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "git_range_diff",
        move |rest| json!({ "root": rest, "range": range, "file": file }),
        move |core, root| core.git_range_diff(Path::new(root), &r, &f),
    )
    .await
}

/// An image or a PDF the agent presented, read where it is.
#[tauri::command]
async fn read_media(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    path: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&path),
        "read_media",
        |rest| json!({ "path": rest }),
        |core, path| core.read_media(Path::new(path)),
    )
    .await
}

/// A file copied to a path of this machine the user chose. A file on
/// another machine is not copied here.
#[tauri::command]
async fn copy_file(core: State<'_, Arc<Core>>, from: String, to: String) -> Result<Value, String> {
    match route(&from) {
        Route::Local(rest) => {
            let core = Arc::clone(&core);
            blocking(move || {
                core.copy_file(Path::new(&rest), Path::new(&to))
                    .and_then(value)
            })
            .await
        }
        Route::Remote { .. } => Err("a file on another machine cannot be saved here".into()),
    }
}

/// The one machine the files are on, and their paths there; an error when
/// they are on more than one.
fn one_machine(files: &[String]) -> Result<(Route, Vec<String>), String> {
    let machine = |to: &Route| match to {
        Route::Local(_) => None,
        Route::Remote { host, .. } => Some(host.clone()),
    };
    let to = route(files.first().map_or("", String::as_str));
    let there = files
        .iter()
        .map(|file| {
            let at = route(file);
            if machine(&at) != machine(&to) {
                return Err("the files are on more than one machine".to_string());
            }
            Ok(match at {
                Route::Local(rest) | Route::Remote { rest, .. } => rest,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok((to, there))
}

/// Names the copies a machine kept as the window names paths.
fn name_copies(to: &Route, kept: &mut Value) {
    let Route::Remote { host, .. } = to else {
        return;
    };
    for copy in kept.as_array_mut().into_iter().flatten() {
        if let Some(path) = copy.as_str() {
            *copy = Value::String(with_host(host, path));
        }
    }
}

/// Sends a command about presented files to the machine they are on.
async fn media_routed<T, F>(
    core: Arc<Core>,
    remotes: Arc<Remotes>,
    files: Vec<String>,
    method: &'static str,
    params: impl FnOnce(Vec<String>) -> Value + Send + 'static,
    local: F,
) -> Result<(Route, Value), String>
where
    T: Serialize + Send + 'static,
    F: FnOnce(&Core, &[String]) -> Result<T, String> + Send + 'static,
{
    let (to, there) = one_machine(&files)?;
    let answer = match &to {
        Route::Local(_) => blocking(move || local(&core, &there).and_then(value)).await?,
        Route::Remote { host, .. } => {
            let host = host.clone();
            blocking(move || remotes.connection(&host)?.call(method, params(there))).await?
        }
    };
    Ok((to, answer))
}

/// Keeps a copy of each presented file where it is, and names the copies
/// as the window names paths.
#[tauri::command]
async fn keep_media(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    files: Vec<String>,
    project: String,
) -> Result<Value, String> {
    // The files are on the project's machine.
    let (Route::Local(project) | Route::Remote { rest: project, .. }) = route(&project);
    let there = project.clone();
    let (to, mut kept) = media_routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        files,
        "keep_media",
        move |files| json!({ "files": files, "project": there }),
        move |core, files| core.keep_media(files, Path::new(&project)),
    )
    .await?;
    name_copies(&to, &mut kept);
    Ok(kept)
}

/// Removes kept copies whose rows are gone, where they are.
#[tauri::command]
async fn forget_media(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    files: Vec<String>,
) -> Result<(), String> {
    media_routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        files,
        "forget_media",
        |files| json!({ "files": files }),
        |core, files| core.forget_media(files),
    )
    .await
    .map(|_| ())
}

/// Which of the presented files are no longer where they were.
#[tauri::command]
async fn media_gone(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    files: Vec<String>,
) -> Result<Value, String> {
    media_routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        files,
        "media_gone",
        |files| json!({ "files": files }),
        |core, files| Ok(core.media_gone(files)),
    )
    .await
    .map(|(_, gone)| gone)
}

/// An image a Markdown document names by a path relative to itself, read
/// in the document's project where the project is.
#[tauri::command]
async fn read_document_image(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    document: String,
    file: String,
) -> Result<Value, String> {
    let (sent, named) = (document.clone(), file.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "read_document_image",
        move |rest| json!({ "root": rest, "document": sent, "file": named }),
        move |core, root| core.read_document_image(Path::new(root), &document, &file),
    )
    .await
}

/// An image from the web a Markdown document names, fetched once the user
/// loaded it. Fetched on this machine, as the window would, wherever the
/// document is.
#[tauri::command]
async fn fetch_web_image(address: String) -> Result<chord_core::show::Media, String> {
    blocking(move || chord_core::web_images::fetch(&address)).await
}

/// How much a session keeps in its notes, read where its project is, and
/// with `page`, the path of their readable copy as the window names it.
#[tauri::command]
async fn notes_kept(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
    page: bool,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(_) => core.notes_kept(&token, page).and_then(value),
        Route::Remote { host, .. } => {
            let mut kept = remotes
                .connection(&host)?
                .call("notes_kept", json!({ "token": token, "page": page }))?;
            if let Some(path) = kept.get("page").and_then(Value::as_str) {
                kept["page"] = Value::String(with_host(&host, path));
            }
            Ok(kept)
        }
    })
    .await
}

/// The brief and list of notes a fresh start of a session is given, read
/// where its project is.
#[tauri::command]
async fn notes_briefing(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
) -> Result<Value, String> {
    let sent = token.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "notes_briefing",
        move |_| json!({ "token": sent }),
        move |core, _| core.notes_briefing(&token),
    )
    .await
}

/// Ends the run a session of a project leads, where it is.
#[tauri::command]
async fn run_end(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
) -> Result<Value, String> {
    let sent = token.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "run_end",
        move |_| json!({ "token": sent }),
        move |core, _| core.run_end(&token),
    )
    .await
}

/// The teams a lead of a project may be started with, as a start finds
/// them where the project is.
#[tauri::command]
async fn teams_in_use(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "teams_in_use",
        move |_| json!({}),
        move |core, _| core.teams_in_use(),
    )
    .await
}

/// Every problem with a team being edited, as the core where the project
/// is finds them, beside its other teams, with a hint for each path that
/// matches no file in `folders`.
#[tauri::command]
async fn team_check(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    draft: Value,
    editing: Option<String>,
    folders: Vec<String>,
) -> Result<Value, String> {
    let sent = json!({ "draft": draft, "editing": editing, "folders": folders });
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "team_check",
        move |_| sent,
        move |core, _| {
            let folders: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
            core.team_check(&draft, editing.as_deref(), &folders)
        },
    )
    .await
}

/// The run a session of a project is in, as its lead or a member, where
/// it is.
#[tauri::command]
async fn review_next(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
    held: Option<bool>,
    retry: Option<bool>,
) -> Result<Value, String> {
    let sent = token.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "review_next",
        move |_| json!({ "token": sent, "held": held.unwrap_or(false), "retry":retry.unwrap_or(false) }),
        move |core, _| {
            if held.unwrap_or(false) {
                core.review_hold(&token)?;
                Ok(None)
            } else {
                if retry.unwrap_or(false) { core.review_retry(&token) } else { core.review_next(&token) }
            }
        },
    )
    .await
}

#[tauri::command]
async fn run_state(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
) -> Result<Value, String> {
    let sent = token.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "run_state",
        move |_| json!({ "token": sent }),
        move |core, _| core.run_state(&token),
    )
    .await
}

/// The user's waiver of a gate of the run a session of a project is in,
/// with why, where it is.
#[tauri::command]
async fn run_waive(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
    gate: i64,
    reason: String,
    seen: chord_core::run::Seen,
) -> Result<Value, String> {
    let (sent, said, shown) = (token.clone(), reason.clone(), seen.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "run_waive",
        move |_| json!({ "token": sent, "gate": gate, "reason": said, "seen": shown }),
        move |core, _| core.run_waive(&token, gate, &reason, &seen),
    )
    .await
}

/// The user's allowance of another round of a gate of the run a session
/// of a project is in, where it is.
#[tauri::command]
async fn run_allow_round(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
    gate: i64,
    seen: chord_core::run::Seen,
) -> Result<Value, String> {
    let (sent, shown) = (token.clone(), seen.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "run_allow_round",
        move |_| json!({ "token": sent, "gate": gate, "seen": shown }),
        move |core, _| core.run_allow_round(&token, gate, &seen),
    )
    .await
}

/// Lets go of the notes of sessions of a project, where it is.
#[tauri::command]
async fn notes_forget(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    tokens: Vec<String>,
) -> Result<Value, String> {
    let sent = tokens.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "notes_forget",
        move |_| json!({ "tokens": sent }),
        move |core, _| core.notes_forget(&tokens),
    )
    .await
}

#[tauri::command]
async fn session_login(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    request: chord_core::account_logins::Request,
) -> Result<Value, String> {
    let sent = request.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "session_login",
        move |_| serde_json::to_value(sent).unwrap(),
        move |core, _| request.run(core),
    )
    .await
}

#[tauri::command]
async fn session_logins_capture(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    accounts: std::collections::BTreeMap<String, chord_core::account::Dirs>,
) -> Result<Value, String> {
    let sent = accounts.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "session_logins_capture",
        move |_| serde_json::to_value(sent).unwrap(),
        move |core, _| core.capture_session_logins(&accounts),
    )
    .await
}

/// Reads what this window remembers in the core of its own machine.
#[tauri::command]
async fn window_records_read(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.window_records_read().and_then(value)).await
}

/// Writes some of what this window remembers, answering once it is on disk.
#[tauri::command]
async fn window_records_write(
    core: State<'_, Arc<Core>>,
    write: chord_core::window_records::Write,
) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || core.window_records_write(&write)).await
}

/// Reads the session store of the core that owns `project` (empty string or
/// local path for this machine, `chord://<machine id>/...` for a remote machine).
#[tauri::command]
async fn session_store_get(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(_) => {
            core.repair_rows_soon();
            core.session_store_get().and_then(value)
        }
        Route::Remote { host, .. } => {
            let stored = remotes
                .connection(&host)?
                .call("session_store_get", Value::Null)?;
            Ok(remote::session_store_stored_homeward(&host, stored))
        }
    })
    .await
}

/// One-time handover of legacy window storage to the core that owns `project`.
#[tauri::command]
async fn session_store_hand_over(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    held: Value,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(_) => {
            let data: chord_core::session_store::SessionData = serde_json::from_value(held)
                .map_err(|e| format!("invalid session store handover: {e}"))?;
            let stored = core.session_store_hand_over(data).and_then(value);
            core.repair_rows_soon();
            stored
        }
        Route::Remote { host, .. } => {
            let stripped = remote::session_store_data_remote(&host, held);
            let stored = remotes
                .connection(&host)?
                .call("session_store_hand_over", json!({ "held": stripped }))?;
            Ok(remote::session_store_stored_homeward(&host, stored))
        }
    })
    .await
}

/// Applies one change to the session store of the core that owns `project`
/// when `base_version` still matches. Remote mutations are forwarded only over
/// an already-live connection.
#[tauri::command]
async fn session_store_update(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    change: Value,
    base_version: Option<u64>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || match route(&project) {
        Route::Local(_) => {
            let parsed: chord_core::session_store::Change = serde_json::from_value(change)
                .map_err(|e| format!("invalid session store change: {e}"))?;
            let links = matches!(
                parsed,
                chord_core::session_store::Change::Continuation { .. }
            );
            let outcome = core
                .session_store_update(&parsed, base_version)
                .and_then(value);
            if links {
                core.repair_rows_soon();
            }
            outcome
        }
        Route::Remote { host, .. } => {
            let conn = remotes
                .live_connection(&host)
                .ok_or_else(|| format!("{} is not connected", remotes.called(&host)))?;
            let stripped = remote::session_store_change_remote(&host, change);
            let outcome = conn.call(
                "session_store_update",
                json!({ "change": stripped, "baseVersion": base_version }),
            )?;
            Ok(remote::session_store_update_outcome_homeward(
                &host, outcome,
            ))
        }
    })
    .await
}

/// A request about a conversation's goal, carried out by the core that owns
/// `project`. The integrated `session` running the conversation, where one
/// is, goes to that core by its own id there.
fn goal_request(
    core: Arc<Core>,
    remotes: Arc<Remotes>,
    project: &str,
    method: &'static str,
    mut params: Value,
) -> Result<Value, String> {
    match route(project) {
        Route::Local(_) => {
            let conversation = params["conversation"].as_str().unwrap_or_default();
            let harness = params["harness"].as_str().unwrap_or_default();
            let session = params["session"].as_str();
            let generation = params["generation"].as_str().unwrap_or_default();
            match method {
                "goal_set" => value(core.goal_set(
                    conversation,
                    harness,
                    session,
                    params["objective"].as_str().unwrap_or_default(),
                    params["budget"].as_u64(),
                )?),
                "goal_clear" => {
                    value(core.goal_clear(conversation, harness, session, generation)?)
                }
                "goal_pause" => {
                    value(core.goal_pause(conversation, harness, session, generation)?)
                }
                "goal_budget" => value(core.goal_budget(
                    conversation,
                    harness,
                    session,
                    generation,
                    params["budget"].as_u64(),
                )?),
                _ => value(core.goal_resume(conversation, harness, session, generation)?),
            }
        }
        Route::Remote { host, .. } => {
            if let Some(session) = params["session"].as_str() {
                if let Route::Remote { rest, .. } = route(session) {
                    params["session"] = Value::String(rest);
                }
            }
            remotes.connection(&host)?.call(method, params)
        }
    }
}

/// Sets the goal of a conversation, in place of any it had.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn goal_set(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    conversation: String,
    harness: String,
    session: Option<String>,
    objective: String,
    budget: Option<u64>,
) -> Result<Value, String> {
    let (core, remotes) = (Arc::clone(&core), Arc::clone(&remotes));
    let params = json!({ "conversation": conversation, "harness": harness, "session": session, "objective": objective, "budget": budget });
    blocking(move || goal_request(core, remotes, &project, "goal_set", params)).await
}

/// Clears the goal of a conversation, the setting of it `generation` names.
#[tauri::command]
async fn goal_clear(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    conversation: String,
    harness: String,
    session: Option<String>,
    generation: String,
) -> Result<Value, String> {
    let (core, remotes) = (Arc::clone(&core), Arc::clone(&remotes));
    let params = json!({ "conversation": conversation, "harness": harness, "session": session, "generation": generation });
    blocking(move || goal_request(core, remotes, &project, "goal_clear", params)).await
}

/// Pauses the goal of a conversation: no more goal turns after the running one, the setting of it `generation` names.
#[tauri::command]
async fn goal_pause(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    conversation: String,
    harness: String,
    session: Option<String>,
    generation: String,
) -> Result<Value, String> {
    let (core, remotes) = (Arc::clone(&core), Arc::clone(&remotes));
    let params = json!({ "conversation": conversation, "harness": harness, "session": session, "generation": generation });
    blocking(move || goal_request(core, remotes, &project, "goal_pause", params)).await
}

/// Resumes the goal of a conversation, the setting of it `generation` names.
#[tauri::command]
async fn goal_resume(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    conversation: String,
    harness: String,
    session: Option<String>,
    generation: String,
) -> Result<Value, String> {
    let (core, remotes) = (Arc::clone(&core), Arc::clone(&remotes));
    let params = json!({ "conversation": conversation, "harness": harness, "session": session, "generation": generation });
    blocking(move || goal_request(core, remotes, &project, "goal_resume", params)).await
}

/// Gives the goal of a conversation, the setting of it `generation` names,
/// `budget` tokens in all, keeping what was spent on it.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn goal_budget(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    conversation: String,
    harness: String,
    session: Option<String>,
    generation: String,
    budget: Option<u64>,
) -> Result<Value, String> {
    let (core, remotes) = (Arc::clone(&core), Arc::clone(&remotes));
    let params = json!({ "conversation": conversation, "harness": harness, "session": session, "generation": generation, "budget": budget });
    blocking(move || goal_request(core, remotes, &project, "goal_budget", params)).await
}

#[tauri::command]
async fn usage_tokens(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "usage_tokens",
        |_| json!({}),
        |core, _| core.usage_tokens(),
    )
    .await
}

/// Adds an entry to a session's usage log, where its project is. For a
/// turn of a Claude Code session in a terminal, `transcript` names its
/// conversation in the project, whose last turn the core reads the tokens
/// of.
#[tauri::command]
async fn usage_log(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
    entry: serde_json::Map<String, Value>,
    transcript: Option<UsageTranscript>,
) -> Result<Value, String> {
    let sent = (token.clone(), entry.clone(), transcript.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "usage_log",
        move |rest| {
            let (token, entry, transcript) = sent;
            let transcript = transcript.map(|of| {
                json!({ "agent": of.agent, "project": rest, "cwd": of.cwd.as_deref().map(remote::on_machine), "session": of.session, "configDir": of.config_dir })
            });
            json!({ "token": token, "entry": entry, "transcript": transcript })
        },
        move |core, rest| {
            let project = PathBuf::from(rest);
            let read = transcript.as_ref().map(|of| chord_core::api::UsageTranscript {
                agent: &of.agent,
                project: &project,
                cwd: of.cwd.as_deref().map(Path::new),
                session: &of.session,
                config_dir: of.config_dir.as_deref(),
            });
            core.usage_log(&token, entry, read)
        },
    )
    .await
}

/// Where a session's transcript is, for its usage log.
#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageTranscript {
    agent: String,
    cwd: Option<String>,
    session: String,
    config_dir: Option<String>,
}

/// What a file a presented page names beside it is, or why the page may
/// not load it, read where the page is.
#[tauri::command]
async fn check_page_file(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    page: String,
    file: String,
) -> Result<Value, String> {
    let f = file.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&page),
        "check_page_file",
        move |rest| json!({ "page": rest, "file": file }),
        move |core, page| core.check_page_file(Path::new(page), &f),
    )
    .await
}

/// How big a file given to the agent by its path is, read where it is.
#[tauri::command]
async fn file_info(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    path: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&path),
        "file_info",
        |rest| json!({ "path": rest }),
        |core, path| core.file_info(Path::new(path)),
    )
    .await
}

/// What the user is looking at, put on record on the project's machine
/// for the agent's tool server to read. The paths carry no host: the
/// window strips it, and the project names the machine.
#[tauri::command]
async fn set_selection(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    selection: Option<chord_core::selection::Selection>,
) -> Result<Value, String> {
    let sent = selection.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "set_selection",
        move |_| json!({ "selection": sent }),
        move |core, _| core.set_selection(selection),
    )
    .await
}

/// Tells the other computers on the machine a conductor's call this
/// window carries out put a question to the user, or has it answered, so
/// they can say the calling session waits here. For a call on this
/// computer's own core, the machines attached to it are told.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn conduct_asking(
    hub: State<'_, Arc<Hub>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    cwd: String,
    asking: bool,
    question: Option<chord_core::conduct_questions::Question>,
    received: Option<bool>,
    request: Option<String>,
) -> Result<Value, String> {
    let hub = Arc::clone(&hub);
    let params =
        json!({"id":id,"asking":asking,"question":question,"request":request,"received":received});
    match route(&cwd) {
        Route::Local(_) => blocking(move || hub.question_here(&id, asking, &params)).await,
        Route::Remote { host, .. } => blocking(remotes.conduct(host, params)).await,
    }
}

/// The window's answer to a call one of its agents made on a conductor's
/// tool. The tool server waiting for it runs beside the core that took the
/// call, which is the core on the machine the calling session runs on: the
/// directory it called from says which.
#[tauri::command]
async fn conduct_answer(
    core: State<'_, Arc<Core>>,
    hub: State<'_, Arc<Hub>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    cwd: String,
    content: Option<String>,
    error: Option<String>,
) -> Result<Value, String> {
    let sent = (id.clone(), content.clone(), error.clone());
    let hub = Arc::clone(&hub);
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&cwd),
        "conduct_answer",
        move |_| {
            let (id, content, error) = sent;
            json!({ "id": id, "content": content, "error": error })
        },
        move |core, _| {
            hub.answered_here(&id);
            core.conduct_answer(&id, content, error)?;
            Ok(Value::Null)
        },
    )
    .await
}

/// The window's one answer to a call one of its agents made on a browser
/// tool: the text the agent reads, or the reason it could not be done. The
/// browser itself always opens on this machine; the directory the call came
/// from says which machine's tool server waits for the answer.
#[tauri::command]
async fn browser_answer(
    core: State<'_, Arc<Core>>,
    hub: State<'_, Arc<Hub>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    cwd: String,
    content: Option<String>,
    error: Option<String>,
) -> Result<Value, String> {
    let sent = (id.clone(), content.clone(), error.clone());
    let hub = Arc::clone(&hub);
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&cwd),
        "browser_answer",
        move |_| {
            let (id, content, error) = sent;
            json!({ "id": id, "content": content, "error": error })
        },
        move |core, _| {
            hub.answered_here(&id);
            core.conduct_answer(&id, content, error)?;
            Ok(Value::Null)
        },
    )
    .await
}

/// The window's one answer to a call on a settings tool. The settings are
/// this machine's; the directory the call came from says which machine's
/// tool server waits for the answer.
#[tauri::command]
async fn settings_answer(
    core: State<'_, Arc<Core>>,
    hub: State<'_, Arc<Hub>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    cwd: String,
    content: Option<String>,
    error: Option<String>,
) -> Result<Value, String> {
    let sent = (id.clone(), content.clone(), error.clone());
    let hub = Arc::clone(&hub);
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&cwd),
        "settings_answer",
        move |_| {
            let (id, content, error) = sent;
            json!({ "id": id, "content": content, "error": error })
        },
        move |core, _| {
            hub.answered_here(&id);
            core.conduct_answer(&id, content, error)?;
            Ok(Value::Null)
        },
    )
    .await
}

/// The user's answer to a secret ask, for the core that runs the session
/// at `cwd`: the value, or none where they did not give it. The value goes
/// to that core alone and is kept nowhere here.
#[tauri::command]
async fn secret_give(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    cwd: String,
    value: Option<String>,
) -> Result<Value, String> {
    // Every copy of the value held here is cleared when it goes; the line
    // written to a remote core is not.
    let value = value.map(zeroize::Zeroizing::new);
    let sent = (id.clone(), value.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&cwd),
        "secret_give",
        move |rest| {
            let (id, value) = sent;
            json!({ "id": id, "cwd": rest, "value": value.as_deref().map(String::as_str) })
        },
        move |core, _| {
            core.secret_give(&id, value)?;
            Ok(Value::Null)
        },
    )
    .await
}

/// Drops a secret a session holds, on the core that runs it.
#[tauri::command]
async fn secret_forget(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    cwd: String,
    session: String,
    name: String,
) -> Result<Value, String> {
    let sent = (session.clone(), name.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&cwd),
        "secret_forget",
        move |rest| {
            let (session, name) = sent;
            json!({ "cwd": rest, "session": session, "name": name })
        },
        move |core, _| {
            core.secret_forget(&session, &name)?;
            Ok(Value::Null)
        },
    )
    .await
}

/// The names of the secrets each session holds on the core `cwd` routes to.
#[tauri::command]
async fn secret_names(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    cwd: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&cwd),
        "secret_names",
        move |rest| json!({ "cwd": rest }),
        move |core, _| core.secret_names(),
    )
    .await
}

/// A draft with every value its session holds put as its placeholder, by
/// the core that runs the session.
#[tauri::command]
async fn secret_swap(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    cwd: String,
    session: String,
    text: String,
) -> Result<Value, String> {
    let sent = (session.clone(), text.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&cwd),
        "secret_swap",
        move |rest| {
            let (session, text) = sent;
            json!({ "cwd": rest, "session": session, "text": text })
        },
        move |core, _| core.secret_swap(&session, &text),
    )
    .await
}

/// Where the middle of the leftmost header is, in points from the window's
/// top: the window measures it, and the platform's own controls follow.
/// It asks for the window: one that shows a browser holds more than one
/// webview, and Tauri hands no `WebviewWindow` to a command then.
#[tauri::command]
fn controls_centre(window: tauri::Window, centre: u32) {
    chrome::set_controls_centre(&window, centre);
}

/// Opens the system's emoji palette on macOS; the window has put the
/// keyboard in the message box first, and what is chosen goes in there.
#[tauri::command]
fn emoji_palette(app: tauri::AppHandle) -> Result<(), String> {
    chrome::show_emoji_palette(&app)
}

/// Where the cursor is, in the window's points from the top left of what
/// it draws: what the page cannot tell once the pointer has left the view,
/// or stopped where the view hears no move of it, as against the screen's
/// edge. None when the window cannot say.
#[tauri::command]
fn cursor_in_window(window: tauri::Window) -> Option<(f64, f64)> {
    let cursor = window.cursor_position().ok()?;
    let origin = window.inner_position().ok()?;
    let scale = window.scale_factor().ok()?;
    // macOS puts the cursor in pixels at the main screen's scale and the
    // window's origin at the scale of the screen it is on; elsewhere both
    // are the same pixels.
    #[cfg(target_os = "macos")]
    let cursor_scale = window.primary_monitor().ok()??.scale_factor();
    #[cfg(not(target_os = "macos"))]
    let cursor_scale = scale;
    Some(point_in_window(
        (cursor.x, cursor.y),
        cursor_scale,
        (f64::from(origin.x), f64::from(origin.y)),
        scale,
    ))
}

/// The cursor in points from the window's origin, from the cursor and the
/// origin each in pixels at a scale of its own.
fn point_in_window(
    cursor: (f64, f64),
    cursor_scale: f64,
    origin: (f64, f64),
    window_scale: f64,
) -> (f64, f64) {
    (
        cursor.0 / cursor_scale - origin.0 / window_scale,
        cursor.1 / cursor_scale - origin.1 / window_scale,
    )
}

#[cfg(test)]
mod cursor_tests {
    use super::point_in_window;

    #[test]
    fn the_cursor_is_in_the_window_s_points_on_screens_of_any_scale() {
        // One scale: 100 points in and 50 down from a window at (200, 80).
        assert_eq!(
            point_in_window((600.0, 260.0), 2.0, (400.0, 160.0), 2.0),
            (100.0, 50.0)
        );
        // A plain main screen, the window on a Retina screen to its right,
        // its origin at (1920, 0) in points: 100 points in.
        assert_eq!(
            point_in_window((2020.0, 40.0), 1.0, (3840.0, 0.0), 2.0),
            (100.0, 40.0)
        );
        // A Retina main screen, the window on a plain screen to its right at
        // (1440, 0): the cursor on its left edge.
        assert_eq!(
            point_in_window((2880.0, 600.0), 2.0, (1440.0, 0.0), 1.0),
            (0.0, 300.0)
        );
        // The same, the cursor 30 points past the edge, on the screen
        // beside it.
        assert_eq!(
            point_in_window((2820.0, 600.0), 2.0, (1440.0, 0.0), 1.0),
            (-30.0, 300.0)
        );
    }
}

/// The `orchestrator` folder under the workbench's home on this machine,
/// listed while it holds past sessions.
#[tauri::command]
async fn orchestrator_dir(core: State<'_, Arc<Core>>) -> Result<String, String> {
    let core = Arc::clone(&core);
    blocking(move || core.orchestrator_dir()).await
}

/// The `chats` folder under the workbench's home, where conversations that
/// belong to no project run, with the files in it the workbench did not
/// write. Made when asked for.
#[tauri::command]
async fn chats_dir(core: State<'_, Arc<Core>>) -> Result<chord_core::chats::Chats, String> {
    let core = Arc::clone(&core);
    blocking(move || core.chats_dir()).await
}

/// A worktree of the project, on a branch of the same name, made where the
/// project is.
#[tauri::command]
async fn worktree_add(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    name: String,
    accounts: Vec<Dirs>,
) -> Result<Value, String> {
    let wanted = (name.clone(), accounts.clone());
    routed_homeward(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "worktree_add",
        move |rest| json!({ "project": rest, "name": name, "accounts": accounts }),
        remote::worktree_homeward,
        move |core, project| core.worktree_add(Path::new(project), &wanted.0, &wanted.1),
    )
    .await
}

/// The worktrees the workbench has made for the project, with what is in
/// each of them: those of `names`, or all of them without.
#[tauri::command]
async fn worktrees(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    names: Option<Vec<String>>,
) -> Result<Value, String> {
    let wanted = names.clone();
    routed_homeward(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "worktrees",
        move |rest| json!({ "project": rest, "names": names }),
        remote::worktrees_homeward,
        move |core, project| core.worktrees(Path::new(project), wanted.as_deref()),
    )
    .await
}

/// Takes one of those worktrees away, and its branch with it.
#[tauri::command]
async fn worktree_remove(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    name: String,
    accounts: Vec<Dirs>,
) -> Result<Value, String> {
    let wanted = (name.clone(), accounts.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "worktree_remove",
        move |rest| json!({ "project": rest, "name": name, "accounts": accounts }),
        move |core, project| core.worktree_remove(Path::new(project), &wanted.0, &wanted.1),
    )
    .await
}

/// How long packing a session's work, or taking it, may take on a host.
const TAKING_WAIT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// How long carrying a pack waits for a connection that broke off to be
/// back before it gives up.
const CARRY_BACK_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Whether the connection to `host` is up, waiting for it while it is
/// being reconnected, at most [`CARRY_BACK_WAIT`]. A host the user let go
/// of is not waited for.
fn back(remotes: &Remotes, host: &str) -> bool {
    let start = std::time::Instant::now();
    loop {
        if remotes
            .connection(host)
            .is_ok_and(|connection| connection.is_alive())
        {
            return true;
        }
        if remotes.let_go(host) || start.elapsed() >= CARRY_BACK_WAIT {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// Takes the work of the session whose checkout is at `from` into a new
/// worktree of the project at `into`. The work is packed where the session
/// runs and taken where the project is; between two machines the app
/// carries the pack across in pieces, and the pack on the session's machine
/// is dropped once it has.
#[tauri::command]
async fn take_work(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    from: String,
    into: String,
    name: String,
    uncommitted: String,
    message: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        // The opening of the connection the last call went out on, so a
        // failed read tells a broken connection from the machine's refusal.
        let opening: std::cell::Cell<Option<u64>> = std::cell::Cell::new(None);
        let raw_call = |at: &Route, method: &str, params: Value| -> Result<Value, String> {
            match at {
                Route::Local(_) => {
                    chord_core::protocol::dispatch(&core, method, params, |_| Box::new(|_| true))
                }
                Route::Remote { host, .. } => {
                    let connection = remotes.connection(host)?;
                    opening.set(Some(connection.opening()));
                    connection.call_within(method, params, TAKING_WAIT)
                }
            }
        };
        let call = |at: &Route, method: &str, params: Value| -> Result<Value, String> {
            raw_call(at, method, params).map_err(|error| {
                if error.contains(chord_core::protocol::NO_SUCH_METHOD) {
                    "The Chord on the other machine is too old to hand over work; update it there"
                        .to_string()
                } else {
                    error
                }
            })
        };
        let rest = |at: &Route| match at {
            Route::Local(path) | Route::Remote { rest: path, .. } => path.clone(),
        };
        let host = |at: &Route| match at {
            Route::Local(_) => None,
            Route::Remote { host, .. } => Some(host.clone()),
        };
        let (source, target) = (route(&from), route(&into));
        let mut packed = call(&source, "work_pack", json!({ "checkout": rest(&source) }))?;
        let made = packed["pack"].as_str().unwrap_or_default().to_string();
        // A copy on the target machine is dropped by a take that ran; one
        // a failed carry or a take lost in transport left is dropped here.
        let mut copy: Option<String> = None;
        if host(&source) != host(&target) {
            let bytes = packed["bytes"].as_u64().unwrap_or(0);
            let read = |method: &str, params: Value| {
                opening.set(None);
                raw_call(&source, method, params)
            };
            let broke_off = |_: &str| match &source {
                Route::Local(_) => false,
                Route::Remote { host, .. } => !remotes
                    .live_connection(host)
                    .is_some_and(|connection| opening.get() == Some(connection.opening())),
            };
            let back = || match &source {
                Route::Local(_) => false,
                Route::Remote { host, .. } => back(&remotes, host),
            };
            let carried = chord_core::take_work::carry(
                &made,
                bytes,
                &read,
                &broke_off,
                &back,
                &mut |piece| {
                    let written = call(
                        &target,
                        "work_pack_write",
                        json!({ "pack": copy, "data": piece }),
                    )?;
                    copy = written.as_str().map(str::to_string);
                    Ok(())
                },
            )
            .and_then(|()| {
                copy.clone()
                    .ok_or_else(|| "The session's work came across empty".to_string())
            });
            let _ = call(&source, "work_pack_drop", json!({ "pack": made }));
            match carried {
                Ok(carried) => packed["pack"] = json!(carried),
                Err(error) => {
                    if let Some(copy) = &copy {
                        let _ = call(&target, "work_pack_drop", json!({ "pack": copy }));
                    }
                    return Err(error);
                }
            }
        }
        let mut taken = call(
            &target,
            "work_take",
            json!({
                "into": rest(&target),
                "pack": packed,
                "name": name,
                "uncommitted": uncommitted,
                "message": message,
            }),
        )
        .inspect_err(|_| {
            if let Some(copy) = &copy {
                let _ = call(&target, "work_pack_drop", json!({ "pack": copy }));
            }
        })?;
        if let (Some(host), Some(path)) = (host(&target), taken["worktree"].as_str()) {
            taken["worktree"] = json!(chord_core::remote_path::with_host(&host, path));
        }
        Ok(taken)
    })
    .await
}

#[tauri::command]
async fn git_content(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    file: String,
) -> Result<Value, String> {
    let f = file.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "git_content",
        move |rest| json!({ "root": rest, "file": file }),
        move |core, root| core.git_content(Path::new(root), &f),
    )
    .await
}

#[tauri::command]
async fn file_read(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    file: String,
) -> Result<Value, String> {
    let f = file.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "file_read",
        move |rest| json!({ "root": rest, "file": file }),
        move |core, root| core.file_read(Path::new(root), &f),
    )
    .await
}

#[tauri::command]
async fn file_write(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    file: String,
    text: String,
    stamp: Option<String>,
    overwrite: Option<bool>,
) -> Result<Value, String> {
    let overwrite = overwrite.unwrap_or(false);
    let (f, t, s) = (file.clone(), text.clone(), stamp.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "file_write",
        move |rest| {
            json!({ "root": rest, "file": file, "text": text, "stamp": stamp, "overwrite": overwrite })
        },
        move |core, root| core.file_write(Path::new(root), &f, &t, s.as_deref(), overwrite),
    )
    .await
}

#[tauri::command]
async fn path_rename(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    from: String,
    to: String,
) -> Result<Value, String> {
    let (a, b) = (from.clone(), to.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "path_rename",
        move |rest| json!({ "root": rest, "from": from, "to": to }),
        move |core, root| core.path_rename(Path::new(root), &a, &b),
    )
    .await
}

#[tauri::command]
async fn path_delete(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
    path: String,
) -> Result<Value, String> {
    let p = path.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "path_delete",
        move |rest| json!({ "root": rest, "path": path }),
        move |core, root| core.path_delete(Path::new(root), &p),
    )
    .await
}

#[tauri::command]
async fn git_watch(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    root: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&root),
        "git_watch",
        |rest| json!({ "root": rest }),
        |core, root| core.git_watch(Path::new(root)),
    )
    .await
}

/// The files the viewer shows, on the machine the project is on: the
/// core there watches them where they are.
#[tauri::command]
async fn watch_shown(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    files: Vec<String>,
) -> Result<Value, String> {
    let sent = files.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "watch_shown",
        move |_| json!({ "files": sent }),
        move |core, _| {
            let paths: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
            core.watch_shown(&paths);
            Ok(())
        },
    )
    .await
}

/// Nothing to route by, so every core stops watching.
#[tauri::command]
async fn git_unwatch(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
) -> Result<(), String> {
    core.git_unwatch();
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        for connection in remotes.all() {
            let _ = connection.call("git_unwatch", Value::Null);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn pty_write(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    data: String,
) -> Result<(), String> {
    match route(&id) {
        Route::Local(id) => core.pty_write(&id, data.as_bytes()),
        Route::Remote { host, rest } => {
            let remotes = Arc::clone(&remotes);
            blocking(move || {
                remotes
                    .connection(&host)?
                    .call("pty_write", json!({ "id": rest, "data": data }))
                    .map(|_| ())
            })
            .await
        }
    }
}

#[tauri::command]
async fn pty_resize(
    core: State<'_, Arc<Core>>,
    hub: State<'_, Arc<Hub>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    cols: u16,
    rows: u16,
    active: Option<bool>,
) -> Result<Value, String> {
    // A machine other computers' windows reach sizes a terminal to the
    // window used last: whether this one was is said. This machine is one
    // such where other machines are attached to it.
    let active = active.unwrap_or(true);
    match route(&id) {
        Route::Local(id) => hub.resize_here(&core, &id, cols, rows, active),
        Route::Remote { host, rest } => {
            let remotes = Arc::clone(&remotes);
            blocking(move || {
                remotes.connection(&host)?.call(
                    "pty_resize",
                    json!({ "id": rest, "cols": cols, "rows": rows, "active": active }),
                )
            })
            .await
        }
    }
}

#[tauri::command]
async fn pty_kill(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
) -> Result<(), String> {
    match route(&id) {
        Route::Local(id) => core.pty_kill(&id),
        Route::Remote { host, rest } => {
            let remotes = Arc::clone(&remotes);
            blocking(move || {
                remotes
                    .connection(&host)?
                    .call("pty_kill", json!({ "id": rest }))
                    .map(|_| ())
            })
            .await
        }
    }
}

#[tauri::command]
async fn pty_cwd(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
) -> Result<Option<String>, String> {
    match route(&id) {
        Route::Local(id) => core.pty_cwd(&id),
        Route::Remote { host, rest } => {
            let remotes = Arc::clone(&remotes);
            blocking(move || {
                let cwd = remotes
                    .connection(&host)?
                    .call("pty_cwd", json!({ "id": rest }))?;
                Ok(cwd.as_str().map(|path| with_host(&host, path)))
            })
            .await
        }
    }
}

/// What runs under a session's process, on whichever machine it is.
#[tauri::command]
async fn pty_processes(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "pty_processes",
        |rest| json!({ "id": rest }),
        |core, id| core.pty_processes(id),
    )
    .await
}

#[tauri::command]
async fn pty_stop_process(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    id: String,
    pid: u32,
) -> Result<Value, String> {
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&id),
        "pty_stop_process",
        move |rest| json!({ "id": rest, "pid": pid }),
        move |core, id| core.pty_stop_process(id, pid),
    )
    .await
}

/// The settings of this machine, and whether a file held them yet. Never
/// routed: the window follows the settings of the machine it runs on.
#[tauri::command]
async fn settings_get(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.settings_get().and_then(value)).await
}

#[tauri::command]
async fn settings_set(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    change: Value,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        let settings = core.settings_set(&change)?;
        // A machine reached from this one follows its notes and agents
        // switches.
        if change.get("notesOn").is_some() || change.get("agentsOn").is_some() {
            remotes.follow_switches();
        }
        value(settings)
    })
    .await
}

#[tauri::command]
async fn settings_hand_over(core: State<'_, Arc<Core>>, held: Value) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.settings_hand_over(&held).and_then(value)).await
}

/// The user's own stylesheet on this machine. Never routed, like the
/// settings.
#[tauri::command]
async fn styles_get(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.styles_get().and_then(value)).await
}

#[tauri::command]
async fn styles_set(core: State<'_, Arc<Core>>, css: String) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.styles_set(&css).and_then(value)).await
}

/// The Chord account on this machine, as the window shows it. Never
/// routed: the account is this machine's, like the settings.
#[tauri::command]
async fn account_overview(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.overview())).await
}

/// Signs this machine in, opening the sign-in page in the user's browser,
/// and waits for the browser to come back or the sign-in to be cancelled.
#[tauri::command]
async fn account_sign_in(app: AppHandle, core: State<'_, Arc<Core>>) -> Result<Value, String> {
    use tauri_plugin_opener::OpenerExt;
    let core = Arc::clone(&core);
    blocking(move || {
        let opened = core.account()?.sign_in(|link| {
            if let Err(error) = app.opener().open_url(link, None::<&str>) {
                eprintln!("account sign-in: {error}");
            }
        })?;
        // Signing in, from anywhere, answers the welcome's ask.
        if opened.signed_in {
            if let Some(home) = chord_core::api::home_directory() {
                chord_core::setup::ask_answered(&home);
            }
        }
        value(opened)
    })
    .await
}

#[tauri::command]
async fn account_sign_in_cancel(core: State<'_, Arc<Core>>) -> Result<(), String> {
    core.account()?.cancel_sign_in();
    Ok(())
}

#[tauri::command]
async fn account_sign_out(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.sign_out()?)).await
}

/// Signs every machine on the account out, this one too.
#[tauri::command]
async fn account_sign_out_everywhere(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.sign_out_everywhere()?)).await
}

/// Deletes the account, after a sign-in through GitHub again, opened in
/// the user's browser, shows the user is `login`.
#[tauri::command]
async fn account_delete(
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    login: String,
) -> Result<Value, String> {
    use tauri_plugin_opener::OpenerExt;
    let core = Arc::clone(&core);
    blocking(move || {
        value(core.account()?.delete_account(&login, |link| {
            if let Err(error) = app.opener().open_url(link, None::<&str>) {
                eprintln!("account delete sign-in: {error}");
            }
        })?)
    })
    .await
}

/// The event an export under way tells its progress by.
const ACCOUNT_EXPORT_PROGRESS: &str = "account_export_progress";

/// The cancel of the export under way, one at a time.
#[derive(Default)]
struct Exporting(std::sync::Mutex<Option<chord_core::account_signin::Cancel>>);

/// Writes everything the account holds into a zip in the Downloads
/// folder, named for `day`, the window's date. Answers where it went, or
/// null when it was cancelled.
#[tauri::command]
async fn account_export(
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    exporting: State<'_, Arc<Exporting>>,
    day: String,
) -> Result<Value, String> {
    let folder = app
        .path()
        .download_dir()
        .map_err(|error| error.to_string())?;
    let cancel = chord_core::account_signin::Cancel::new();
    {
        let mut held = exporting.0.lock().map_err(|error| error.to_string())?;
        if held.is_some() {
            return Err("an export is under way".into());
        }
        *held = Some(cancel.clone());
    }
    let exporting = Arc::clone(&exporting);
    let core = Arc::clone(&core);
    blocking(move || {
        let exported = core.account().and_then(|account| {
            account.export(
                &folder,
                &day,
                |progress| {
                    let _ = app.emit(ACCOUNT_EXPORT_PROGRESS, progress);
                },
                &cancel,
            )
        });
        if let Ok(mut held) = exporting.0.lock() {
            *held = None;
        }
        value(exported?)
    })
    .await
}

/// Ends the export under way, which then answers null and leaves no file.
#[tauri::command]
async fn account_export_cancel(exporting: State<'_, Arc<Exporting>>) -> Result<(), String> {
    if let Some(cancel) = exporting
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .as_ref()
    {
        cancel.cancel();
    }
    Ok(())
}

#[tauri::command]
async fn account_machines(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.machines()?)).await
}

#[tauri::command]
async fn account_machine_remove(core: State<'_, Arc<Core>>, id: String) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || {
        let removed = core.account()?.remove_machine(&id)?;
        core.phone_removed(&id);
        value(removed)
    })
    .await
}

/// Gives a machine of the account a new name, this machine where `id` is
/// none, and lists the machines again.
#[tauri::command]
async fn account_machine_rename(
    core: State<'_, Arc<Core>>,
    id: Option<String>,
    name: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.rename_machine(id.as_deref(), &name)?)).await
}

#[tauri::command]
async fn account_switch(
    core: State<'_, Arc<Core>>,
    part: chord_core::account_here::SyncPart,
    on: bool,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.switch(part, on)?)).await
}

/// The same rows, paths and run ids as subsequent sessions_held events.
#[tauri::command]
async fn sessions_held(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    host: String,
    projects: Option<bool>,
) -> Result<Value, String> {
    routed_homeward(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&host),
        "sessions_held",
        move |_| {
            if projects == Some(true) {
                json!({"watchHeld":true})
            } else {
                Value::Null
            }
        },
        |host, rows| remote::homeward(host, chord_core::sessions_held::SESSIONS_HELD, rows),
        |core, _| Ok(json!({ "rows": core.sessions_held() })),
    )
    .await
}

/// Holds a session for a move: one on the host of `project` for this
/// machine, or one of this machine for the one `request` names.
#[tauri::command]
async fn session_hold(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    request: Value,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let Route::Remote { host, .. } = route(&project) else {
        return blocking(move || {
            let request = serde_json::from_value(request).map_err(|e| e.to_string())?;
            value(core.session_hold(&request)?)
        })
        .await;
    };
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        let connection = remotes.connection(&host)?;
        let mut params = request;
        if !connection.session_hold() {
            return Err("That machine needs a newer Chord.".into());
        }
        params["sessionTransfer"] = Value::Bool(true);
        params["target"] = Value::String(core.account()?.hold_destination()?);
        params["takesMessages"] = Value::Bool(true);
        connection.call("session_hold", params)
    })
    .await
}

/// Asks the machine `host` to take in a session of this one, or how far it
/// is. One that cannot says which kind it is: `server` or `older`.
#[tauri::command]
async fn session_take_in(
    remotes: State<'_, Arc<Remotes>>,
    host: String,
    request: Value,
) -> Result<Value, String> {
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        let connection = remotes.connection(&host)?;
        if !connection.session_take_in() {
            // Only a daemon says how it was installed.
            let state = if connection.about().is_some() {
                "server"
            } else {
                "older"
            };
            return Ok(json!({ "state": state }));
        }
        let mut request = request;
        request["sessionTransfer"] = Value::Bool(true);
        connection.call("session_take_in", request)
    })
    .await
}

/// Has the machine `host` give back the session `token` that was sent
/// there under `claim`.
#[tauri::command]
async fn session_move_back(
    remotes: State<'_, Arc<Remotes>>,
    host: String,
    token: String,
    claim: String,
) -> Result<Value, String> {
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        remotes.connection(&host)?.call(
            "session_move_back",
            json!({ "token": token, "claim": claim }),
        )
    })
    .await
}

#[tauri::command]
async fn session_take_back(core: State<'_, Arc<Core>>, token: String) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.take_back(&token)?)).await
}

/// The user confirmed that the session is not on the machine that deleted it.
#[tauri::command]
async fn session_start_here_anyway(
    core: State<'_, Arc<Core>>,
    token: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.start_here_anyway(&token)?)).await
}

#[tauri::command]
async fn close_idle_child(
    core: State<'_, Arc<Core>>,
    token: String,
    conversation: String,
    run: Option<String>,
    remote_starter: bool,
) -> Result<bool, String> {
    let core = Arc::clone(&core);
    blocking(move || {
        Ok(core.close_idle_child(&token, &conversation, run.as_deref(), remote_starter))
    })
    .await
}

#[tauri::command]
async fn stop_child(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    conversation: String,
    starter: String,
) -> Result<Value, String> {
    let mut params = json!({"conversation":conversation,"starter":starter});
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "stop_child",
        move |path| {
            params["project"] = Value::String(path);
            params
        },
        move |core, path| core.stop_child(path, &conversation, &starter),
    )
    .await
}

/// The host checks that the held session has no run before starting it.
#[tauri::command]
async fn sessions_held_resume(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
) -> Result<Value, String> {
    let params = json!({ "token": token });
    routed_homeward(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "sessions_held_resume",
        move |_| params,
        remote::held_start_homeward,
        move |core, _| core.sessions_held_resume(&token),
    )
    .await
}

/// Marks the session `token` of `project` read as of its turn at `turn`
/// on the machine that holds it, this one or another.
#[tauri::command]
async fn sessions_held_read(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
    turn: Option<u64>,
) -> Result<Value, String> {
    let said = token.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "sessions_held_read",
        move |_| json!({ "token": said, "turn": turn }),
        move |core, _| core.sessions_held_read(&token, turn),
    )
    .await
}

#[tauri::command]
async fn sessions_held_unread(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
) -> Result<Value, String> {
    let said = token.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "sessions_held_unread",
        move |_| json!({ "token": said }),
        move |core, _| core.sessions_held_unread(&token),
    )
    .await
}

#[tauri::command]
async fn sessions_held_seen(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
    turn: Option<u64>,
    requests: Vec<String>,
) -> Result<Value, String> {
    let params = json!({"token":token,"turn":turn,"requests":requests});
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "sessions_held_seen",
        move |_| params,
        move |core, _| core.sessions_held_seen(&token, turn, &requests),
    )
    .await
}
#[tauri::command]
fn relay_screen(window: tauri::Window, remotes: State<'_, Arc<Remotes>>, runs: Vec<String>) {
    remotes.screen(window.label(), Some(runs));
}

#[tauri::command]
async fn sessions_held_open(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    token: String,
    open: bool,
) -> Result<Value, String> {
    // Reporting a view must not bring up a connection.
    if let Route::Remote { host, .. } = route(&project) {
        if !remotes
            .live_connection(&host)
            .is_some_and(|c| c.accepts_notification_reports())
        {
            return Ok(Value::Null);
        }
    }
    let params = json!({"token":token,"open":open,"snapshot":true});
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "sessions_held_open",
        move |_| params,
        // On the hosting computer recent input already holds the
        // event back. Only another device needs a grace period.
        move |core, _| {
            if open {
                core.sessions_held_unseen(&token)
            } else {
                Ok(Value::Null)
            }
        },
    )
    .await
}

#[tauri::command]
async fn account_sessions_here(
    core: State<'_, Arc<Core>>,
    rows: Vec<chord_core::sessions_held::HeldRow>,
    projects: Option<Vec<chord_core::sessions_held::HeldProject>>,
) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || {
        let synced = rows.iter().map(Into::into).collect();
        core.sessions_held_here(rows);
        core.projects_held_here(projects.unwrap_or_default());
        core.account()?.sessions_here(synced)
    })
    .await
}

#[tauri::command]
async fn account_sessions_gone(
    core: State<'_, Arc<Core>>,
    tokens: Vec<String>,
) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || core.account()?.sessions_gone(tokens)).await
}

/// The checks of another machine's session `token`, read against the
/// project `folders` the window has open, with the work going `into` the
/// place asked for and under the harness `account` named, when given. With
/// `now` the account is asked what changed first, and the work goes where it
/// goes by itself.
#[tauri::command]
async fn account_continue_checks(
    core: State<'_, Arc<Core>>,
    token: String,
    folders: Vec<String>,
    into: Option<chord_core::continue_work::Destination>,
    account: Option<String>,
    now: Option<bool>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || {
        let here = core.account()?;
        value(if now == Some(true) {
            here.continue_checks_now(&token, &folders, account.as_deref())?
        } else {
            here.continue_checks(&token, &folders, into, account.as_deref())?
        })
    })
    .await
}

/// The event continuing tells its progress by.
const ACCOUNT_CONTINUE_PROGRESS: &str = "account_continue_progress";

/// The cancel of each attempt at continuing a session here, by the id the
/// window gave the attempt, and whether its run has begun. A cancel that
/// comes before its run begins is held a while, so that run is cancelled
/// at once; one that comes after its run ended is held for an attempt that
/// never comes, and touches no other.
#[derive(Default)]
struct Continuing(std::sync::Mutex<Attempts>);

/// The attempts at continuing, by id.
#[derive(Default)]
struct Attempts(std::collections::HashMap<String, Held>);

/// A cancel held for an attempt at continuing, under way or about to be.
struct Held {
    cancel: chord_core::account_signin::Cancel,
    /// The session its run continues, once it has begun.
    running: Option<String>,
    at: std::time::Instant,
}

/// How long a cancel that came before its run is held.
const CANCEL_AHEAD_FOR: std::time::Duration = std::time::Duration::from_secs(30);

impl Attempts {
    /// Begins the run of `attempt` continuing the session `token`,
    /// answering its cancel: already cancelled when a cancel of it came
    /// first. Refuses while another run continues that session.
    fn begin(
        &mut self,
        attempt: &str,
        token: &str,
        now: std::time::Instant,
    ) -> Result<chord_core::account_signin::Cancel, String> {
        self.0.retain(|_, one| {
            one.running.is_some() || now.duration_since(one.at) < CANCEL_AHEAD_FOR
        });
        if self
            .0
            .values()
            .any(|one| one.running.as_deref() == Some(token))
        {
            return Err("that session is being continued".into());
        }
        if self.0.get(attempt).is_some_and(|one| one.running.is_some()) {
            return Err("that attempt is under way".into());
        }
        let cancel = self
            .0
            .remove(attempt)
            .map(|one| one.cancel)
            .unwrap_or_default();
        self.0.insert(
            attempt.to_string(),
            Held {
                cancel: cancel.clone(),
                running: Some(token.to_string()),
                at: now,
            },
        );
        Ok(cancel)
    }

    /// Ends the run of `attempt`.
    fn end(&mut self, attempt: &str) {
        self.0.remove(attempt);
    }

    /// Cancels `attempt`: its run stops before its next step, or, not
    /// begun yet, stops before its first.
    fn cancel(&mut self, attempt: &str, now: std::time::Instant) {
        self.0.retain(|_, one| {
            one.running.is_some() || now.duration_since(one.at) < CANCEL_AHEAD_FOR
        });
        self.0
            .entry(attempt.to_string())
            .or_insert_with(|| Held {
                cancel: chord_core::account_signin::Cancel::new(),
                running: None,
                at: now,
            })
            .cancel
            .cancel();
    }
}

/// Continues another machine's session here as `choice` says, as the
/// window's `attempt`, telling each step on `account_continue_progress`.
/// Answers how it ended.
#[tauri::command]
async fn account_continue(
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    continuing: State<'_, Arc<Continuing>>,
    choice: chord_core::account_here::ContinueChoice,
    attempt: String,
) -> Result<Value, String> {
    let cancel = continuing
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .begin(&attempt, &choice.token, std::time::Instant::now())?;
    let continuing = Arc::clone(&continuing);
    let core = Arc::clone(&core);
    blocking(move || {
        let outcome = core.account().and_then(|account| {
            account.continue_here(
                &choice,
                |progress| {
                    let _ = app.emit(ACCOUNT_CONTINUE_PROGRESS, progress);
                },
                &cancel,
            )
        });
        if let Ok(mut held) = continuing.0.lock() {
            held.end(&attempt);
        }
        value(outcome?)
    })
    .await
}

/// Cancels the window's `attempt` at continuing a session; it stops before
/// its next step and undoes what it did, unless its home is already being
/// written. An attempt not begun yet stops before its first step.
#[tauri::command]
async fn account_continue_cancel(
    continuing: State<'_, Arc<Continuing>>,
    attempt: String,
) -> Result<(), String> {
    continuing
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .cancel(&attempt, std::time::Instant::now());
    Ok(())
}

/// Claims the home again for the session `token`, whose claim could not
/// be read.
#[tauri::command]
async fn account_continue_claim(
    core: State<'_, Arc<Core>>,
    token: String,
) -> Result<chord_core::account_here::ContinueOutcome, String> {
    let core = Arc::clone(&core);
    blocking(move || core.account()?.continue_claim(&token)).await
}

/// Undoes what continuing the session `token` did, whose claim could not
/// be read; answers what could not be undone and where the checkout is.
#[tauri::command]
async fn account_continue_undo(
    core: State<'_, Arc<Core>>,
    token: String,
) -> Result<chord_core::account_here::Undone, String> {
    let core = Arc::clone(&core);
    blocking(move || core.account()?.continue_undo(&token)).await
}

/// The sessions that moved here and can still be moved back.
#[tauri::command]
async fn account_moved_here(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.moves_kept()?)).await
}

/// Moves the session `token` back to the machine it came from, ending its
/// run here first.
#[tauri::command]
async fn account_move_back(
    core: State<'_, Arc<Core>>,
    token: String,
) -> Result<chord_core::account_here::MovedBack, String> {
    let core = Arc::clone(&core);
    blocking(move || core.move_back(&token)).await
}

/// Says that a window was told how moving the session `token` back ended.
#[tauri::command]
async fn account_moved_back_told(core: State<'_, Arc<Core>>, token: String) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || core.account()?.moved_back_told(&token)).await
}

/// Keeps the move of the session `token` here for good.
#[tauri::command]
async fn account_stay_here(core: State<'_, Arc<Core>>, token: String) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || core.account()?.stay_here(&token)).await
}

/// Lets go of the run of the session `token` whose claim could not be
/// read, keeping the conversation and the work as they are.
#[tauri::command]
async fn account_continue_forget(core: State<'_, Arc<Core>>, token: String) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || core.account()?.continue_forget(&token)).await
}

/// Every run of continuing that waits on the user.
#[tauri::command]
async fn account_continue_waiting(
    core: State<'_, Arc<Core>>,
) -> Result<Vec<chord_core::account_here::WaitingRun>, String> {
    let core = Arc::clone(&core);
    blocking(move || Ok(core.account()?.continue_waiting())).await
}

#[tauri::command]
async fn account_choose(
    core: State<'_, Arc<Core>>,
    side: chord_core::account_here::Side,
    kept: Vec<chord_core::account_here::Kept>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.choose(side, &kept)?)).await
}

#[tauri::command]
async fn account_approve(
    core: State<'_, Arc<Core>>,
    kind: String,
    id: String,
    digest: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.approve_account_change(&kind, &id, &digest)?)).await
}

#[tauri::command]
async fn account_decline(
    core: State<'_, Arc<Core>>,
    kind: String,
    id: String,
    digest: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.decline(&kind, &id, &digest)?)).await
}

/// Takes back an approval or decline given since Settings opened, so the
/// change waits again.
#[tauri::command]
async fn account_reopen(
    core: State<'_, Arc<Core>>,
    kind: String,
    id: String,
    digest: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.reopen(&kind, &id, &digest)?)).await
}

/// Removes a thing kept here, whose record is gone from the account, from
/// this machine too.
#[tauri::command]
async fn account_kept_remove(
    core: State<'_, Arc<Core>>,
    kind: String,
    id: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.remove_kept(&kind, &id)?)).await
}

/// Writes a thing kept here, whose record is gone from the account, back
/// to the account.
#[tauri::command]
async fn account_kept_write_back(
    core: State<'_, Arc<Core>>,
    kind: String,
    id: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.write_back(&kind, &id)?)).await
}

#[tauri::command]
async fn account_met_dismiss(
    core: State<'_, Arc<Core>>,
    kind: String,
    id: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.dismiss_met(&kind, &id)?)).await
}

/// The account key, once the operating system's check of who is at the
/// machine passed; null when it did not. `password` is the login password
/// Chord asked for itself, where the check answered that it must.
#[tauri::command]
async fn account_key_show(
    window: tauri::Window,
    core: State<'_, Arc<Core>>,
    password: Option<String>,
) -> Result<Option<String>, String> {
    let core = Arc::clone(&core);
    let password = password.map(zeroize::Zeroizing::new);
    blocking(move || account_key::show(&window, core.account()?, false, password)).await
}

/// The account key made here while it waits to be shown, once the
/// operating system's check passed; null when it did not, or once the
/// user has kept it.
#[tauri::command]
async fn account_key_first_show(
    window: tauri::Window,
    core: State<'_, Arc<Core>>,
    password: Option<String>,
) -> Result<Option<String>, String> {
    let core = Arc::clone(&core);
    let password = password.map(zeroize::Zeroizing::new);
    blocking(move || account_key::show(&window, core.account()?, true, password)).await
}

/// Saves the account key to a file the user picks; with `first`, only the
/// key made here while it waits to be shown. Answers whether it was saved.
#[tauri::command]
async fn account_key_save(
    app: AppHandle,
    window: tauri::Window,
    core: State<'_, Arc<Core>>,
    first: bool,
    password: Option<String>,
) -> Result<bool, String> {
    let core = Arc::clone(&core);
    let password = password.map(zeroize::Zeroizing::new);
    blocking(move || account_key::save(&app, &window, core.account()?, first, password)).await
}

/// Puts the shown account key on the clipboard, concealed where the
/// system can say so.
#[tauri::command]
async fn account_key_copy(
    app: AppHandle,
    window: tauri::Window,
    core: State<'_, Arc<Core>>,
    password: Option<String>,
) -> Result<bool, String> {
    let core = Arc::clone(&core);
    let password = password.map(zeroize::Zeroizing::new);
    blocking(move || account_key::copy(&app, &window, core.account()?, password)).await
}

/// Takes the copied account key off the clipboard if it is still there.
#[tauri::command]
async fn account_key_copy_end(app: AppHandle) -> Result<(), String> {
    blocking(move || account_key::end_copy(&app, None)).await
}

#[tauri::command]
async fn account_key_kept(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.key_kept()?)).await
}

#[tauri::command]
async fn account_join_key(core: State<'_, Arc<Core>>, key: String) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || {
        let key = zeroize::Zeroizing::new(key);
        value(core.account()?.join_with_key(&key)?)
    })
    .await
}

#[tauri::command]
async fn account_pair_start(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.pair_start()?)).await
}

#[tauri::command]
async fn account_pair_cancel(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.pair_cancel())).await
}

/// "I have lost my key": starts the account again from this machine.
#[tauri::command]
async fn account_reset(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.reset_account()?)).await
}

#[tauri::command]
async fn account_request_approve(
    core: State<'_, Arc<Core>>,
    pairing: String,
    code: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || {
        let code = zeroize::Zeroizing::new(code);
        value(core.account()?.approve_request(&pairing, &code)?)
    })
    .await
}

#[tauri::command]
async fn account_request_not_me(
    core: State<'_, Arc<Core>>,
    pairing: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.not_me(&pairing)?)).await
}

#[tauri::command]
async fn account_answer_dismiss(
    core: State<'_, Arc<Core>>,
    pairing: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.dismiss_answer(&pairing))).await
}

/// The QR code of an address the window shows, or null where it is too long
/// for one.
#[tauri::command]
fn qr_code(text: String) -> Result<Value, String> {
    value(chord_core::account_here::qr(&text))
}

/// Shows a code for a phone to join the account with.
#[tauri::command]
async fn account_phone_start(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.phone_start()?)).await
}

/// Hides the code, or forgets how adding a phone ended.
#[tauri::command]
async fn account_phone_cancel(
    core: State<'_, Arc<Core>>,
    pairing: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.phone_cancel(&pairing)?)).await
}

/// Adds the phone that asks, once the operating system's check of who is
/// at the machine passed; null when it did not. `password` is as for
/// [`account_key_show`].
#[tauri::command]
async fn account_phone_add(
    window: tauri::Window,
    core: State<'_, Arc<Core>>,
    pairing: String,
    digits: String,
    password: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let password = password.map(zeroize::Zeroizing::new);
    blocking(move || {
        value(account_key::add_phone(
            &window,
            core.account()?,
            &pairing,
            &digits,
            password,
        )?)
    })
    .await
}

#[tauri::command]
async fn account_phone_not_me(
    core: State<'_, Arc<Core>>,
    pairing: String,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.phone_not_me(&pairing)?)).await
}

#[tauri::command]
async fn account_new_key_plan(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.new_key_plan()?)).await
}

#[tauri::command]
async fn account_new_key_make(
    core: State<'_, Arc<Core>>,
    take_out: Vec<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || value(core.account()?.new_key_make(&take_out)?)).await
}

/// The plugin sources on this machine, with their plugins and states.
#[tauri::command]
async fn plugin_sources(core: State<'_, Arc<Core>>) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.plugin_sources().and_then(value)).await
}

#[tauri::command]
async fn plugin_add(
    core: State<'_, Arc<Core>>,
    location: String,
    reference: Option<String>,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || {
        core.plugin_add(&location, reference.as_deref())
            .and_then(value)
    })
    .await
}

/// Clones a source the app's own list names, so its plugins can be turned
/// on.
#[tauri::command]
async fn plugin_fetch(core: State<'_, Arc<Core>>, id: String) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.plugin_fetch(&id).and_then(value)).await
}

#[tauri::command]
async fn plugin_remove(core: State<'_, Arc<Core>>, id: String) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || core.plugin_remove(&id)).await
}

#[tauri::command]
async fn plugin_check(core: State<'_, Arc<Core>>, id: String) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.plugin_check(&id).and_then(value)).await
}

#[tauri::command]
async fn plugin_update(core: State<'_, Arc<Core>>, id: String) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.plugin_update(&id).and_then(value)).await
}

#[tauri::command]
async fn plugin_enable(
    core: State<'_, Arc<Core>>,
    id: String,
    name: String,
    on: bool,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    blocking(move || core.plugin_enable(&id, &name, on).and_then(value)).await
}

/// The projects open in the window, each machine told the ones on it: a
/// plugin runs where its project is, so the paths are split by host and go
/// on without it. A host whose last project closed is told so too.
#[tauri::command]
async fn phone_opened_projects(core: State<'_, Arc<Core>>) -> Result<Vec<String>, String> {
    let core = Arc::clone(&core);
    blocking(move || core.phone_opened_projects()).await
}

#[tauri::command]
async fn plugin_projects(
    profiles: Option<std::collections::HashMap<String, std::collections::HashMap<String, String>>>,
    picked: Option<std::collections::HashMap<String, Option<String>>>,
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    paths: Vec<String>,
) -> Result<(), String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        let mut here: Vec<String> = Vec::new();
        let mut elsewhere: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for host in remotes.hosts() {
            elsewhere.entry(host).or_default();
        }
        for path in paths {
            match route(&path) {
                Route::Local(path) => here.push(path),
                Route::Remote { host, rest } => elsewhere.entry(host).or_default().push(rest),
            }
        }
        core.phone_picks(picked.unwrap_or_default(), profiles.unwrap_or_default());
        core.plugin_projects(here)?;
        for (host, paths) in elsewhere {
            // Saying which projects are open is news, not a request: a
            // machine that cannot be reached hears it the next time.
            let _ = remotes.connection(&host).and_then(|connection| {
                connection.call("plugin_projects", json!({ "paths": paths }))
            });
        }
        Ok(())
    })
    .await
}

/// An action on a plugin's row or its section's header, run by the plugin
/// where the project is.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn plugin_action(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    source: String,
    plugin: String,
    section: String,
    action: String,
    row: Option<String>,
    input: Value,
    project: String,
    session: Option<String>,
) -> Result<Value, String> {
    let (s, p, c, a, r, i, t) = (
        source.clone(),
        plugin.clone(),
        section.clone(),
        action.clone(),
        row.clone(),
        input.clone(),
        session.clone(),
    );
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "plugin_action",
        move |rest| {
            json!({ "source": source, "plugin": plugin, "section": section, "action": action, "row": row, "input": input, "project": rest, "session": session })
        },
        move |core, project| {
            core.plugin_action(&s, &p, &c, &a, r.as_deref(), &i, project, t.as_deref())
        },
    )
    .await
}

/// A command a plugin put in the palette, picked; the plugin runs where
/// the project is.
#[tauri::command]
async fn plugin_palette_pick(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    source: String,
    plugin: String,
    command: String,
    project: String,
    session: Option<String>,
) -> Result<Value, String> {
    let (s, p, c, t) = (
        source.clone(),
        plugin.clone(),
        command.clone(),
        session.clone(),
    );
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "plugin_palette_pick",
        move |rest| {
            json!({ "source": source, "plugin": plugin, "command": command, "project": rest, "session": session })
        },
        move |core, project| core.plugin_palette_pick(&s, &p, &c, project, t.as_deref()),
    )
    .await
}

/// A message from a plugin's page to the plugin, which runs where the
/// project is.
#[tauri::command]
async fn plugin_view_message(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    source: String,
    plugin: String,
    project: String,
    payload: Value,
    acted: Option<bool>,
) -> Result<Value, String> {
    let (s, p, d) = (source.clone(), plugin.clone(), payload.clone());
    let acted = acted.unwrap_or(false);
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "plugin_view_message",
        move |rest| {
            json!({ "source": source, "plugin": plugin, "project": rest, "payload": payload, "acted": acted })
        },
        move |core, project| core.plugin_view_message(&s, &p, project, &d, acted),
    )
    .await
}

/// What came of a line a plugin sent a session, told to the plugin where
/// the project it asked in is.
#[tauri::command]
async fn plugin_sent(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    request: String,
    outcome: String,
) -> Result<Value, String> {
    let (r, o) = (request.clone(), outcome.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "plugin_sent",
        move |_| json!({ "request": request, "outcome": outcome }),
        move |core, _| core.plugin_sent(&r, &o),
    )
    .await
}

/// What came of a line a plugin told a session, told to the plugin where
/// the project the session was heard in is.
#[tauri::command]
async fn plugin_told(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    request: String,
    outcome: String,
) -> Result<Value, String> {
    let (r, o) = (request.clone(), outcome.clone());
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "plugin_told",
        move |_| json!({ "request": request, "outcome": outcome }),
        move |core, _| core.plugin_told(&r, &o),
    )
    .await
}

/// What the window says of a project's sessions after their start, for the
/// plugins where the project is: a folder one ran in is named there without
/// the host on it.
#[tauri::command]
async fn plugin_sessions_told(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    sessions: Vec<Value>,
) -> Result<Value, String> {
    let sessions: Vec<Value> = sessions
        .into_iter()
        .map(|mut session| {
            if let Some(cwd) = session.pointer_mut("/ended/cwd") {
                if let Some(Route::Remote { rest, .. }) = cwd.as_str().map(route) {
                    *cwd = Value::String(rest);
                }
            }
            session
        })
        .collect();
    let told = sessions.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "plugin_sessions_told",
        move |rest| json!({ "project": rest, "sessions": sessions }),
        move |core, project| {
            let told: Vec<chord_core::plugins::SessionNews> =
                serde_json::from_value(Value::Array(told)).map_err(|e| e.to_string())?;
            core.plugin_sessions_told(project, &told)
        },
    )
    .await
}

/// How a plugin's start came out, told where the project it asked in is.
#[tauri::command]
async fn plugin_start_settled(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
    request: String,
    started: bool,
) -> Result<Value, String> {
    let r = request.clone();
    routed(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&project),
        "plugin_start_settled",
        move |_| json!({ "request": request, "started": started }),
        move |core, _| core.plugin_start_settled(&r, started),
    )
    .await
}

/// The main window's initial lists and the sequence they include.
#[tauri::command]
fn machine_lists(relay: State<'_, Arc<relay::Relay>>) -> Value {
    relay.lists.window(true);
    relay.lists.snapshot()
}

/// Where the relay stands for the account this machine is signed in to,
/// and the account's other machines with whether each can be opened:
/// `{ relay: { state, detail? }, machines }`. No machine is listed while
/// the relay is not connected.
#[tauri::command]
async fn relay_machines(
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    relay: State<'_, Arc<relay::Relay>>,
) -> Result<Value, String> {
    let (core, relay) = (Arc::clone(&core), Arc::clone(&relay));
    blocking(move || relay.machines(&app, &core)).await
}

/// Reads the account again and asks which machines are there. What comes
/// of it arrives as `relay_changed`.
#[tauri::command]
async fn relay_look(
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    relay: State<'_, Arc<relay::Relay>>,
) -> Result<(), String> {
    let (core, relay) = (Arc::clone(&core), Arc::clone(&relay));
    blocking(move || relay.look(&app, &core)).await
}

/// Asks one of the account's machines, by its device id, to update its
/// chord-remote to the latest of its channel and start it, which stops what
/// runs there: `{ updated }` with the version put there, or `{ current }`.
#[tauri::command]
async fn relay_update(
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    relay: State<'_, Arc<relay::Relay>>,
    device: String,
) -> Result<Value, String> {
    let (core, relay) = (Arc::clone(&core), Arc::clone(&relay));
    blocking(move || relay.update_there(&app, &core, &device)).await
}

/// Opens one of the account's machines through the relay, by its device
/// id: `{ host, version, canCreateProject }`, the host it is reached as, `chord://<machine
/// id>`.
#[tauri::command]
async fn relay_open(
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    relay: State<'_, Arc<relay::Relay>>,
    remotes: State<'_, Arc<Remotes>>,
    device: String,
) -> Result<Value, String> {
    let (core, relay, remotes) = (Arc::clone(&core), Arc::clone(&relay), Arc::clone(&remotes));
    blocking(move || {
        let host = relay.host_of(&app, &core, &device)?;
        let mut opened = remotes.connect(&host)?;
        opened["host"] = Value::String(host);
        Ok(opened)
    })
    .await
}

/// Whether the account's other machines may open this desktop, whether it
/// keeps the machine awake while one is attached, whether it holds it
/// awake now, and the machines attached: `{ open, keepAwake, heldAwake,
/// attached: [{ device, sessions }] }`. Changes arrive as
/// `hosting_changed`.
#[tauri::command]
fn hosting_state(relay: State<'_, Arc<relay::Relay>>) -> Value {
    relay.hosting_state()
}

/// Lets the account's other machines open this desktop, or closes it to
/// them, ending every session they have open here.
#[tauri::command]
async fn hosting_set(
    app: AppHandle,
    core: State<'_, Arc<Core>>,
    relay: State<'_, Arc<relay::Relay>>,
    owner: String,
    open: Option<bool>,
) -> Result<(), String> {
    let (core, relay) = (Arc::clone(&core), Arc::clone(&relay));
    blocking(move || relay.set_open(&app, &core, owner, open)).await
}

/// Whether to keep the machine awake while another machine is attached.
#[tauri::command]
fn hosting_keep_awake(
    app: AppHandle,
    relay: State<'_, Arc<relay::Relay>>,
    owner: String,
    on: bool,
) -> Result<(), String> {
    relay.set_keep_awake(&app, owner, on)
}

/// Closes every session the machine `device` has open to this desktop. It
/// may open one again; shutting it out for good is removing it from the
/// account.
#[tauri::command]
fn hosting_disconnect(relay: State<'_, Arc<relay::Relay>>, device: String) -> Result<(), String> {
    relay.disconnect(&device)
}

/// Lets go of a host, leaving its sessions running there.
#[tauri::command]
async fn remote_disconnect(remotes: State<'_, Arc<Remotes>>, host: String) -> Result<(), String> {
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        remotes.disconnect(&host);
        Ok(())
    })
    .await
}

/// Tries a host whose connection was lost, or let go of, again now.
#[tauri::command]
fn remote_retry(remotes: State<'_, Arc<Remotes>>, host: String) {
    remotes.retry(&host);
}

/// Restarts the daemon on a host on the newer build the machine has: it
/// stops every session and terminal there, and the window hears the host
/// lost and back. Says why where the host is not known here or is still
/// connecting for the first time.
#[tauri::command]
fn remote_restart(remotes: State<'_, Arc<Remotes>>, host: String) -> Result<(), String> {
    remotes.restart(&host)
}

/// Asks the daemon on a connected host to step aside for the newer build
/// there, where it runs nothing. Says whether it did.
#[tauri::command]
async fn remote_retire(remotes: State<'_, Arc<Remotes>>, host: String) -> Result<bool, String> {
    let remotes = Arc::clone(&remotes);
    blocking(move || remotes.retire(&host)).await
}

/// What the latest opening of each host heard of its daemon this run, as
/// `remote_daemon` said it, for a window that starts later.
#[tauri::command]
fn remote_daemons(remotes: State<'_, Arc<Remotes>>) -> Vec<Value> {
    remotes.daemons()
}

/// Every session and terminal a connected host runs, each with what its
/// start said of it, for a window that shows what another computer
/// started there. None for a host this app is not connected to, or whose
/// daemon cannot say. With no host, only local phone starts need rows.
#[tauri::command]
async fn remote_running(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    host: Option<String>,
) -> Result<Vec<Value>, String> {
    let Some(host) = host else {
        let core = Arc::clone(&core);
        return blocking(move || {
            Ok(core
                .running()
                .into_iter()
                .filter(|entry| entry["about"]["phoneStart"] == true)
                .collect())
        })
        .await;
    };
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        let Ok(connection) = remotes.connection(&host) else {
            return Ok(Vec::new());
        };
        let listed = match connection.call("running", json!({})) {
            Ok(listed) => listed,
            Err(error) if chord_core::protocol::unknown_method(&error) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        Ok(listed
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|entry| remote::running_homeward(&host, entry))
            .collect())
    })
    .await
}

/// This app as a client of the machines it reaches: the id it keeps and
/// this computer's name, which the events of what it does there carry.
#[tauri::command]
fn remote_client() -> chord_core::caller::By {
    remote::client_by()
}

/// Where each host that is not connected stands, as `remote_state` last
/// said, for a window that starts while one is away.
#[tauri::command]
fn remote_states(remotes: State<'_, Arc<Remotes>>) -> Vec<Value> {
    remotes.states()
}

/// Shows a terminal the window never had: one on another machine kept
/// from before the app last ended or the window last loaded, or one here
/// that a machine attached to this desktop started. Its bytes go to
/// `on_output` from the start of what the machine, or this desktop's hub,
/// still keeps. Answers how it ended, `{ code, clean }`, where it ended
/// while nobody here heard, and null while it runs. Fails where no such
/// terminal runs.
#[tauri::command]
async fn pty_reattach(
    remotes: State<'_, Arc<Remotes>>,
    hub: State<'_, Arc<Hub>>,
    app: AppHandle,
    id: String,
    on_output: Channel,
) -> Result<Option<Value>, String> {
    let remotes = Arc::clone(&remotes);
    let hub = Arc::clone(&hub);
    blocking(move || {
        let (host, rest) = match route(&id) {
            Route::Remote { host, rest } => (host, rest),
            Route::Local(id) => return hub.attach_here(&id, to_channel(on_output)),
        };
        let connection = remotes.connection(&host)?;
        connection.reattach_terminal(
            &rest,
            to_channel(on_output.clone()),
            Some(remote::reset_to(app.clone(), &host, &rest, on_output)),
        )
    })
    .await
}

/// Drops this window's output channel without killing the terminal.
#[tauri::command]
fn pty_detach(remotes: State<'_, Arc<Remotes>>, hub: State<'_, Arc<Hub>>, id: String) {
    match route(&id) {
        Route::Local(id) => hub.detach_here(&id),
        Route::Remote { host, rest } => remotes.detach_terminal(&host, &rest),
    }
}

/// With no confirmation the host only lists what would stop.
#[tauri::command]
async fn remote_stop_checked(
    remotes: State<'_, Arc<Remotes>>,
    host: String,
    confirmed: Option<Value>,
) -> Result<Value, String> {
    let remotes = Arc::clone(&remotes);
    blocking(move || remotes.stop_checked(&host, confirmed)).await
}

/// Stops every session and terminal on a host.
#[tauri::command]
async fn remote_stop_sessions(
    remotes: State<'_, Arc<Remotes>>,
    host: String,
) -> Result<(), String> {
    let remotes = Arc::clone(&remotes);
    blocking(move || remotes.stop_sessions(&host)).await
}

#[tauri::command]
async fn create_project(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    path: String,
    name: String,
) -> Result<Value, String> {
    let local_name = name.clone();
    routed_homeward(
        Arc::clone(&core),
        Arc::clone(&remotes),
        route(&path),
        "create_project",
        move |path| json!({ "path": path, "name": name }),
        remote::project_homeward,
        move |core, path| core.create_project(path, &local_name),
    )
    .await
}

#[tauri::command]
async fn clone_repository(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    path: String,
    mut request: Value,
) -> Result<Value, String> {
    let core = Arc::clone(&core);
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        let (host, rest, connection) = match route(&path) {
            Route::Local(path) => (String::new(), path, None),
            Route::Remote { host, rest } => {
                let connection = remotes.connection(&host)?;
                (host, rest, Some(connection))
            }
        };
        let supported = connection.as_ref().is_none_or(|c| c.can_clone_repository());
        if request["op"] == "available" {
            let version = connection.and_then(|c| c.peer()).map(|p| p.version);
            return Ok(json!({"supported":supported,"version":version}));
        }
        if !supported {
            return Err("This machine needs a newer Chord to clone".into());
        }
        let known = request["op"] == "known";
        let open = if known {
            request["open"].take()
        } else {
            Value::Null
        };
        if known {
            request = json!({"op":"inventory"})
        }
        if !request.is_object() {
            return Err("Invalid clone request".into());
        }
        request["path"] = json!(rest);
        let jobs = matches!(request["op"].as_str(), Some("jobs" | "start" | "cancel"));
        let mut answer = match connection {
            Some(c) if matches!(request["op"].as_str(), Some("check" | "trust")) => c.call_within(
                "clone_repository",
                request,
                std::time::Duration::from_secs(180),
            )?,
            Some(c) => c.call("clone_repository", request)?,
            None => chord_core::cloning::request(&core, request)?,
        };
        if known {
            let present = serde_json::from_value(answer).map_err(|_| "Invalid repository list")?;
            return chord_core::cloning::known_projects(&core, &host, present, open);
        }
        if jobs && !host.is_empty() {
            for job in match &mut answer {
                Value::Array(rows) => rows.as_mut_slice(),
                other => std::slice::from_mut(other),
            } {
                *job = remote::homeward(&host, "clone_progress", job.take());
            }
        }
        Ok(answer)
    })
    .await
}

/// The directories under a path on a host, or under its home for an empty
/// path, each with the host on so the window can open it as it is.
#[tauri::command]
async fn remote_dirs(
    remotes: State<'_, Arc<Remotes>>,
    host: String,
    path: String,
) -> Result<Value, String> {
    let remotes = Arc::clone(&remotes);
    blocking(move || {
        let connection = remotes.connection(&host)?;
        let home = connection.call("home", Value::Null)?;
        // The path may come back the way it went out, with the host on.
        let path = match route(&path) {
            Route::Remote { rest, .. } => rest,
            Route::Local(path) => path,
        };
        let base = if path.is_empty() {
            home.as_str()
                .ok_or("the host has no home directory")?
                .to_string()
        } else {
            path
        };
        let mut dirs = connection.call("list_dirs", json!({ "path": base }))?;
        if let Some(entries) = dirs.as_array_mut() {
            for entry in entries {
                if let Some(path) = entry.get("path").and_then(Value::as_str) {
                    let qualified = with_host(&host, path);
                    entry["path"] = Value::String(qualified);
                }
            }
        }
        Ok(json!({ "path": with_host(&host, &base), "dirs": dirs }))
    })
    .await
}

/// Moves an install made under the app's earlier name over before anything
/// reads its folder, and says how it went when one was moved. A move that
/// fails leaves the app on the folder that holds its files, and is tried
/// again on the next start.
fn migrate(registry: &chord_core::adapter::Registry) -> Option<Result<(), String>> {
    let home = chord_core::api::home_directory()?;
    if !chord_core::migrate::on_start() || !chord_core::migrate::needed(&home) {
        return None;
    }
    let env = &chord_core::env::environment().vars;
    let moved = chord_core::migrate::run(registry, &home, env).map(|_| ());
    if let Err(error) = &moved {
        eprintln!("moving the earlier install over: {error}");
    }
    Some(moved)
}

/// Deletes the keys and known hosts Chord kept for reaching machines over
/// ssh, and keeps its list of them under another name. A debug build runs
/// against the developer's own home and leaves them.
fn clear_ssh() {
    let Some(home) = chord_core::api::home_directory() else {
        return;
    };
    if !chord_core::migrate::on_start() {
        return;
    }
    if let Err(error) = chord_core::ssh_leftovers::clear_desktop(&home) {
        eprintln!("clearing what was kept for ssh: {error}");
    }
}

/// The dialog that says a move of the earlier install did not go through.
fn move_failed(
    app: &tauri::AppHandle,
    error: &str,
) -> tauri_plugin_dialog::MessageDialogBuilder<tauri::Wry> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    let mut message = error.to_string();
    if let Some(first) = message.get(..1) {
        message.replace_range(..1, &first.to_uppercase());
    }
    app.dialog()
        .message(format!("{message}."))
        .title("Moving to Chord's names")
        .kind(MessageDialogKind::Warning)
}

#[tauri::command]
async fn notification_present(
    core: State<'_, Arc<Core>>,
    remotes: State<'_, Arc<Remotes>>,
    project: String,
) -> Result<Option<bool>, String> {
    // Checking a view must never open a connection. A later hello can
    // change the answer, even for the same project.
    if !core.notifications_enabled() {
        return Ok(None);
    }
    if let Route::Remote { host, .. } = route(&project) {
        if !remotes
            .live_connection(&host)
            .is_some_and(|c| c.accepts_notification_reports())
        {
            return Ok(None);
        }
    }
    let core = Arc::clone(&core);
    blocking(move || Ok(Some(core.notification_present()))).await
}

#[tauri::command]
async fn needs_notification_input(core: State<'_, Arc<Core>>) -> Result<bool, String> {
    let core = Arc::clone(&core);
    blocking(move || Ok(core.needs_notification_input())).await
}

#[tauri::command]
async fn notification_input(core: State<'_, Arc<Core>>) -> Result<(), String> {
    let core = Arc::clone(&core);
    blocking(move || {
        core.notification_input();
        Ok(())
    })
    .await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Some(answer) = launch::answer(std::env::args()) {
        // A reader that has gone is no reason to fail, as it is to println.
        let _ = std::io::Write::write_fmt(&mut std::io::stdout(), format_args!("{answer}\n"));
        return;
    }
    let context: tauri::Context = tauri::generate_context!();
    // Before anything is read, written or moved: the running copy has it.
    #[cfg(target_os = "macos")]
    if let Err(other) = only_copy::claim() {
        return only_copy::refuse(other, context);
    }
    if let Some(halt) = earlier::still_open() {
        return earlier::say(halt, None, context);
    }
    let registry =
        chord_core::adapter::Registry::with_manifests(chord_core::api::home_directory().as_deref());
    let moved = migrate(&registry);
    clear_ssh();
    if let Some(halt) = earlier::bring_window_data(&context.config().identifier) {
        return earlier::say(halt, moved, context);
    }
    let builder = tauri::Builder::default();
    // The single instance plugin has to be the first one registered. A
    // debug build goes without: it has the installed app's identifier, and
    // would hand itself over to the installed app.
    #[cfg(any(target_os = "linux", windows))]
    let builder = if cfg!(debug_assertions) {
        builder
    } else {
        builder.plugin(launch::single_instance())
    };
    // The placement probe drives the app in the background, while the user
    // goes on working in another one.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    let builder = builder.activate_ignoring_other_apps(!probe::wanted());
    builder
        .manage(launch::Launches::default())
        .manage(ending::Ending::default())
        .manage(Arc::new(page_files::Pages::default()))
        .register_asynchronous_uri_scheme_protocol(page_files::SCHEME, page_files::handle)
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(move |app| {
            frame_guard::create_main(app)?;
            // The core's events reach the window and the hub the machines
            // attached to this desktop hear it from; the window conducts.
            // The hub hears each event first, so a call the window answers
            // at once is already open there.
            let hub = Hub::new(chord_core::hub::Limits::default());
            let window: Arc<dyn Sink> = Arc::new(TauriSink(app.handle().clone()));
            let core = Arc::new(Core::with_registry(
                Arc::new(Both {
                    first: hub.clone(),
                    second: Arc::clone(&window),
                }),
                registry,
            ));
            core.keep_reviewer_keys_as_the_app();
            hub.know_core(&core);
            hub.conduct_here(remote::client_by(), Arc::new(SizesToWindow(window)));
            let served = Served::desktop(Arc::clone(&core), Arc::clone(&hub));
            if let Err(error) = core.start() {
                eprintln!("session log: {error}");
            }
            if let Err(error) = core.watch_settings() {
                eprintln!("settings: {error}");
            }
            match core.account() {
                Ok(account) => {
                    account.launch();
                    core.start_desktop_notifications();
                }
                Err(error) => eprintln!("account: {error}"),
            }
            power::install(&core);
            let local_daemon = Arc::new(LocalDaemon::default());
            if let Some(moved) = &moved {
                // The entries the move renamed run the daemon under its new
                // name, which is put in place now rather than with the
                // first project's status.
                let (handle, core, daemon) = (
                    app.handle().clone(),
                    Arc::clone(&core),
                    Arc::clone(&local_daemon),
                );
                std::thread::spawn(move || ensure_daemon_here(&handle, &core, &daemon));
                if let Err(error) = moved {
                    move_failed(app.handle(), error).show(|_| {});
                }
            }
            let relay = Arc::new(relay::Relay::new(served, keep_awake::power()));
            relay.start(app.handle(), &core);
            let watch = Arc::new(page_watch::Watch::default());
            app.manage(Arc::clone(&watch));
            power::on_sleep({
                let watch = Arc::clone(&watch);
                let relay = Arc::clone(&relay);
                move || {
                    watch.power(true);
                    relay.going_to_sleep()
                }
            });
            app.manage(Arc::clone(&relay));
            relay.account_changed(app.handle());
            #[cfg(target_os = "macos")]
            browser::stream::install(app.handle().clone(), &core);
            app.manage(core);
            app.manage(hub);
            let remotes = Remotes::new(app.handle().clone());
            power::on_wake({
                let remotes = Arc::clone(&remotes);
                move || {
                    watch.power(false);
                    relay.woke();
                    remotes.woke();
                }
            });
            app.manage(remotes);
            app.manage(local_daemon);
            app.manage(Arc::new(browser::Browser::default()));
            app.manage(Arc::new(browser_keys::Keys::default()));
            app.manage(Arc::new(leaving::Leaving::default()));
            app.manage(Arc::new(Exporting::default()));
            app.manage(Arc::new(Continuing::default()));
            menu::install(app)?;
            if let Some(webview_window) = app.get_webview_window("main") {
                chrome::inset_window_controls(&webview_window.as_ref().window());
            }
            browser_keys::install(app);
            notices::install(app.handle());
            #[cfg(all(debug_assertions, target_os = "macos"))]
            probe::maybe_run_probe(app.handle());
            let cwd = std::env::current_dir().unwrap_or_default();
            launch::request(app.handle(), launch::folders(std::env::args(), &cwd));
            welcome::at_launch(app.handle());
            Ok(())
        })
        .on_page_load(|view, load| {
            if view.label() == "main"
                && matches!(load.event(), tauri::webview::PageLoadEvent::Started)
            {
                if let Some(watch) = view.try_state::<Arc<page_watch::Watch>>() {
                    watch.navigating();
                }
                if let Some(remotes) = view.try_state::<Arc<Remotes>>() {
                    remotes.conduct_window_closed();
                }
                if let Some(core) = view.try_state::<Arc<Core>>() {
                    core.conduct_window_closed();
                }
            }
            // Before the first page's scripts run, so no frame is drawn yet.
            #[cfg(target_os = "macos")]
            frame_ipc::install();
        })
        .on_window_event(|window, event| {
            leaving::on_window_event(window, event);
            welcome::on_window_event(window, event);
            if matches!(event, tauri::WindowEvent::Destroyed) {
                if let Some(remotes) = window.try_state::<Arc<Remotes>>() {
                    remotes.screen(window.label(), None);
                }
            }
            // The main window gone holds no sessions.
            if matches!(event, tauri::WindowEvent::Destroyed) && window.label() == "main" {
                if let Some(relay) = window.app_handle().try_state::<Arc<relay::Relay>>() {
                    relay.lists.window(false);
                }
                if let Some(core) = window.app_handle().try_state::<Arc<Core>>() {
                    core.sessions_window_closed();
                    if let Ok(account) = core.account() {
                        account.window_closed();
                    }
                }
            }
            if let tauri::WindowEvent::Focused(true) = event {
                // The account's changes are read when the window comes
                // forward.
                if let Some(core) = window.app_handle().try_state::<Arc<Core>>() {
                    if let Ok(account) = core.account() {
                        account.focused();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            page_watch::page_recovery,
            page_watch::page_watch,
            page_watch::page_beat,
            setup_checks,
            manifest_harnesses,
            manifest_harness_set,
            manifest_harness_remove,
            manifest_folder,
            manifest_check,
            manifest_write,
            manifest_undo,
            welcome::welcome_continue,
            welcome::welcome_show,
            welcome::about_open,
            welcome::about_info,
            agent_harnesses,
            agent_detect,
            read_media,
            copy_file,
            keep_media,
            forget_media,
            media_gone,
            read_document_image,
            fetch_web_image,
            notes_kept,
            notes_briefing,
            run_end,
            run_state,
            review_next,
            teams_in_use,
            team_check,
            run_waive,
            run_allow_round,
            notes_forget,
            session_login,
            session_logins_capture,
            window_records_read,
            window_records_write,
            session_store_get,
            session_store_hand_over,
            session_store_update,
            goal_set,
            goal_clear,
            goal_pause,
            goal_resume,
            goal_budget,
            usage_log,
            usage_tokens,
            going_on,
            file_info,
            check_page_file,
            page_files::page_files_base,
            page_files::page_frame,
            page_files::page_anyhow,
            page_files::page_files_anyhow,
            page_files::forget_page_frame,
            page_files::forget_page_files,
            set_selection,
            project_info,
            sessions_list,
            sessions_list_many,
            session_title,
            hook_status,
            hook_status_many,
            installed_agents,
            hook_install,
            hook_uninstall,
            git_status,
            git_review_targets,
            git_files,
            git_tree,
            git_grep,
            git_diff,
            git_range_status,
            git_range_diff,
            git_content,
            file_read,
            file_write,
            path_rename,
            path_delete,
            git_watch,
            git_unwatch,
            watch_shown,
            pty_spawn,
            pty_shell,
            pty_write,
            pty_resize,
            pty_kill,
            pty_cwd,
            pty_processes,
            pty_stop_process,
            integrated_start,
            integrated_trust,
            integrated_trust_status,
            sign_in,
            sign_in_cancel,
            integrated_send,
            integrated_interrupt,
            integrated_send_now,
            integrated_withdraw,
            integrated_run,
            integrated_stop_command,
            integrated_compact,
            integrated_review,
            integrated_mcp_app,
            integrated_sign_in,
            integrated_answer,
            integrated_reply,
            integrated_configure,
            integrated_snapshot,
            integrated_history,
            history_lineage,
            settle_row,
            history_images,
            reviewer_status,
            reviewer_configure,
            reviewer_routes,
            reviewer_get,
            reviewer_set,
            reviewer_services,
            reviewer_service_add,
            reviewer_service_change,
            reviewer_service_remove,
            harness_models,
            harness_profiles,
            accounts_here,
            account_limits,
            refresh_limits,
            integrated_rewind_points,
            integrated_rewind_preview,
            integrated_rewind,
            integrated_rewind_undo,
            integrated_held,
            integrated_stop,
            notification_present,
            needs_notification_input,
            notification_input,
            settings_get,
            settings_set,
            settings_hand_over,
            styles_get,
            styles_set,
            account_overview,
            account_sign_in,
            account_sign_in_cancel,
            account_sign_out,
            account_sign_out_everywhere,
            account_delete,
            account_export,
            account_export_cancel,
            account_machines,
            account_machine_remove,
            account_machine_rename,
            account_switch,
            account_sessions_here,
            sessions_held,
            sessions_held_resume,
            session_hold,
            session_take_in,
            session_move_back,
            session_take_back,
            session_start_here_anyway,
            close_idle_child,
            stop_child,
            sessions_held_read,
            sessions_held_unread,
            sessions_held_seen,
            relay_screen,
            sessions_held_open,
            account_sessions_gone,
            account_continue_checks,
            account_continue,
            account_continue_cancel,
            account_continue_claim,
            account_continue_undo,
            account_continue_forget,
            account_moved_here,
            account_move_back,
            account_moved_back_told,
            account_stay_here,
            account_continue_waiting,
            account_choose,
            account_approve,
            account_decline,
            account_reopen,
            account_kept_remove,
            account_kept_write_back,
            account_met_dismiss,
            account_key_show,
            account_key_first_show,
            account_key_save,
            account_key_copy,
            account_key_copy_end,
            account_key_kept,
            account_join_key,
            account_pair_start,
            account_pair_cancel,
            account_reset,
            account_request_approve,
            account_request_not_me,
            account_answer_dismiss,
            qr_code,
            account_phone_start,
            account_phone_cancel,
            account_phone_add,
            account_phone_not_me,
            account_new_key_plan,
            account_new_key_make,
            plugin_sources,
            plugin_add,
            plugin_fetch,
            plugin_remove,
            plugin_check,
            plugin_update,
            plugin_enable,
            phone_opened_projects,
            plugin_projects,
            plugin_action,
            plugin_palette_pick,
            plugin_view_message,
            plugin_sent,
            plugin_told,
            plugin_sessions_told,
            plugin_start_settled,
            conduct_answer,
            conduct_asking,
            browser_answer,
            settings_answer,
            secret_give,
            secret_forget,
            secret_names,
            secret_swap,
            orchestrator_dir,
            chats_dir,
            controls_centre,
            emoji_palette,
            cursor_in_window,
            worktree_add,
            worktrees,
            worktree_remove,
            take_work,
            remote_disconnect,
            remote_retry,
            remote_restart,
            remote_retire,
            remote_daemons,
            remote_states,
            remote_running,
            remote_client,
            pty_reattach,
            pty_detach,
            remote_stop_sessions,
            remote_stop_checked,
            create_project,
            remote_dirs,
            clone_repository,
            machine_lists,
            relay_machines,
            relay_look,
            relay_open,
            relay_update,
            hosting_state,
            hosting_set,
            hosting_keep_awake,
            hosting_disconnect,
            menu::app_menu,
            menu::menu_keys,
            menu::menu_enabled,
            menu::menu_text,
            leaving::leave_unsaved,
            leaving::leave_running,
            leaving::leave_heard,
            leaving::leave_confirmed,
            notices::notice_show,
            notices::notice_clear,
            launch::take_opened,
            browser::browser_open,
            browser::browser_present,
            browser::browser_focus,
            browser::browser_close_owner,
            browser::browser_close,
            browser::browser_activate,
            browser::browser_navigate,
            browser::browser_back,
            browser::browser_forward,
            browser::browser_reload,
            browser::browser_home,
            browser::browser_place,
            browser::browser_hide,
            browser::browser_tabs,
            browser_keys::browser_keys,
            browser_page::browser_eval,
            browser_page::browser_console,
            browser_page::browser_snapshot,
            browser_page::browser_click,
            browser_page::browser_type,
            browser_page::browser_screenshot
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(launch::on_event);
}

#[cfg(test)]
mod tests {
    #[cfg(not(windows))]
    #[test]
    fn integrated_send_command_accepts_unknown_and_malformed_authors() {
        struct Silent;
        impl chord_core::events::Sink for Silent {
            fn emit(&self, _: &str, _: Value) {}
        }
        let home = chord_core::scratch::Scratch::new("command-author-lenient");
        let core = Arc::new(Core::in_home(Arc::new(Silent), home.to_path_buf()));
        let message = "00000000-0000-4000-8000-000000000001";
        let expected = core
            .integrated_send_as("missing", message, "go", &[], &[], None)
            .unwrap_err();
        let app = tauri::test::mock_builder()
            .manage(core)
            .manage(Remotes::for_test())
            .invoke_handler(tauri::generate_handler![integrated_send])
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        for sender in [
            json!({"kind":"future"}),
            json!({"kind":"plugin","name":false}),
            json!(["bad"]),
            json!(42),
            Value::Null,
        ] {
            tauri::test::assert_ipc_response(
                &webview,
                tauri::webview::InvokeRequest {
                    cmd: "integrated_send".into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: "tauri://localhost".parse().unwrap(),
                    body: tauri::ipc::InvokeBody::Json(
                        json!({"id":"missing","message":message,"text":"go","sender":sender}),
                    ),
                    headers: Default::default(),
                    invoke_key: tauri::test::INVOKE_KEY.to_string(),
                },
                Err::<Value, Value>(json!(expected)),
            );
        }
    }

    #[test]
    fn a_cancel_reaches_only_its_own_attempt() {
        let t0 = std::time::Instant::now();
        let mut attempts = super::Attempts::default();

        // Cancelled before it begins: it begins cancelled.
        attempts.cancel("a", t0);
        assert!(attempts.begin("a", "s", t0).unwrap().is_cancelled());
        attempts.end("a");

        // A cancel that comes after its run ended is not the next one's.
        let b = attempts.begin("b", "s", t0).unwrap();
        assert!(!b.is_cancelled());
        attempts.end("b");
        attempts.cancel("b", t0);
        let c = attempts.begin("c", "s", t0).unwrap();
        assert!(!c.is_cancelled());

        // While one runs, the session is not continued again, and a
        // cancel of the running attempt reaches it.
        assert!(attempts.begin("d", "s", t0).is_err());
        attempts.cancel("c", t0);
        assert!(c.is_cancelled());
        attempts.end("c");

        // A cancel held past its time is dropped.
        attempts.cancel("e", t0);
        let later = t0 + super::CANCEL_AHEAD_FOR + std::time::Duration::from_secs(1);
        assert!(!attempts.begin("e", "s", later).unwrap().is_cancelled());
    }
    use super::*;

    #[test]
    fn pty_output_stops_when_the_last_window_channel_is_gone() {
        let hub = Hub::new(Default::default());
        let mut output = to_window_and_hub(Channel::new(|_| Ok(())), hub.clone(), "pty");
        assert!(output(b"first"));
        let gone = Channel::new(|_| Err(std::io::Error::other("window gone").into()));
        let mut other = to_window_and_hub(gone, hub.clone(), "other");
        assert!(!other(b"lost"));
        hub.attach_here("pty", Box::new(|_| false)).unwrap();
        assert!(!output(b"last"));
    }

    fn text(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn projects_are_split_by_machine_keeping_their_places() {
        let routed = split_by_host(&text(&[
            "/home/ada/one",
            "chord://lab/srv/a",
            "/home/ada/two",
            "chord://box/srv/b",
            "chord://lab/srv/c",
        ]));
        assert_eq!(
            routed.here,
            vec![
                (0, PathBuf::from("/home/ada/one")),
                (2, PathBuf::from("/home/ada/two"))
            ]
        );
        assert_eq!(
            routed.elsewhere,
            vec![
                (
                    "chord://lab".to_string(),
                    vec![(1, "/srv/a".to_string()), (4, "/srv/c".to_string())]
                ),
                ("chord://box".to_string(), vec![(3, "/srv/b".to_string())]),
            ]
        );
    }

    #[test]
    fn presented_files_go_to_the_one_machine_they_are_on() {
        let (to, there) =
            one_machine(&text(&["chord://h/tmp/a.png", "chord://h/tmp/b.png"])).unwrap();
        assert!(matches!(&to, Route::Remote { host, .. } if host == "chord://h"));
        assert_eq!(there, ["/tmp/a.png", "/tmp/b.png"]);
        for mixed in [
            ["chord://h/a", "/b"],
            ["/a", "chord://h/b"],
            ["chord://h/a", "chord://i/b"],
        ] {
            assert!(one_machine(&text(&mixed)).is_err(), "{mixed:?}");
        }
    }

    #[test]
    fn remote_trust_names_both_folders_and_accepts_an_older_host() {
        let mut status = json!({"resolved": "/tree", "target": "/repo"});
        name_trust_paths("chord://h", &mut status);
        assert_eq!(status["resolved"], "chord://h/tree");
        assert_eq!(status["target"], "chord://h/repo");
        let mut old = json!({"resolved": "/tree"});
        name_trust_paths("chord://h", &mut old);
        assert_eq!(old, json!({"resolved": "chord://h/tree"}));
    }

    #[test]
    fn copies_kept_on_a_host_are_named_with_it() {
        let (to, _) = one_machine(&text(&["chord://h/tmp/a.png"])).unwrap();
        let mut kept = json!(["/home/ada/.chord/media/1/0/a.png", null]);
        name_copies(&to, &mut kept);
        assert_eq!(
            kept,
            json!(["chord://h/home/ada/.chord/media/1/0/a.png", null])
        );
        let (here, _) = one_machine(&text(&["/tmp/a.png"])).unwrap();
        let mut kept = json!(["/home/ada/a.png"]);
        name_copies(&here, &mut kept);
        assert_eq!(kept, json!(["/home/ada/a.png"]));
    }

    #[test]
    fn nothing_asked_for_is_nothing_split() {
        let routed = split_by_host(&[]);
        assert!(routed.here.is_empty() && routed.elsewhere.is_empty());
    }

    #[test]
    fn answers_go_back_to_their_places_and_a_silent_host_leaves_empty_lists() {
        let routed = split_by_host(&text(&["/a", "chord://h/x", "/b", "chord://h/y"]));
        let mut lists = vec![json!([]); 4];
        put_back(&mut lists, &routed.here, vec![json!(["a"]), json!(["b"])]);
        assert_eq!(
            lists,
            vec![json!(["a"]), json!([]), json!(["b"]), json!([])]
        );

        let (_, group) = &routed.elsewhere[0];
        put_back(&mut lists, group, vec![json!(["x"]), json!(["y"])]);
        assert_eq!(
            lists,
            vec![json!(["a"]), json!(["x"]), json!(["b"]), json!(["y"])]
        );
    }

    #[test]
    fn a_short_answer_fills_only_what_it_covers() {
        let routed = split_by_host(&text(&["chord://h/x", "chord://h/y"]));
        let mut lists = vec![json!([]); 2];
        put_back(&mut lists, &routed.elsewhere[0].1, vec![json!(["x"])]);
        assert_eq!(lists, vec![json!(["x"]), json!([])]);
    }

    fn answer_each(paths: &[PathBuf]) -> Result<Vec<Value>, String> {
        Ok(paths.iter().map(|path| json!(path.to_str())).collect())
    }

    #[test]
    fn a_batch_answers_each_project_at_its_place_from_its_own_machine() {
        let projects = text(&[
            "/a",
            "chord://lab/x",
            "/b",
            "chord://box/y",
            "chord://lab/z",
        ]);
        let answer = batched(&projects, json!(null), answer_each, |host, rests| {
            Ok(json!(rests
                .iter()
                .map(|rest| format!("{host}:{rest}"))
                .collect::<Vec<_>>()))
        })
        .unwrap();
        assert_eq!(
            answer,
            json!([
                "/a",
                "chord://lab:/x",
                "/b",
                "chord://box:/y",
                "chord://lab:/z"
            ])
        );
    }

    #[test]
    fn a_host_that_fails_leaves_the_fill_at_its_projects() {
        let projects = text(&["/a", "chord://lab/x", "chord://box/y"]);
        let answer = batched(&projects, json!([]), answer_each, |host, rests| {
            if host == "chord://lab" {
                Err("unreachable".to_string())
            } else {
                Ok(json!(rests))
            }
        })
        .unwrap();
        assert_eq!(answer, json!(["/a", [], "/y"]));
    }

    #[test]
    fn hosts_are_asked_in_parallel() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let asked = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&asked);
        let projects = text(&["chord://lab/x", "chord://box/y", "chord://far/z"]);
        let answer = batched(&projects, json!(null), answer_each, move |_, rests| {
            seen.fetch_add(1, Ordering::SeqCst);
            // Each waits for the others to have been asked, which only
            // happens when none waits for another to finish.
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while seen.load(Ordering::SeqCst) < 3 {
                if std::time::Instant::now() > until {
                    return Err("asked one after another".to_string());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Ok(json!(rests))
        })
        .unwrap();
        assert_eq!(answer, json!(["/x", "/y", "/z"]));
    }

    #[test]
    fn a_local_failure_returns_without_waiting_for_a_host() {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        let projects = text(&["/a", "chord://lab/x"]);
        let started = std::time::Instant::now();
        let answer = batched(
            &projects,
            json!(null),
            |_| Err("no home directory".to_string()),
            move |_, rests| {
                let _ = held
                    .lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(10));
                Ok(json!(rests))
            },
        );
        assert_eq!(answer, Err("no home directory".to_string()));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        drop(release);
    }

    #[test]
    fn local_work_starts_while_a_host_is_still_being_asked() {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        let projects = text(&["/a", "chord://lab/x"]);
        let answer = batched(
            &projects,
            json!(null),
            |paths| {
                // The host is held until local work has run.
                release.send(()).unwrap();
                answer_each(paths)
            },
            move |_, rests| {
                held.lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .map_err(|_| "local work never ran".to_string())?;
                Ok(json!(rests))
            },
        )
        .unwrap();
        assert_eq!(answer, json!(["/a", "/x"]));
    }
}
