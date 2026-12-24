use std::time::{Duration, Instant};

use chord_link::account_signin::http::{Cause, Failure, Http, Request, Response};

pub const BUDGET: Duration = Duration::from_secs(25);

/// Caps each normal HTTP request by the worker's remaining network budget.
pub struct Bounded<H> {
    pub http: H,
    pub until: Instant,
}

impl<H: Http> Http for Bounded<H> {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Failure(Cause::not_connected("the work is out of time")));
        }
        self.http.send(&Request {
            method: request.method,
            url: request.url.clone(),
            headers: request.headers.clone(),
            body: request.body.clone(),
            limit: request.limit,
            timeout: request.timeout.min(left),
        })
    }
}

use tauri::Manager;

// WorkManager also runs without an Activity or a relay connection.
pub static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

use chord_link::account_inbox::{maintain_with_publish, receive, Delivery, Registration};
use jni::{
    jni_sig, jni_str,
    objects::{JObject, JString},
    EnvUnowned,
};
use std::{path::Path, sync::Arc};

use crate::not_sent::{self, Plan, Tell, Told, Ways};
use chord_link::account_crypto::wire::Id;

/// Called with application context alone, including after process death.
#[no_mangle]
pub extern "system" fn Java_com_elvalabs_chord_NotificationWorker_run<'local>(
    mut unowned: EnvUnowned<'local>,
    worker: JObject<'local>,
    app: JObject<'local>,
    folder: JString<'local>,
    messages: JString<'local>,
    wake: JString<'local>,
) -> jni::sys::jboolean {
    unowned
        .with_env(|env| -> Result<_, jni::errors::Error> {
            let until = Instant::now() + BUDGET;
            let registration = wake.to_string() == "registration";
            let looks = wake.to_string() == "messages";
            let id: Option<chord_link::account_crypto::wire::Id> = match wake.to_string().as_str() {
                "" | "registration" | "messages" => None,
                raw => match raw.parse() {
                    Ok(id) => Some(id),
                    Err(_) => return Ok(jni::sys::JNI_FALSE),
                },
            };
            let context = env.new_local_ref(&app)?;
            crate::android::trust_with_context(env, context)?;
            let Ok(stores) = crate::stores_android::Stores::open(env, &app) else {
                return Ok(jni::sys::JNI_TRUE);
            };
            let stores = Arc::new(stores);
            let http = Arc::new(Bounded {
                http: chord_link::account_signin::http::Ureq::new(),
                until,
            });
            let Some(account) =
                crate::account::open(Path::new(&folder.to_string()), stores.clone(), http)
            else {
                return Ok(jni::sys::JNI_FALSE);
            };
            let Some(mut lock) = account.calls.try_lock_until(until) else {
                return Ok(jni::sys::JNI_TRUE);
            };
            let leaving = || {
                account.store.folder().join("leaving").exists()
                    || account.store.phone_cancelling().unwrap_or(true)
                    || account.store.phone_unwiped().unwrap_or(true)
            };
            if leaving() {
                return Ok(jni::sys::JNI_FALSE);
            }
            if registration {
                let allowed = env
                    .call_method(&worker, jni_str!("allowed"), jni_sig!(() -> boolean), &[])?
                    .z()?;
                let result = maintain_with_publish(&account.client, allowed, || {
                    let address = parking_lot::MutexGuard::unlocked(&mut lock, || {
                        let value = env
                            .call_method(
                                &worker,
                                jni_str!("address"),
                                jni_sig!(() -> java.lang.String),
                                &[],
                            )
                            .ok()?
                            .l()
                            .ok()?;
                        if value.is_null() {
                            return None;
                        }
                        Some(env.cast_local::<JString>(value).ok()?.to_string())
                    });
                    if leaving()
                        || !env
                            .call_method(&worker, jni_str!("stillAllowed"), jni_sig!(() -> boolean), &[])
                            .and_then(|v| v.z())
                            .unwrap_or(false)
                    {
                        return Some(String::new());
                    }
                    address
                }, || {
                    if let Some(app) = APP.get() {
                        app.state::<crate::sessions::Sessions>().choices_changed();
                    }
                });
                if leaving() {
                    return Ok(jni::sys::JNI_FALSE);
                }
                let state = match result {
                    Ok(Registration::Idle) => String::new(),
                    Ok(Registration::OlderService) => "older".into(),
                    Ok(Registration::Unsupported) => "unsupported".into(),
                    Ok(Registration::RefreshIn(seconds)) => seconds.to_string(),
                    Err(_) => return Ok(jni::sys::JNI_TRUE),
                };
                let response = env.new_string(state)?;
                env.call_method(
                    worker,
                    jni_str!("registered"),
                    jni_sig!((java.lang.String)),
                    &[(&response).into()],
                )?;
                return Ok(jni::sys::JNI_FALSE);
            }
            let mail = Path::new(&messages.to_string()).to_path_buf();
            let mail = NotSent::open(&account, &mail, stores);
            if looks {
                let Some((told, plan)) = mail.map(|mail| mail.look()) else {
                    return Ok(jni::sys::JNI_FALSE);
                };
                if leaving() {
                    return Ok(jni::sys::JNI_FALSE);
                }
                for actions in told {
                    deliver(env, &worker, &actions)?;
                }
                asks(env, &app, &plan)?;
                return Ok(jni::sys::JNI_FALSE);
            }
            // A notice of a message has the message's id, not an event's.
            if let Some(id) = id.filter(|id| mail.as_ref().is_some_and(|mail| mail.told.told(id))) {
                let actions = mail.and_then(|mail| mail.again(&id));
                if !leaving() {
                    let gone = || serde_json::json!({ "cancel": [id], "clear": false });
                    deliver(env, &worker, &actions.unwrap_or_else(gone))?;
                }
                return Ok(jni::sys::JNI_FALSE);
            }
            let mut delivery = receive(&account.client, id);
            if let Some(app) = APP.get() {
                delivery.suppress_visible(|machine, token, alert| {
                    app.try_state::<crate::Phone>().is_some_and(|p| p.gate.is_open())
                        && app.state::<crate::sessions::Sessions>().presence.visible(machine, token, alert)
                });
            }
            let Delivery {
                show,
                cached_kind,
                details,
                cancel,
                clear,
                retry,
                not_sent,
                ..
            } = delivery;
            let told = match (&mail, not_sent.is_empty()) {
                (Some(mail), false) => mail.refused(&not_sent),
                _ => vec![],
            };
            if leaving() {
                return Ok(jni::sys::JNI_FALSE);
            }
            let actions = serde_json::json!({
                "show":show, "cachedKind":cached_kind, "details":details, "update":id.filter(|_|details.is_some()),
                "cancel":cancel, "clear":clear
            });
            for actions in std::iter::once(actions).chain(told) {
                deliver(env, &worker, &actions)?;
            }
            Ok(retry)
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// Has the worker post and withdraw notices.
fn deliver(
    env: &mut jni::Env,
    worker: &JObject,
    actions: &serde_json::Value,
) -> Result<(), jni::errors::Error> {
    let actions = env.new_string(actions.to_string())?;
    env.call_method(
        worker,
        jni_str!("deliver"),
        jni_sig!((java.lang.String)),
        &[(&actions).into()],
    )?;
    Ok(())
}

/// The messages that were not sent, for work beside the app.
struct NotSent<'a> {
    account: &'a crate::pairing::Account,
    told: Told,
    words: serde_json::Value,
}

impl<'a> NotSent<'a> {
    fn open(
        account: &'a crate::pairing::Account,
        folder: &Path,
        chain: Arc<crate::stores_android::Stores>,
    ) -> Option<Self> {
        let (held, _, _) = account.client.account_snapshot().ok()?;
        let words = crate::outgoing::Words::new(0, *held.id(), folder.to_path_buf(), chain);
        Some(Self {
            account,
            told: Told(crate::mail::folder(folder)),
            words: words.peek()?,
        })
    }

    fn with<T>(&self, act: impl FnOnce(&Ways) -> T) -> T {
        let client = &self.account.client;
        act(&Ways {
            stands: &|ids| chord_link::account_mail::stands(client, ids),
            collects: &|to| {
                matches!(
                    chord_link::account_mail::computer(client, to),
                    Ok(chord_link::account_mail::Computer::Collects { .. })
                )
            },
            in_front: &|machine, token| {
                APP.get().is_some_and(|app| {
                    app.try_state::<crate::Phone>()
                        .is_some_and(|phone| phone.gate.is_open())
                        && (app.state::<crate::sessions::Sessions>().presence)
                            .in_front(machine, token)
                })
            },
        })
    }

    fn look(&self) -> (Vec<serde_json::Value>, Plan) {
        let now = crate::mail::now_millis();
        let (told, plan) = self.with(|ways| self.told.look(&self.words, now, ways));
        (self.shows(&told), plan)
    }

    fn refused(&self, said: &[chord_link::account_inbox::NotSent]) -> Vec<serde_json::Value> {
        let told = self.with(|ways| self.told.refused(&self.words, said, ways));
        self.shows(&told)
    }

    fn shows(&self, told: &[Tell]) -> Vec<serde_json::Value> {
        let shows = told.iter().filter_map(|tell| {
            let details = self.details(tell)?;
            Some(serde_json::json!({
                "show": [tell.id, not_sent::STANDS], "details": details, "cancel": [], "clear": false
            }))
        });
        shows.collect()
    }

    /// What a notice that stands says, after the app was unlocked.
    fn again(&self, id: &Id) -> Option<serde_json::Value> {
        let details = self.details(&self.told.of(&self.words, id)?)?;
        Some(serde_json::json!({
            "update": id, "details": details, "cancel": [], "clear": false
        }))
    }

    fn details(&self, tell: &Tell) -> Option<serde_json::Value> {
        let client = &self.account.client;
        let mut details =
            chord_link::account_inbox::session_of(client, &tell.machine, &tell.token)?;
        details["kind"] = "message".into();
        details["text"] = not_sent::because(tell.why).into();
        details["remaining"] = not_sent::STANDS.into();
        Some(details)
    }
}

/// Has Android look at `plan`'s time, and take its notices away.
fn asks(env: &mut jni::Env, app: &JObject, plan: &Plan) -> Result<(), jni::errors::Error> {
    let at = plan.next.map_or(-1, |at| at as i64);
    let withdraw = env.new_string(serde_json::json!(plan.withdraw).to_string())?;
    in_class(
        env,
        app,
        "com.elvalabs.chord.Notifications",
        |env, app, class| {
            env.call_static_method(
                class,
                jni_str!("messages"),
                jni_sig!((android.content.Context, long, boolean, java.lang.String)),
                &[
                    app.into(),
                    at.into(),
                    plan.network.into(),
                    (&withdraw).into(),
                ],
            )?;
            Ok(())
        },
    )
}

/// The same from the app, as the page's words are saved.
pub fn looks(plan: &Plan) {
    let asked = in_kotlin(|env, app| asks(env, app, plan));
    if let Err(error) = asked {
        eprintln!("chord-phone: Android was not asked to look at messages: {error}");
    }
}

/// How long one run hands messages over for. Android gives expedited work a
/// minute or more.
const MAIL_BUDGET: Duration = Duration::from_secs(50);

/// Hands the sealed messages in the no-backup folder `messages` over to the
/// account, whose files are in `account`. It opens no key and no sign-in.
/// Answers whether it is to run again. Called with application context
/// alone, including after process death.
#[no_mangle]
pub extern "system" fn Java_com_elvalabs_chord_MailWorker_run<'local>(
    mut unowned: EnvUnowned<'local>,
    worker: JObject<'local>,
    app: JObject<'local>,
    messages: JString<'local>,
    account: JString<'local>,
) -> jni::sys::jboolean {
    unowned
        .with_env(|env| -> Result<_, jni::errors::Error> {
            let until = Instant::now() + MAIL_BUDGET;
            let account = account.to_string();
            let folder = crate::mail::folder(Path::new(&messages.to_string()));
            let Some(issuer) = crate::stage::configured().issuer else {
                return Ok(jni::sys::JNI_FALSE);
            };
            let context = env.new_local_ref(&app)?;
            crate::android::trust_with_context(env, context)?;
            let http = Bounded {
                http: chord_link::account_signin::http::Ureq::new(),
                until,
            };
            let Ok(api) = chord_link::account_api::Api::without_sign_in(&issuer, http) else {
                return Ok(jni::sys::JNI_FALSE);
            };
            let mut stopped = || {
                crate::pairing::leaving(Path::new(&account))
                    || env
                        .call_method(&worker, jni_str!("stopped"), jni_sig!(() -> boolean), &[])
                        .and_then(|stopped| stopped.z())
                        .unwrap_or(true)
            };
            let now = crate::mail::now_millis();
            let more = folder.hand_over(&api.asking_once(), now, until, &mut stopped);
            if folder.ended_here() && !crate::pairing::leaving(Path::new(&account)) {
                let plan = Plan {
                    next: Some(now),
                    ..Plan::default()
                };
                asks(env, &app, &plan)?;
            }
            // The wipe deletes the files.
            Ok(more && !crate::pairing::leaving(Path::new(&account)))
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// Asks Android for a run of the mail's worker. Answers whether Android
/// stored that. Kotlin says in the log why it did not.
pub fn mail() -> bool {
    let stored = in_kotlin(|env, app| {
        in_class(env, app, "com.elvalabs.chord.Mailing", |env, app, class| {
            env.call_static_method(
                class,
                jni_str!("schedule"),
                jni_sig!((android.content.Context) -> boolean),
                &[app.into()],
            )?
            .z()
        })
    });
    stored.unwrap_or_else(|error| {
        eprintln!("chord-phone: the work for sealed messages was not asked for: {error}");
        false
    })
}

/// Foreground sync and account deletion use the same Android notice owner.
pub fn sync(clear: bool) {
    schedule(false, clear);
}

pub fn registration() {
    schedule(true, false);
}

fn schedule(registration: bool, clear: bool) {
    let _ = in_kotlin(|env, app| {
        in_class(
            env,
            app,
            "com.elvalabs.chord.Notifications",
            |env, app, class| {
                if registration {
                    env.call_static_method(
                        class,
                        jni_str!("register"),
                        jni_sig!((android.content.Context)),
                        &[app.into()],
                    )?;
                    return Ok(());
                }
                env.call_static_method(
                    class,
                    jni_str!("sync"),
                    jni_sig!((android.content.Context, boolean)),
                    &[app.into(), clear.into()],
                )?;
                Ok(())
            },
        )
    });
}

/// Runs `call` with the app's context.
fn in_kotlin<T>(
    call: impl FnOnce(&mut jni::Env, &JObject) -> Result<T, jni::errors::Error>,
) -> Result<T, jni::errors::Error> {
    let ctx = ndk_context::android_context();
    // SAFETY: only called from the running app with Tauri's live VM and context.
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) };
    vm.attach_current_thread(|env| {
        let app = unsafe { JObject::from_raw(env, ctx.context().cast()) };
        call(env, &app)
    })
}

/// Runs `call` with the Kotlin class `name` of the app whose context is
/// `app`.
fn in_class<T>(
    env: &mut jni::Env,
    app: &JObject,
    name: &str,
    call: impl FnOnce(&mut jni::Env, &JObject, jni::objects::JClass) -> Result<T, jni::errors::Error>,
) -> Result<T, jni::errors::Error> {
    let loader = env
        .call_method(
            app,
            jni_str!("getClassLoader"),
            jni_sig!(() -> java.lang.ClassLoader),
            &[],
        )?
        .l()?;
    let name = env.new_string(name)?;
    let class = env
        .call_method(
            loader,
            jni_str!("loadClass"),
            jni_sig!((java.lang.String) -> java.lang.Class),
            &[(&name).into()],
        )?
        .l()?;
    let class = env.cast_local::<jni::objects::JClass>(class)?;
    call(env, app, class)
}
