//! Chord for phones.
//!
//! The app's commands sit over chord-link alone, the account, its keys and
//! the relay, and over what the phone's operating system provides, which
//! is behind the [`platform::Platform`] trait. Every command catches a
//! panic at its edge, so a fault in one answers the page with an error and
//! leaves the app running. Keys and tokens stay in Rust: no command
//! answers the page with one.
//!
//! The app's lock, [`gate::Gate`], opens the keystore and the trust store
//! when the app starts. Until it is open, every command that answers the
//! page with data refuses; only the lock's own commands answer, and the
//! one that puts the camera away. Once the stores are open the phone reads
//! what it keeps of its account: [`pairing::Pairing`] finishes a pairing
//! left unfinished, or follows the account of a paired phone.
//!
//! Every command is async, so none runs on the main thread: a call into the
//! platform's Kotlin or Swift waits on that thread.

mod account;
mod account_copy;
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod background_android;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod bounded;
pub mod conversation;
pub mod edge;
pub mod gate;
mod handover;
mod history_cache;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(any(target_os = "ios", test))]
pub mod ios_storage;
mod mail;
#[cfg(mobile)]
mod mobile;
// Only Android looks at messages beside the app.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod not_sent;
mod outgoing;
mod page_frame;
pub mod pairing;
pub mod platform;
#[cfg(debug_assertions)]
pub mod probe;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod reports;
pub mod sessions;
pub mod stage;
#[cfg(target_os = "android")]
mod stores_android;
#[cfg(any(target_os = "ios", test))]
mod uploads;
#[cfg(target_os = "ios")]
mod uploads_ios;

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use edge::{edge, Failure};
use gate::{Gate, Unlocked, View};
use pairing::Pairing;
use platform::{Camera, Platform, Scanned};
use serde::Serialize;
use tauri::{Emitter, Manager, State};
use zeroize::Zeroizing;

/// The event the page hears each change of the lock in.
pub const GATE_CHANGED: &str = "chord-gate";

/// What the commands share.
pub struct Phone {
    /// What the phone's operating system provides.
    pub platform: Arc<dyn Platform>,
    /// The app's lock.
    pub gate: Arc<Gate>,
    /// The scan under way, which the app locking puts away.
    pub scans: Arc<Scans>,
}

/// The scan under way, one at a time, and whether it was cancelled. A
/// cancel is of one scan: a later scan opens the camera again.
#[derive(Default)]
pub struct Scans {
    state: Mutex<Scanning>,
    changed: Condvar,
}

#[derive(Default)]
struct Scanning {
    /// Counts the scans.
    count: u64,
    /// The scan under way.
    open: Option<u64>,
    /// The scan under way was cancelled.
    cancelled: bool,
    /// The camera of the scan under way was asked to show.
    showing: bool,
    background: bool,
    /// A returned scan whose native cleanup still owns the camera.
    cleanup: bool,
    settling: bool,
    settled: bool,
    cancelling: bool,
}

/// How often a cancelled scan's camera is put away again until the scan
/// ends, and for how long at most.
const CANCEL_AGAIN: Duration = Duration::from_millis(200);
const CANCEL_FOR: Duration = Duration::from_secs(60);
const SETTLE_FOR: Duration = Duration::from_secs(3);

impl Scans {
    fn state(&self) -> std::sync::MutexGuard<'_, Scanning> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens a scan, unless one is under way.
    fn begin(&self) -> Option<u64> {
        let mut state = self.state();
        if state.open.is_some() || state.background {
            return None;
        }
        state.count += 1;
        *state = Scanning {
            count: state.count,
            open: Some(state.count),
            background: state.background,
            ..Scanning::default()
        };
        Some(state.count)
    }

    /// The camera of `scan` is about to show, unless it was cancelled.
    fn show(&self, scan: u64) -> bool {
        let mut state = self.state();
        if state.open != Some(scan) || state.cancelled {
            return false;
        }
        state.showing = true;
        true
    }

    /// Ends `scan`, answering whether it was cancelled.
    fn end(&self, scan: u64) -> bool {
        let mut state = self.state();
        let cancelled = state.open != Some(scan) || state.cancelled;
        if state.open == Some(scan) {
            state.open = None;
        }
        self.changed.notify_all();
        cancelled
    }

    /// Whether a scan is under way.
    fn is_open(&self) -> bool {
        self.state().open.is_some()
    }
}

/// Runs a command's body once the app is open, at the edge. Whether it is
/// open is asked of the phone off the main thread, which answers it.
async fn guarded<T>(
    phone: &Phone,
    command: &'static str,
    body: impl FnOnce() -> Result<T, Failure>,
) -> Result<T, Failure> {
    let generation = require_open(phone, command).await?;
    let result = edge(command, body);
    answer(phone, command, generation, result).await
}

/// Data admitted in an earlier lock generation never reaches the page.
/// A completed effect is acknowledged without returning its private result.
async fn answer<T>(
    phone: &Phone,
    command: &'static str,
    generation: u64,
    result: Result<T, Failure>,
) -> Result<T, Failure> {
    let gate = phone.gate.clone();
    let open = blocking(command, move || {
        Ok(gate.require_open().is_ok() && gate.generation() == generation)
    })
    .await?;
    if open {
        return result;
    }
    let mut failure = Failure::new(
        "The command answered after Chord locked. Open it again to see what happened.",
    );
    failure.completed = result.is_ok();
    if let Err(error) = result {
        failure.unsure = error.unsure;
        failure.refused = error.refused;
        let safe = matches!(
            error.message.as_str(),
            conversation::AWAY
                | conversation::NOT_RUNNING
                | conversation::ANOTHER_RUN
                | "That session is no longer on the machine."
                | "that message was sent already"
        ) || error
            .message
            .strip_prefix("message ")
            .and_then(|text| text.strip_suffix(" was sent already"))
            .is_some_and(|id| {
                id.len() == 36
                    && id
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
            });
        if safe {
            failure.message = error.message;
        }
    }
    Err(failure)
}

async fn guarded_blocking<T: Send + 'static>(
    phone: &Phone,
    command: &'static str,
    body: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    let generation = require_open(phone, command).await?;
    let result = blocking(command, body).await;
    answer(phone, command, generation, result).await
}

/// Refuses unless the app is open, asked off the main thread.
async fn require_open(phone: &Phone, command: &'static str) -> Result<u64, Failure> {
    let gate = phone.gate.clone();
    blocking(command, move || {
        gate.require_open()?;
        Ok(gate.generation())
    })
    .await
}

/// Runs a body that blocks, as the prompt does, off the main thread.
async fn blocking<T: Send + 'static>(
    command: &'static str,
    body: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    tauri::async_runtime::spawn_blocking(move || edge(command, body))
        .await
        .unwrap_or_else(|_| Err(Failure::new("Something went wrong in Chord. Try again.")))
}

/// Where the app's lock stands.
#[tauri::command]
async fn gate(phone: State<'_, Phone>) -> Result<View, Failure> {
    edge("gate", || Ok(phone.gate.view()))
}

/// Shows the prompt, and opens the app when it is passed.
#[tauri::command]
async fn unlock(phone: State<'_, Phone>) -> Result<Unlocked, Failure> {
    let gate = phone.gate.clone();
    blocking("unlock", move || Ok(gate.unlock())).await
}

/// Opens the settings where a screen lock is set.
#[tauri::command]
async fn open_lock_settings(phone: State<'_, Phone>) -> Result<(), Failure> {
    let gate = phone.gate.clone();
    blocking("open_lock_settings", move || gate.open_lock_settings()).await
}

/// The account service this build talks to.
#[tauri::command]
async fn stage(phone: State<'_, Phone>) -> Result<stage::Stage, Failure> {
    guarded(&phone, "stage", || Ok(stage::configured())).await
}

/// The sessions list as it stands. The list comes again in
/// [`sessions::SESSIONS_CHANGED`] each time it changes.
#[tauri::command]
async fn sessions(
    phone: State<'_, Phone>,
    sessions: State<'_, sessions::Sessions>,
) -> Result<sessions::List, Failure> {
    guarded(&phone, "sessions", || Ok(sessions.list())).await
}

/// Tries every machine of the account again now, on a thread that may
/// wait.
#[tauri::command]
async fn sessions_try_now(app: tauri::AppHandle, phone: State<'_, Phone>) -> Result<(), Failure> {
    guarded_blocking(&phone, "sessions_try_now", move || {
        app.state::<sessions::Sessions>().try_now();
        Ok(())
    })
    .await
}

#[derive(serde::Deserialize)]
struct DrawTiming {
    drawn: u32,
    cache: Option<u32>,
    follow: Option<u32>,
    snapshot: Option<u32>,
    history: Option<u32>,
}

#[tauri::command]
async fn conversation_drawn(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
    timing: DrawTiming,
) -> Result<(), Failure> {
    guarded_blocking(&phone, "conversation_drawn", move || {
        app.state::<Pairing>().in_account(account, || {
            app.state::<sessions::Sessions>().record(
                chord_link::relay::journal::Event::ConversationDrawn {
                    drawn: timing.drawn,
                    cache: timing.cache,
                    follow: timing.follow,
                    snapshot: timing.snapshot,
                    history: timing.history,
                },
            );
            Ok(())
        })
    })
    .await
}

#[tauri::command]
async fn history_state(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
    read: chord_link::relay::journal::HistoryRead,
    start: chord_link::relay::journal::HistoryStart,
) -> Result<(), Failure> {
    guarded_blocking(&phone, "history_state", move || {
        app.state::<Pairing>().in_account(account, || {
            app.state::<sessions::Sessions>()
                .record(chord_link::relay::journal::Event::History(read, start));
            Ok(())
        })
    })
    .await
}

/// The history last read, sealed under the outgoing words' independent key.
#[tauri::command]
async fn history_cache(
    account: u64,
    phone: State<'_, Phone>,
    machine: String,
    token: String,
    history: Option<serde_json::Value>,
    picture: Option<history_cache::Picture>,
) -> Result<Option<serde_json::Value>, Failure> {
    let cache = phone.gate.history(account)?;
    if let Some(picture) = picture {
        return guarded_blocking(&phone, "history_cache", move || {
            Ok(cache.picture(machine, token, picture))
        })
        .await;
    }
    if let Some(history) = history {
        cache.save(machine, token, history);
        return Ok(None);
    }
    guarded_blocking(&phone, "history_cache", move || {
        Ok(cache.read(machine, token))
    })
    .await
}

/// Reads sealed outgoing words while unlocked, or saves edits across locking.
#[tauri::command]
async fn outgoing(
    account: u64,
    phone: State<'_, Phone>,
    words: Option<String>,
    sessions: State<'_, sessions::Sessions>,
) -> Result<Option<String>, Failure> {
    let words = words.map(Zeroizing::new);
    if let Some(words) = words.as_ref() {
        let gate = Arc::clone(&phone.gate);
        let mail = Arc::clone(&sessions.mail);
        let words = words.clone();
        return blocking("outgoing", move || {
            let keep = || gate.keep_outbox(account, &words);
            mail.saves(keep, |()| outgoing::metadata(&words))?;
            Ok(None)
        })
        .await;
    }
    guarded(&phone, "outgoing", || {
        let read = || phone.gate.outbox(account);
        let saved = |words: &Option<String>| words.as_deref().and_then(outgoing::metadata);
        let words = sessions.mail.saves(read, saved)?;
        if let Some(saved) = words.as_ref().and_then(|words| outgoing::metadata(words)) {
            if let Some(boxes) = saved["boxes"].as_array() {
                for entry in boxes {
                    if let (Some(machine), Some(token)) =
                        (entry["machine"].as_str(), entry["token"].as_str())
                    {
                        sessions.watch().remember(machine, token);
                    }
                }
            }
        }
        Ok(words)
    })
    .await
}

/// Asks of the messages left in the account for a computer.
#[tauri::command]
async fn mail(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
    ask: mail::Ask,
) -> Result<serde_json::Value, Failure> {
    let while_locked = ask.while_locked();
    let answer = move || {
        let mail = Arc::clone(&app.state::<sessions::Sessions>().mail);
        mail.answer(&app.state::<Pairing>(), account, ask, mail::now_millis())
    };
    if while_locked {
        return blocking("mail", answer).await;
    }
    guarded_blocking(&phone, "mail", answer).await
}

/// Follows the conversation of `token` on `machine`. Answers the number of
/// the last item told, after which the conversation's items come in
/// [`sessions::watch::CONVERSATION_CHANGED`].
#[tauri::command]
async fn conversation_follow(
    app: tauri::AppHandle,
    account: u64,
    phone: State<'_, Phone>,
    machine: String,
    token: String,
) -> Result<serde_json::Value, Failure> {
    guarded_blocking(&phone, "conversation_follow", move || {
        let sessions = app.state::<sessions::Sessions>();
        let (host, n) = app.state::<Pairing>().in_account(account, || {
            let host = sessions.machine(&machine);
            let run = host
                .as_ref()
                .and_then(|open| open.rows())
                .and_then(|rows| rows.into_iter().find(|row| row.token == token))
                .and_then(|row| row.run);
            Ok((host, sessions.watch().follow(&machine, &token, run)))
        })?;
        let events = host.is_some_and(|host| host.presentation_events());
        Ok(serde_json::json!({"n":n,"presentationEvents":events}))
    })
    .await
}

/// A later follow takes precedence over a delayed leave, even while locked.
#[tauri::command]
async fn conversation_unfollow(
    app: tauri::AppHandle,
    account: u64,
    machine: String,
    token: String,
) -> Result<(), Failure> {
    blocking("conversation_unfollow", move || {
        let sessions = app.state::<sessions::Sessions>();
        let host = app.state::<Pairing>().in_account(account, || {
            sessions.presence.leave(&machine, &token);
            sessions.watch().unfollow(&machine, &token);
            Ok(sessions.machine(&machine))
        })?;
        if let Some(host) = host {
            let watch = sessions.watch().clone();
            tauri::async_runtime::spawn_blocking(move || {
                host.follow_presentations(&watch, &machine, &token, None);
            });
        }
        Ok(())
    })
    .await
}

/// The items of the followed conversation after `n`, or none where they
/// are no longer kept and the conversation is to be read again.
#[tauri::command]
async fn conversation_since(
    pairing: State<'_, Pairing>,
    account: u64,
    phone: State<'_, Phone>,
    sessions: State<'_, sessions::Sessions>,
    n: u64,
) -> Result<Option<Vec<sessions::watch::Item>>, Failure> {
    guarded(&phone, "conversation_since", || {
        pairing.in_account(account, || Ok(sessions.watch().since(n)))
    })
    .await
}

/// Asks `machine` `method` of the conversation of `token` there, with what
/// is the page's own to give of `params`, on a thread that may wait.
#[tauri::command]
async fn conversation_call(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
    machine: String,
    token: String,
    method: String,
    params: serde_json::Value,
) -> Result<serde_json::Value, Failure> {
    if method == "conversation_shown" {
        return guarded(&phone, "conversation_call", || {
            app.state::<Pairing>().in_account(account, || {
                let sessions = app.state::<sessions::Sessions>();
                // The user may look at a conversation that nothing follows,
                // as while its computer is away.
                let front = params["front"] == true;
                if !front && sessions.watch().following(&machine, &token).is_none() {
                    return Err(Failure::new(conversation::NOT_OPEN));
                }
                sessions
                    .presence
                    .show(&machine, &token, sessions.machine(&machine), &params);
                Ok(serde_json::Value::Null)
            })
        })
        .await;
    }
    guarded_blocking(&phone, "conversation_call", move || {
        if method == "phone_presented_file" {
            return app.state::<Pairing>().media_operation(account, || {
                let sessions = app.state::<sessions::Sessions>();
                let open = sessions.machine(&machine);
                conversation::call(
                    sessions.watch(),
                    open.as_deref(),
                    conversation::Of {
                        device: &machine,
                        token: &token,
                    },
                    &method,
                    &params,
                )
            });
        }
        app.state::<Pairing>()
            .conversation_operation(account, |account| {
                if matches!(
                    method.as_str(),
                    "phone_projects" | "phone_start" | "phone_project"
                ) {
                    let host = app
                        .state::<sessions::Sessions>()
                        .machine(&machine)
                        .ok_or_else(|| Failure::new(conversation::AWAY))?;
                    let (opening, _) = host
                        .told()
                        .ok_or_else(|| Failure::new(conversation::AWAY))?;
                    let folders =
                        matches!(params["op"].as_str(), Some("folders" | "folder" | "open"));
                    if !host.starts()
                        || (method == "phone_project"
                            && (!host.makes_projects() || (folders && !host.opens_folders())))
                    {
                        return Err(Failure::new("Update Chord on this computer first."));
                    }
                    return host.call_for_phone(opening, &method, params);
                }
                let params =
                    conversation::by_the_accounts_clock(params, account.client.clock_correction());
                let sessions = app.state::<sessions::Sessions>();
                let of = conversation::Of {
                    device: &machine,
                    token: &token,
                };
                if [
                    "integrated_send",
                    "sessions_held_resume",
                    "integrated_snapshot",
                    "integrated_history",
                    "integrated_taken",
                ]
                .contains(&method.as_str())
                {
                    let list = sessions.list();
                    if list.in_account {
                        conversation::admit_listed(
                            sessions.watch(),
                            of,
                            list.sessions
                                .iter()
                                .map(|row| (row.machine.as_str(), row.token.as_str())),
                        );
                    }
                }
                let open = sessions.machine(&machine);
                conversation::call(sessions.watch(), open.as_deref(), of, &method, &params)
            })
    })
    .await
}

/// Acts on one session in the list, once the app is unlocked.
#[tauri::command]
async fn session_action(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
    machine: String,
    token: String,
    method: String,
    params: serde_json::Value,
) -> Result<serde_json::Value, Failure> {
    guarded_blocking(&phone, "session_action", move || {
        app.state::<Pairing>().conversation_operation(account, |_| {
            let sessions = app.state::<sessions::Sessions>();
            let open = sessions.machine(&machine);
            conversation::listed_call(
                open.as_deref(),
                conversation::Of {
                    device: &machine,
                    token: &token,
                },
                &method,
                &params,
            )
        })
    })
    .await
}

/// Hands the page each item of the followed conversation while the app is
/// open. One told while it is locked is kept, for the page to ask for once
/// it opens.
fn conversation_emitter(app: tauri::AppHandle) -> sessions::watch::EmitItem {
    let gate = app.state::<Phone>().gate.clone();
    items_while_open(
        gate,
        Arc::new(move |item| {
            let _ = app.emit(sessions::watch::CONVERSATION_CHANGED, item);
        }),
    )
}

/// Hands `emit` each item while the app is open, and drops it otherwise.
fn items_while_open(gate: Arc<Gate>, emit: sessions::watch::EmitItem) -> sessions::watch::EmitItem {
    Arc::new(move |item| {
        if gate.is_open() {
            emit(item);
        }
    })
}

/// What hands the page each new sessions list, for
/// [`sessions::Sessions::follow`] once the phone is in an account.
pub fn sessions_emitter(app: tauri::AppHandle) -> sessions::follow::Emit {
    let gate = app.state::<Phone>().gate.clone();
    while_open(
        gate,
        Arc::new(move |list| {
            let _ = app.emit(sessions::SESSIONS_CHANGED, list);
        }),
    )
}

/// Hands `emit` each list while the app is open, and drops it otherwise:
/// the page asks for the list each time the app opens.
fn while_open(gate: Arc<Gate>, emit: sessions::follow::Emit) -> sessions::follow::Emit {
    Arc::new(move |list| {
        if gate.is_open() {
            emit(list);
        }
    })
}

/// Where the pairing stands. It comes again in [`pairing::PAIRING_CHANGED`]
/// each time it changes.
#[tauri::command]
async fn pairing(
    phone: State<'_, Phone>,
    pairing: State<'_, Pairing>,
) -> Result<pairing::Seen, Failure> {
    guarded(&phone, "pairing", || Ok(pairing.seen())).await
}

/// Looks up and joins the code the person typed.
#[tauri::command]
async fn pair_code(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    code: String,
) -> Result<pairing::Seen, Failure> {
    let code = Zeroizing::new(code);
    guarded_blocking(&phone, "pair_code", move || {
        let pairing = app.state::<Pairing>();
        pairing
            .enter(&code, pairing::Source::Typed)
            .map(|_| pairing.seen())
    })
    .await
}

/// How a scan ended, for the page. What the camera read never reaches it:
/// a code is looked up and joined here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "ended", rename_all = "kebab-case")]
pub enum ScanEnd {
    /// The code was joined; the pairing now stands at `view`.
    Joined {
        view: pairing::Seen,
    },
    Cancelled,
    /// The person at the phone did not let the app use the camera.
    Refused,
    /// The phone has no camera.
    NoCamera,
    /// The phone has no Google services, which the scanner needs.
    NoServices,
}

/// Asks for the camera when it is not allowed yet, scans a pairing code,
/// and looks up and joins it.
#[tauri::command]
async fn pair_scan(app: tauri::AppHandle, phone: State<'_, Phone>) -> Result<ScanEnd, Failure> {
    guarded_blocking(&phone, "pair_scan", move || {
        let phone = app.state::<Phone>();
        scan(&phone, &app.state::<Pairing>())
    })
    .await
}

/// Scans with the phone's camera and enters what it read, as `pair_scan`
/// does. A scan is one at a time, and the app locking puts the camera away.
fn scan(phone: &Phone, pairing: &Pairing) -> Result<ScanEnd, Failure> {
    retry_camera_cleanup(phone.platform.clone(), phone.scans.clone())?;
    match phone.platform.camera() {
        Camera::Ready => {}
        Camera::Missing => return Ok(ScanEnd::NoCamera),
        Camera::NoServices => return Ok(ScanEnd::NoServices),
    }
    let Some(scan) = phone.scans.begin() else {
        return Err(Failure::new("The camera is already open."));
    };
    let allowed = phone.platform.allow_camera();
    // The person may have left Scan, or the app locked, while the system
    // asked for the camera.
    let scanned = match allowed {
        Ok(true) if phone.gate.require_open().is_ok() && phone.scans.show(scan) => {
            phone.platform.scan()
        }
        Ok(_) => Ok(Scanned::Cancelled),
        Err(ref error) => Err(error.clone()),
    };
    if phone.scans.state().showing {
        if let Err(error) = settle_camera(phone.platform.clone(), phone.scans.clone(), scan) {
            let mut state = phone.scans.state();
            state.cleanup = true;
            state.cancelled = true;
            phone.scans.changed.notify_all();
            drop(state);
            put_the_camera_away(phone.platform.clone(), phone.scans.clone());
            return Err(error);
        }
    }
    let cancelled = phone.scans.end(scan);
    if matches!(allowed, Ok(false)) && !cancelled {
        return Ok(ScanEnd::Refused);
    }
    match scanned {
        // A code the camera saw after the scan was cancelled is dropped.
        Ok(Scanned::Read(_)) if cancelled => Ok(ScanEnd::Cancelled),
        Ok(Scanned::Read(text)) => {
            // The app may have locked while the camera was up.
            phone.gate.require_open()?;
            pairing
                .enter(&text, pairing::Source::Scanned)
                .map(|_| ScanEnd::Joined {
                    view: pairing.seen(),
                })
        }
        Ok(Scanned::Cancelled) => Ok(ScanEnd::Cancelled),
        Err(error) => {
            eprintln!("chord-phone: the camera did not scan: {error}");
            Err(Failure::new(
                "The camera did not open. Type the code instead.",
            ))
        }
    }
}

/// Waits a bounded time for the native barrier. One worker owns a barrier
/// even when it never answers; retries wait on that worker rather than
/// creating more callbacks that could outlive a later scan. A worker that
/// was already under way and fails says nothing of the camera now, so the
/// barrier is then asked once more.
fn settle_camera(platform: Arc<dyn Platform>, scans: Arc<Scans>, scan: u64) -> Result<(), Failure> {
    let since = Instant::now();
    let mut state = scans.state();
    loop {
        if state.open != Some(scan) || state.settled {
            return Ok(());
        }
        let joined = state.settling;
        if !joined {
            state.settling = true;
            let (platform, owner) = (platform.clone(), scans.clone());
            std::thread::spawn(move || {
                let settled = platform.settle_scan().is_ok();
                let mut state = owner.state();
                if state.open == Some(scan) {
                    state.settling = false;
                    state.settled = settled;
                }
                owner.changed.notify_all();
            });
        }
        state = scans
            .changed
            .wait_timeout_while(state, SETTLE_FOR.saturating_sub(since.elapsed()), |state| {
                state.open == Some(scan) && state.settling
            })
            .unwrap_or_else(PoisonError::into_inner)
            .0;
        let failed = state.open == Some(scan) && !state.settled;
        if failed && (!joined || state.settling) {
            return Err(Failure::new(
                "The camera is still closing. Try Scan again or type the code.",
            ));
        }
    }
}

/// Releases only cleanup whose native barrier confirmed it cannot bind.
fn retry_camera_cleanup(platform: Arc<dyn Platform>, scans: Arc<Scans>) -> Result<(), Failure> {
    let pending = {
        let state = scans.state();
        state.open.filter(|_| state.cleanup)
    };
    if let Some(scan) = pending {
        settle_camera(platform, scans.clone(), scan)?;
        scans.end(scan);
    }
    Ok(())
}

/// Puts the camera away. It answers nothing, so it answers while the app
/// is locked too.
#[tauri::command]
async fn pair_scan_cancel(phone: State<'_, Phone>) -> Result<(), Failure> {
    let (platform, scans) = (phone.platform.clone(), phone.scans.clone());
    blocking("pair_scan_cancel", move || {
        put_the_camera_away(platform, scans);
        Ok(())
    })
    .await
}

/// Cancels the scan under way. Its camera may not be up yet, and the
/// platform loses a cancel that comes before, so it is put away again on
/// a thread of its own until the scan ends. A scan still asking for the
/// camera ends without showing it.
fn put_the_camera_away(platform: Arc<dyn Platform>, scans: Arc<Scans>) {
    let scan = {
        let mut state = scans.state();
        match state.open {
            Some(scan) => {
                state.cancelled = true;
                if state.cancelling {
                    return;
                }
                state.cancelling = true;
                scan
            }
            _ => return,
        }
    };
    std::thread::spawn(move || {
        let since = Instant::now();
        let mut state = scans.state();
        while state.open == Some(scan) && since.elapsed() < CANCEL_FOR {
            if state.showing {
                let cleanup = state.cleanup;
                drop(state);
                platform.cancel_scan();
                if cleanup {
                    let _ = retry_camera_cleanup(platform.clone(), scans.clone());
                }
                state = scans.state();
            }
            state = scans
                .changed
                .wait_timeout_while(state, CANCEL_AGAIN, |state| state.open == Some(scan))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if state.open == Some(scan) {
            state.cancelling = false;
        }
    });
}

/// What the app's lock tells as it changes: the page hears it in
/// [`GATE_CHANGED`], and a scan under way is put away once the app is not
/// open.
fn gate_told(
    platform: Arc<dyn Platform>,
    scans: Arc<Scans>,
    emit: impl Fn(View) + Send + Sync + 'static,
) -> gate::Told {
    Arc::new(move |view| {
        if view.state != gate::State::Open && scans.is_open() {
            put_the_camera_away(platform.clone(), scans.clone());
        }
        emit(view);
    })
}

#[tauri::command]
async fn pair_confirm(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    number: u64,
    added: bool,
) -> Result<pairing::Seen, Failure> {
    guarded_blocking(&phone, "pair_confirm", move || {
        let pairing = app.state::<Pairing>();
        pairing.confirm(number, added)?;
        Ok(pairing.seen())
    })
    .await
}

/// Ends a pairing before the desktop's Add.
#[tauri::command]
async fn pair_cancel(
    phone: State<'_, Phone>,
    pairing: State<'_, Pairing>,
) -> Result<pairing::Seen, Failure> {
    guarded(&phone, "pair_cancel", || {
        pairing.cancel().map(|_| pairing.seen())
    })
    .await
}

/// Tries again what the phone is stuck on, on a thread that may wait.
#[tauri::command]
async fn pair_retry(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
) -> Result<pairing::Seen, Failure> {
    guarded_blocking(&phone, "pair_retry", move || {
        let pairing = app.state::<Pairing>();
        pairing.retry().map(|_| pairing.seen())
    })
    .await
}

/// Deletes a damaged record and everything the phone keeps with it, once
/// the page has said what that does.
#[tauri::command]
async fn pair_reset(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
) -> Result<pairing::Seen, Failure> {
    guarded_blocking(&phone, "pair_reset", move || {
        let pairing = app.state::<Pairing>();
        pairing.reset().map(|_| pairing.seen())
    })
    .await
}

/// The account's supported look and theme records, without user CSS.
#[tauri::command]
async fn account_appearance(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
) -> Result<serde_json::Value, Failure> {
    guarded_blocking(&phone, "account_appearance", move || {
        app.state::<Pairing>().appearance(account)
    })
    .await
}

/// The one-time hints: which were shown on any device, and their switch.
/// A change stands on the phone at once and goes to the account after.
#[tauri::command]
async fn account_hints(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
    change: Option<chord_link::account_hints::Change>,
) -> Result<serde_json::Value, Failure> {
    guarded_blocking(&phone, "account_hints", move || {
        let changed = change.is_some();
        let hints = app.state::<Pairing>().hints(account, change)?;
        if changed {
            tauri::async_runtime::spawn_blocking(move || {
                app.state::<Pairing>().send_hints(account);
            });
        }
        Ok(hints)
    })
    .await
}

#[tauri::command]
async fn phone_notifications(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
    save: Option<chord_link::account_inbox::Choices>,
    event: Option<String>,
) -> Result<serde_json::Value, Failure> {
    guarded_blocking(&phone, "phone_notifications", move || {
        #[cfg(target_os = "ios")]
        let changed = save.is_some();
        let result = app.state::<Pairing>().notifications(
            account,
            save,
            event,
            app.state::<sessions::Sessions>().list(),
        );
        #[cfg(target_os = "ios")]
        if changed {
            if let Some(on) = result
                .as_ref()
                .ok()
                .and_then(|saved| saved["choices"]["on"].as_bool())
            {
                ios::notices::changed(&app, Some((account, on)));
            }
        }
        result
    })
    .await
}

/// The account's display profile and devices.
#[tauri::command]
async fn account_settings(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
) -> Result<serde_json::Value, Failure> {
    let gate = Arc::clone(&phone.gate);
    guarded_blocking(&phone, "account_settings", move || {
        let fresh = app
            .state::<Pairing>()
            .settings_with_projects(account, app.state::<sessions::Sessions>().list().sessions)?;
        let kept = gate.kept_settings(account).ok().flatten();
        let http = chord_link::account_signin::http::Ureq::new();
        let settings = account_copy::merged(&http, fresh, kept);
        // A copy that cannot be kept still shows now.
        let _ = gate.keep_settings(account, &settings);
        Ok(settings)
    })
    .await
}

/// What Settings showed last, read without the account service.
#[tauri::command]
async fn account_settings_kept(
    phone: State<'_, Phone>,
    account: u64,
) -> Result<Option<serde_json::Value>, Failure> {
    let gate = Arc::clone(&phone.gate);
    guarded_blocking(&phone, "account_settings_kept", move || {
        gate.kept_settings(account)
    })
    .await
}

/// The phone's encrypted name on the account.
#[tauri::command]
async fn account_rename(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
    name: String,
) -> Result<(), Failure> {
    guarded_blocking(&phone, "account_rename", move || {
        app.state::<Pairing>().rename(account, &name)
    })
    .await
}

/// Removes this phone and uses the pairing state's acknowledged wipe.
#[tauri::command]
async fn account_sign_out(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    account: u64,
) -> Result<(), Failure> {
    guarded_blocking(&phone, "account_sign_out", move || {
        app.state::<Pairing>().sign_out(account).map(|_| ())
    })
    .await
}

/// Follows the account of the paired phone with the sessions list, telling
/// the page each list while the app is open.
struct ListFollower(tauri::AppHandle);

impl pairing::Follower for ListFollower {
    fn clear_record(&self) -> bool {
        self.0.state::<sessions::Sessions>().clear_record()
    }

    fn prepare(&self, generation: u64, account: &chord_link::account_crypto::wire::Id) {
        if let Ok(folder) = self.0.state::<Phone>().platform.no_backup_folder() {
            self.0.state::<sessions::Sessions>().record_in(&folder);
        }
        let gate = &self.0.state::<Phone>().gate;
        if gate.bind_outgoing(generation, *account).is_ok() {
            if let Ok(cache) = gate.bound_history(generation) {
                self.0.state::<sessions::Sessions>().remember_in(cache);
            }
        }
    }

    fn follow(
        &self,
        client: chord_link::account_signin::Client,
        label: String,
        gone: pairing::Gone,
    ) {
        let folder = client.store().folder().to_path_buf();
        let emit = sessions_emitter(self.0.clone());
        let app = self.0.clone();
        let account = app.state::<Pairing>().seen().account;
        #[cfg(target_os = "ios")]
        if let Some(generation) = account {
            ios::notices::follow(&app, generation);
        }
        let changed = Arc::new(move || {
            if app.state::<Phone>().gate.is_open()
                && app.state::<Pairing>().seen().account == account
            {
                let _ = app.emit("chord-appearance", account);
            }
        });
        self.0
            .state::<sessions::Sessions>()
            .follow(client, &folder, label, emit, gone, changed);
    }

    fn pause(&self) -> bool {
        #[cfg(target_os = "ios")]
        ios::notices::changed(&self.0, None);
        let stopped = self.0.state::<sessions::Sessions>().stop();
        sessions_emitter(self.0.clone())(&sessions::List::signed_out());
        stopped
    }

    fn stop(&self) -> bool {
        let stopped = self.pause();
        self.0.state::<Phone>().gate.clear_outgoing().is_ok() && stopped
    }
}

/// Hands `told` each view of the pairing while the app is open, and drops
/// it otherwise: the page asks for the pairing each time the app opens.
fn pairing_while_open(gate: Arc<Gate>, told: pairing::Told) -> pairing::Told {
    Arc::new(move |view| {
        if gate.is_open() {
            told(view);
        }
    })
}

#[cfg(target_os = "ios")]
fn data_folder(_app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    ios_storage::no_backup_folder().ok()
}

#[cfg(not(target_os = "ios"))]
fn data_folder(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok()
}

/// How the phone reaches the account service this build talks to, keeping
/// what it keeps in the app's folder: none when the build talks to none,
/// or the stores did not open.
fn account(app: &tauri::AppHandle, platform: &dyn Platform) -> Option<pairing::Account> {
    account::open(
        &data_folder(app)?,
        platform.keychain().ok()?,
        Arc::new(chord_link::account_signin::http::Ureq::new()),
    )
}

/// Closes the connections a while after the app goes into the background,
/// as the Activity pauses, and follows again as it resumes. On an iPhone
/// these events come unpaired, since the prompt suspends the window and
/// nothing resumes it, so there the platform's own reports are followed.
fn follow_the_foreground(window: &tauri::Window, event: &tauri::WindowEvent) {
    #[cfg(target_os = "android")]
    match event {
        tauri::WindowEvent::Suspended => window.state::<sessions::Sessions>().background(),
        tauri::WindowEvent::Resumed => window.state::<sessions::Sessions>().foreground(),
        _ => {}
    }
    #[cfg(not(target_os = "android"))]
    let _ = (window, event);
}

/// Finds the probe key again, or wraps and keeps one.
#[cfg(debug_assertions)]
#[tauri::command]
async fn probe_key(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
) -> Result<probe::KeyProbe, Failure> {
    guarded(&phone, "probe_key", || {
        let folder = data_folder(&app).ok_or_else(|| Failure::new("No app folder."))?;
        probe::key(phone.platform.as_ref(), &folder.join("probe"))
            .map_err(|error| Failure::new(format!("{error:?}")))
    })
    .await
}

/// Makes a TLS connection checked against the trust store: `Ok` when it
/// verified, the reason when it did not.
#[cfg(debug_assertions)]
#[tauri::command]
async fn probe_tls(
    phone: State<'_, Phone>,
    host: String,
    port: u16,
) -> Result<Result<(), String>, Failure> {
    guarded_blocking(&phone, "probe_tls", move || {
        #[cfg(target_os = "android")]
        return Ok(probe::tls(&host, port));
        #[cfg(not(target_os = "android"))]
        {
            let _ = (host, port);
            Ok(Err("no trust store here".to_string()))
        }
    })
    .await
}

/// Hands each network to `moved` in turn on a thread of its own, so a slow
/// `moved` holds back no report of the phone locking.
fn on_its_own_thread(moved: impl Fn(platform::Network) + Send + 'static) -> gate::Moved {
    let (send, networks) = std::sync::mpsc::channel();
    std::thread::spawn(move || networks.into_iter().for_each(moved));
    Arc::new(move |network| {
        let _ = send.send(network);
    })
}

/// What the phone's system provides this build.
fn platform(_app: &tauri::AppHandle) -> Arc<dyn Platform> {
    #[cfg(target_os = "android")]
    if let Some(android) = android::Android::new(_app) {
        return Arc::new(android);
    }
    #[cfg(target_os = "ios")]
    if let Some(iphone) = ios::Iphone::new(_app) {
        return Arc::new(iphone);
    }
    Arc::new(platform::Unprovided)
}

/// Has the page enter the pairing code the app was launched with, if any.
#[cfg(debug_assertions)]
fn enter_probe_code(app: &tauri::AppHandle) {
    let script = probe::code_script(std::env::var(probe::CODE).ok());
    if let (Some(script), Some(page)) = (script, app.get_webview_window("main")) {
        let _ = page.eval(script);
    }
}

/// The commands the page may call. A debug build has the probes besides.
fn commands() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    #[cfg(debug_assertions)]
    return tauri::generate_handler![
        gate,
        unlock,
        open_lock_settings,
        stage,
        sessions,
        sessions_try_now,
        conversation_drawn,
        history_state,
        outgoing,
        mail,
        history_cache,
        conversation_follow,
        conversation_unfollow,
        conversation_since,
        conversation_call,
        session_action,
        pairing,
        pair_code,
        pair_scan,
        pair_scan_cancel,
        pair_cancel,
        pair_confirm,
        pair_retry,
        pair_reset,
        account_appearance,
        account_hints,
        account_settings,
        account_settings_kept,
        phone_notifications,
        account_rename,
        account_sign_out,
        probe_key,
        probe_tls
    ];
    #[cfg(not(debug_assertions))]
    tauri::generate_handler![
        gate,
        unlock,
        open_lock_settings,
        stage,
        sessions,
        sessions_try_now,
        conversation_drawn,
        history_state,
        outgoing,
        mail,
        history_cache,
        conversation_follow,
        conversation_unfollow,
        conversation_since,
        conversation_call,
        session_action,
        pairing,
        pair_code,
        pair_scan,
        pair_scan_cancel,
        pair_cancel,
        pair_confirm,
        pair_retry,
        pair_reset,
        account_appearance,
        account_hints,
        account_settings,
        account_settings_kept,
        phone_notifications,
        account_rename,
        account_sign_out
    ]
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    edge::log_panics_by_location();
    let builder = tauri::Builder::default()
        .plugin(
            tauri::plugin::Builder::<_, ()>::new("frame-guard")
                .js_init_script_on_all_frames(include_str!("frame_guard.js"))
                .build(),
        )
        .register_uri_scheme_protocol("chordpage", |_, request| page_frame::shell(request))
        .plugin(tauri_plugin_opener::init());
    #[cfg(target_os = "android")]
    let builder = builder
        .invoke_system(include_str!("android_ipc.js"))
        .plugin(tauri_plugin_biometric::init())
        .plugin(android::plugin())
        .plugin(android::scanner());
    // iOS ends the page's process to free memory while the app is away, and
    // leaves the page blank.
    #[cfg(target_os = "ios")]
    let builder = builder
        .plugin(tauri_plugin_biometric::init())
        .plugin(ios::plugin())
        .plugin(ios::scanner())
        .plugin(uploads_ios::plugin())
        .on_web_content_process_terminate(|page| {
            let _ = page.reload();
        });
    builder
        .manage(sessions::Sessions::default())
        .on_window_event(follow_the_foreground)
        .setup(|app| {
            #[cfg(target_os = "android")]
            let _ = background_android::APP.set(app.handle().clone());
            let platform = platform(app.handle());
            let scans = Arc::new(Scans::default());
            let handle = app.handle().clone();
            let gate = Gate::new(
                platform.clone(),
                gate_told(platform.clone(), scans.clone(), move |view| {
                    handle
                        .state::<sessions::Sessions>()
                        .presence
                        .unlocked(view.state == gate::State::Open);
                    #[cfg(target_os = "android")]
                    handle.state::<sessions::Sessions>().direct(
                        chord_link::relay_client::Event::Locked(view.state != gate::State::Open),
                    );
                    let _ = handle.emit(GATE_CHANGED, view);
                    #[cfg(debug_assertions)]
                    if view.state == gate::State::Open {
                        enter_probe_code(&handle);
                    }
                }),
            );
            let (camera_platform, camera_scans) = (platform.clone(), scans.clone());
            let handle = app.handle().clone();
            gate.on_foreground(Arc::new(move |foreground| {
                let sessions = handle.state::<sessions::Sessions>();
                sessions.presence.foreground(foreground);
                #[cfg(target_os = "ios")]
                if foreground {
                    sessions.foreground();
                } else {
                    sessions.background();
                }
                if foreground {
                    let _ = handle.emit("chord-foreground", ());
                }
                scan_foreground(camera_platform.clone(), camera_scans.clone(), foreground);
            }));
            let handle = app.handle().clone();
            gate.on_network(on_its_own_thread(move |network| {
                handle.state::<sessions::Sessions>().network(network);
                handle.state::<Pairing>().network(network);
            }));
            let handle = app.handle().clone();
            app.manage(Pairing::new(
                pairing_while_open(
                    gate.clone(),
                    Arc::new(move |view| {
                        let _ = handle.emit(pairing::PAIRING_CHANGED, view);
                    }),
                ),
                Arc::new(ListFollower(app.handle().clone())),
                pairing::Timing::default(),
            ));
            app.manage(Phone {
                platform: platform.clone(),
                gate: gate.clone(),
                scans,
            });
            app.state::<sessions::Sessions>()
                .watch()
                .emit_with(conversation_emitter(app.handle().clone()));
            #[cfg(target_os = "android")]
            app.state::<sessions::Sessions>()
                .mail
                .hand_over_by(Box::new(background_android::mail));
            #[cfg(target_os = "android")]
            app.state::<sessions::Sessions>()
                .mail
                .tell_by(Box::new(background_android::looks));
            #[cfg(target_os = "ios")]
            if let Err(error) = uploads_ios::begin(app.handle()) {
                eprintln!("chord-phone: iOS sends no messages by itself: {error}");
            }
            let handle = app.handle().clone();
            #[cfg(debug_assertions)]
            if std::env::var_os(probe::CLOSED).is_some() {
                return Ok(());
            }
            std::thread::spawn(move || {
                gate.start();
                if let Ok(folder) = platform.no_backup_folder() {
                    handle.state::<sessions::Sessions>().record_in(&folder);
                }
                let network = platform.network();
                handle.state::<sessions::Sessions>().starts_on(network);
                if gate.view().state != gate::State::Unavailable {
                    let account = account(&handle, &*platform);
                    let name = platform.name();
                    handle.state::<Pairing>().start(account, name, network);
                }
            });
            Ok(())
        })
        .invoke_handler(commands())
        .run(tauri::generate_context!())
        .expect("the phone app could not start");
}

#[cfg(test)]
mod tests {
    use super::*;
    use platform::{Prompted, StandIn};

    fn phone(platform: Arc<StandIn>) -> Phone {
        let gate = Gate::new(platform.clone(), Arc::new(|_| {}));
        gate.start();
        Phone {
            platform,
            gate,
            scans: Arc::default(),
        }
    }

    #[test]
    fn a_guarded_command_refuses_until_the_app_is_open() {
        let platform = Arc::new(StandIn::default());
        let phone = phone(platform.clone());
        let mut ran = false;
        assert_eq!(
            tauri::async_runtime::block_on(guarded(&phone, "stage", || {
                ran = true;
                Ok(())
            })),
            Err(Failure::new("Chord is locked."))
        );
        assert!(!ran);

        platform.answer(Ok(Prompted::Passed));
        assert_eq!(phone.gate.unlock(), Unlocked::Opened);
        assert_eq!(
            tauri::async_runtime::block_on(guarded(&phone, "stage", || Ok(7))),
            Ok(7)
        );
    }

    #[test]
    fn lock_suppression_preserves_certainty_without_private_results() {
        for (result, completed, unsure) in [
            (Ok("private response"), true, false),
            (Err(Failure::new("private refusal")), false, false),
            (
                Err({
                    let mut failure = Failure::new("private error");
                    failure.unsure = true;
                    failure
                }),
                false,
                true,
            ),
        ] {
            let platform = Arc::new(StandIn::default());
            let phone = phone(platform.clone());
            platform.answer(Ok(Prompted::Passed));
            phone.gate.unlock();
            let failure =
                tauri::async_runtime::block_on(guarded(&phone, "conversation_call", || {
                    platform.set_lock(platform::Lock::Locked);
                    result
                }))
                .unwrap_err();
            assert_eq!(failure.completed, completed);
            assert_eq!(failure.unsure, unsure);
            assert!(!failure.message.contains("private"));
        }
    }

    #[test]
    fn locking_preserves_fixed_delivery_error_kinds_and_duplicate_receipts() {
        let duplicate = "message 11111111-1111-4111-8111-111111111111 was sent already";
        for original in [
            Failure::new(conversation::AWAY),
            Failure::new(conversation::NOT_RUNNING),
            Failure::new("That session is no longer on the machine."),
            Failure::refusal("that message was sent already".into()),
            Failure::refusal(duplicate.into()),
            Failure::refusal("private machine refusal".into()),
            Failure::of_call("the connection closed: private detail".into()),
        ] {
            let platform = Arc::new(StandIn::default());
            let phone = phone(platform.clone());
            platform.answer(Ok(Prompted::Passed));
            phone.gate.unlock();
            let result: Result<(), Failure> =
                tauri::async_runtime::block_on(guarded(&phone, "conversation_call", || {
                    platform.set_lock(platform::Lock::Locked);
                    Err(original.clone())
                }));
            let result = result.unwrap_err();
            assert_eq!(result.refused, original.refused);
            assert_eq!(result.unsure, original.unsure);
            assert!(!result.message.contains("private"));
            if !original.message.contains("private") {
                assert_eq!(result.message, original.message);
            }
        }
    }

    #[test]
    fn a_slow_network_handler_holds_back_no_lock() {
        use platform::{Lock, Network};
        use std::sync::mpsc;

        let platform = Arc::new(StandIn::default());
        let phone = phone(platform.clone());
        let (release, released) = mpsc::channel::<()>();
        let (handled, networks) = mpsc::channel();
        phone.gate.on_network(on_its_own_thread(move |network| {
            let _ = released.recv();
            let _ = handled.send(network);
        }));
        platform.answer(Ok(Prompted::Passed));
        phone.gate.unlock();

        let cell = Network::Online {
            metered: true,
            identity: 0,
        };
        platform.set_network(Network::Offline);
        platform.set_network(cell);
        platform.set_lock(Lock::Locked);
        assert!(!phone.gate.is_open());
        assert!(networks.try_recv().is_err(), "the handler still waits");

        drop(release);
        assert_eq!(networks.recv(), Ok(Network::Offline));
        assert_eq!(networks.recv(), Ok(cell));
    }

    #[test]
    fn a_sessions_list_reaches_the_page_only_while_the_app_is_open() {
        let platform = Arc::new(StandIn::default());
        let phone = phone(platform.clone());
        let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = || sent.load(std::sync::atomic::Ordering::SeqCst);
        let counted = sent.clone();
        let emit = while_open(
            phone.gate.clone(),
            Arc::new(move |_| {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }),
        );
        let list = sessions::List::signed_out();
        emit(&list);
        assert_eq!(count(), 0);

        platform.answer(Ok(Prompted::Passed));
        phone.gate.unlock();
        emit(&list);
        assert_eq!(count(), 1);

        platform.report_lock();
        emit(&list);
        assert_eq!(count(), 1, "a lock reported and not yet heard holds it");

        platform.hear_lock();
        emit(&list);
        assert_eq!(count(), 1);
    }

    #[test]
    fn a_conversation_item_reaches_the_page_only_while_the_app_is_open_and_waits_for_it() {
        let platform = Arc::new(StandIn::default());
        let phone = phone(platform.clone());
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        let into = sent.clone();
        let watch = sessions::watch::Watch::default();
        watch.emit_with(items_while_open(
            phone.gate.clone(),
            Arc::new(move |item| into.lock().unwrap().push(item.n)),
        ));
        let from = watch.follow("studio", "t-1", Some("int-1".into()));
        let event = |text: &str| {
            sessions::machine::Said::Event(serde_json::json!({ "id": "int-1", "text": text }))
        };
        watch.heard("studio", event("while locked"));
        assert!(sent.lock().unwrap().is_empty());

        platform.answer(Ok(Prompted::Passed));
        phone.gate.unlock();
        watch.heard("studio", event("open"));
        assert_eq!(*sent.lock().unwrap(), [from + 2]);
        let caught: Vec<u64> = watch
            .since(from)
            .unwrap()
            .iter()
            .map(|item| item.n)
            .collect();
        assert_eq!(
            caught,
            [from + 1, from + 2],
            "what came while locked is kept"
        );

        platform.report_lock();
        watch.heard("studio", event("lock not yet heard"));
        assert_eq!(*sent.lock().unwrap(), [from + 2]);
        platform.hear_lock();
        assert_eq!(watch.since(from + 2).unwrap().len(), 1, "it is kept too");
    }

    #[test]
    fn a_guarded_command_that_panics_answers_with_a_failure() {
        let platform = Arc::new(StandIn::default());
        let phone = phone(platform.clone());
        platform.answer(Ok(Prompted::Passed));
        phone.gate.unlock();
        let answer =
            tauri::async_runtime::block_on(guarded::<()>(&phone, "panics", || panic!("secret")));
        assert!(!answer.unwrap_err().message.contains("secret"));
    }
}

#[cfg(test)]
mod review842 {
    use super::*;
    use platform::{Lock, Prompted, StandIn};
    #[test]
    fn guarded_answer_is_refused_if_phone_locked_during_body() {
        let platform = Arc::new(StandIn::default());
        let gate = Gate::new(platform.clone(), Arc::new(|_| {}));
        gate.start();
        platform.answer(Ok(Prompted::Passed));
        gate.unlock();
        let phone = Phone {
            platform: platform.clone(),
            gate,
            scans: Arc::default(),
        };
        let answer = tauri::async_runtime::block_on(guarded(&phone, "pairing", || {
            platform.set_lock(Lock::Locked);
            Ok("pairing data")
        }));
        assert!(answer.is_err(), "locked command returned data");
    }
}

fn scan_foreground(platform: Arc<dyn Platform>, scans: Arc<Scans>, foreground: bool) {
    scans.state().background = !foreground;
    if !foreground {
        put_the_camera_away(platform, scans);
    }
}
