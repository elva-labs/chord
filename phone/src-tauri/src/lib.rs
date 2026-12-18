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
//! page with data refuses; only the lock's own commands answer.
//!
//! Every command is async, so none runs on the main thread: on Android a
//! call into the platform's Kotlin waits on that thread.

#[cfg(target_os = "android")]
mod android;
pub mod conversation;
pub mod edge;
pub mod gate;
pub mod platform;
#[cfg(debug_assertions)]
pub mod probe;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod reports;
pub mod sessions;
pub mod stage;

use std::sync::Arc;

use edge::{edge, Failure};
use gate::{Gate, Unlocked, View};
use platform::Platform;
use tauri::{Emitter, Manager, State};

/// The event the page hears each change of the lock in.
pub const GATE_CHANGED: &str = "chord-gate";

/// What the commands share.
pub struct Phone {
    /// What the phone's operating system provides.
    pub platform: Arc<dyn Platform>,
    /// The app's lock.
    pub gate: Arc<Gate>,
}

/// Runs a command's body once the app is open, at the edge. Whether it is
/// open is asked of the phone off the main thread, which answers it.
async fn guarded<T>(
    phone: &Phone,
    command: &'static str,
    body: impl FnOnce() -> Result<T, Failure>,
) -> Result<T, Failure> {
    require_open(phone, command).await?;
    edge(command, body)
}

/// Refuses unless the app is open, asked off the main thread.
async fn require_open(phone: &Phone, command: &'static str) -> Result<(), Failure> {
    let gate = phone.gate.clone();
    blocking(command, move || gate.require_open()).await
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
    require_open(&phone, "sessions_try_now").await?;
    blocking("sessions_try_now", move || {
        app.state::<sessions::Sessions>().try_now();
        Ok(())
    })
    .await
}

/// Follows the conversation of `token` on `machine`. Answers the number of
/// the last item told, after which the conversation's items come in
/// [`sessions::watch::CONVERSATION_CHANGED`].
#[tauri::command]
async fn conversation_follow(
    phone: State<'_, Phone>,
    sessions: State<'_, sessions::Sessions>,
    machine: String,
    token: String,
) -> Result<u64, Failure> {
    guarded(&phone, "conversation_follow", || {
        let run = sessions
            .machine(&machine)
            .and_then(|open| open.rows())
            .and_then(|rows| rows.into_iter().find(|row| row.token == token))
            .and_then(|row| row.run);
        Ok(sessions.watch().follow(&machine, &token, run))
    })
    .await
}

/// Follows the conversation of `token` on `machine` no more; another one
/// followed since stays. It answers nothing, so it answers while the app is
/// locked too.
#[tauri::command]
async fn conversation_unfollow(
    sessions: State<'_, sessions::Sessions>,
    machine: String,
    token: String,
) -> Result<(), Failure> {
    edge("conversation_unfollow", || {
        sessions.watch().unfollow(&machine, &token);
        Ok(())
    })
}

/// The items of the followed conversation after `n`, or none where they
/// are no longer kept and the conversation is to be read again.
#[tauri::command]
async fn conversation_since(
    phone: State<'_, Phone>,
    sessions: State<'_, sessions::Sessions>,
    n: u64,
) -> Result<Option<Vec<sessions::watch::Item>>, Failure> {
    guarded(&phone, "conversation_since", || {
        Ok(sessions.watch().since(n))
    })
    .await
}

/// Asks `machine` `method` of the conversation of `token` there, with what
/// is the page's own to give of `params`, on a thread that may wait.
#[tauri::command]
async fn conversation_call(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    machine: String,
    token: String,
    method: String,
    params: serde_json::Value,
) -> Result<serde_json::Value, Failure> {
    require_open(&phone, "conversation_call").await?;
    blocking("conversation_call", move || {
        let sessions = app.state::<sessions::Sessions>();
        let of = conversation::Of {
            device: &machine,
            token: &token,
        };
        let open = sessions.machine(&machine);
        conversation::call(sessions.watch(), open.as_deref(), of, &method, &params)
    })
    .await
}

/// Acts on one session in the list, once the app is unlocked.
#[tauri::command]
async fn session_action(
    app: tauri::AppHandle,
    phone: State<'_, Phone>,
    machine: String,
    token: String,
    method: String,
    params: serde_json::Value,
) -> Result<serde_json::Value, Failure> {
    require_open(&phone, "session_action").await?;
    blocking("session_action", move || {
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

/// Closes the connections a while after the app goes into the background,
/// as the Activity pauses, and follows again as it resumes.
fn follow_the_foreground(window: &tauri::Window, event: &tauri::WindowEvent) {
    #[cfg(mobile)]
    match event {
        tauri::WindowEvent::Suspended => window.state::<sessions::Sessions>().background(),
        tauri::WindowEvent::Resumed => window.state::<sessions::Sessions>().foreground(),
        _ => {}
    }
    #[cfg(not(mobile))]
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
        let folder = app
            .path()
            .app_data_dir()
            .map_err(|_| Failure::new("No app folder."))?;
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
    require_open(&phone, "probe_tls").await?;
    blocking("probe_tls", move || {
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
    Arc::new(platform::Unprovided)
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
        conversation_follow,
        conversation_unfollow,
        conversation_since,
        conversation_call,
        session_action,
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
        conversation_follow,
        conversation_unfollow,
        conversation_since,
        conversation_call,
        session_action
    ]
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    edge::log_panics_by_location();
    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(tauri_plugin_biometric::init())
        .plugin(android::plugin());
    builder
        .manage(sessions::Sessions::default())
        .on_window_event(follow_the_foreground)
        .setup(|app| {
            let platform = platform(app.handle());
            let handle = app.handle().clone();
            let gate = Gate::new(
                platform.clone(),
                Arc::new(move |view| {
                    let _ = handle.emit(GATE_CHANGED, view);
                }),
            );
            let handle = app.handle().clone();
            gate.on_network(on_its_own_thread(move |network| {
                handle.state::<sessions::Sessions>().network(network);
            }));
            app.manage(Phone {
                platform: platform.clone(),
                gate: gate.clone(),
            });
            app.state::<sessions::Sessions>()
                .watch()
                .emit_with(conversation_emitter(app.handle().clone()));
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                gate.start();
                let sessions = handle.state::<sessions::Sessions>();
                sessions.starts_on(platform.network());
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
        Phone { platform, gate }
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

        let cell = Network::Online { metered: true };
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

        platform.set_lock(platform::Lock::Locked);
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
