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

/// Called with application context alone, including after process death.
#[no_mangle]
pub extern "system" fn Java_com_elvalabs_chord_NotificationWorker_run<'local>(
    mut unowned: EnvUnowned<'local>,
    worker: JObject<'local>,
    app: JObject<'local>,
    folder: JString<'local>,
    wake: JString<'local>,
) -> jni::sys::jboolean {
    unowned
        .with_env(|env| -> Result<_, jni::errors::Error> {
            let until = Instant::now() + BUDGET;
            let registration = wake.to_string() == "registration";
            let id: Option<chord_link::account_crypto::wire::Id> = match wake.to_string().as_str() {
                "" | "registration" => None,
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
            let http = Arc::new(Bounded {
                http: chord_link::account_signin::http::Ureq::new(),
                until,
            });
            let Some(account) =
                crate::account::open(Path::new(&folder.to_string()), Arc::new(stores), http)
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
                ..
            } = delivery;
            if leaving() {
                return Ok(jni::sys::JNI_FALSE);
            }
            let actions = env.new_string(
                serde_json::json!({
                    "show":show, "cachedKind":cached_kind, "details":details, "update":id.filter(|_|details.is_some()),
                    "cancel":cancel, "clear":clear
                })
                .to_string(),
            )?;
            env.call_method(
                worker,
                jni_str!("deliver"),
                jni_sig!((java.lang.String)),
                &[(&actions).into()],
            )?;
            Ok(retry)
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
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
            // The wipe deletes the files.
            Ok(more && !crate::pairing::leaving(Path::new(&account)))
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// Asks Android for a run of the mail's worker. Answers whether Android
/// stored that. Kotlin says in the log why it did not.
pub fn mail() -> bool {
    let stored = in_kotlin("com.elvalabs.chord.Mailing", |env, app, class| {
        env.call_static_method(
            class,
            jni_str!("schedule"),
            jni_sig!((android.content.Context) -> boolean),
            &[app.into()],
        )?
        .z()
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
    let _ = in_kotlin("com.elvalabs.chord.Notifications", |env, app, class| {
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
    });
}

/// Runs `call` with the app's context and its Kotlin class `name`.
fn in_kotlin<T>(
    name: &str,
    call: impl FnOnce(&mut jni::Env, &JObject, jni::objects::JClass) -> Result<T, jni::errors::Error>,
) -> Result<T, jni::errors::Error> {
    let ctx = ndk_context::android_context();
    // SAFETY: only called from the running app with Tauri's live VM and context.
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) };
    vm.attach_current_thread(|env| {
        let app = unsafe { JObject::from_raw(env, ctx.context().cast()) };
        let loader = env
            .call_method(
                &app,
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
        call(env, &app, class)
    })
}
