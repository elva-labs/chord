use std::time::{Duration, Instant};

pub const BUDGET: Duration = Duration::from_secs(25);

use crate::bounded::Bounded;
use tauri::Manager;

// WorkManager also runs without an Activity or a relay connection.
pub static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

use chord_link::account_inbox::{
    maintain_with_publish, receive_keeping, Delivery, Registration, Sessions,
};
use jni::{
    jni_sig, jni_str,
    objects::{JObject, JString},
    EnvUnowned,
};
use std::{cell::RefCell, path::Path, sync::Arc};

use crate::mail::{Further, Onward};
use crate::not_sent::{self, Plan, Says, Tell, Told, Unread, World};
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
            let messages = Path::new(&messages.to_string()).to_path_buf();
            let sealed = crate::mail::folder(&messages);
            // Before the account is read, so that nothing of it is told in
            // the next one.
            let life = sealed.life();
            let told = Told::of(sealed, life);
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
                    || account.store.phone_confirmation().unwrap_or(true)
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
            // A notice of a message has the message's id, not an event's.
            let of_message = id.filter(|id| told.told(id));
            if looks || of_message.is_some() {
                // The account is asked with its calls free, so that nothing
                // the user does waits for it.
                drop(lock);
                let world = Beside::new(env, &app, &worker, &account, &messages, stores);
                let again = match &of_message {
                    Some(id) => told.again(id, &world),
                    None => told.look(&world),
                };
                return Ok(again && !leaving());
            }
            let env = RefCell::new(env);
            let mut delivery = receive_keeping(&account.client, id, |said| {
                let asks = |plan: &Plan| asks(&mut env.borrow_mut(), &app, plan).unwrap_or(false);
                told.hear(said, crate::mail::now_millis(), &asks)
            });
            let env = env.into_inner();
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
            if leaving() {
                return Ok(jni::sys::JNI_FALSE);
            }
            let actions = serde_json::json!({
                "show":show, "cachedKind":cached_kind, "details":details, "update":id.filter(|_|details.is_some()),
                "cancel":cancel, "clear":clear
            });
            let actions = env.new_string(actions.to_string())?;
            env.call_method(
                &worker,
                jni_str!("deliver"),
                jni_sig!((java.lang.String)),
                &[(&actions).into()],
            )?;
            if not_sent.is_empty() {
                return Ok(retry);
            }
            drop(lock);
            let world = Beside::new(env, &app, &worker, &account, &messages, stores);
            // Android was asked for another look, so this one is not run
            // again.
            told.look(&world);
            Ok(retry && !leaving())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// What messages are looked at with, beside the app.
struct Beside<'a, 'env, 'local> {
    env: RefCell<&'a mut jni::Env<'env>>,
    app: &'a JObject<'local>,
    worker: &'a JObject<'local>,
    account: &'a crate::pairing::Account,
    /// The app's no-backup folder.
    folder: &'a Path,
    chain: Arc<crate::stores_android::Stores>,
}

impl<'a, 'env, 'local> Beside<'a, 'env, 'local> {
    fn new(
        env: &'a mut jni::Env<'env>,
        app: &'a JObject<'local>,
        worker: &'a JObject<'local>,
        account: &'a crate::pairing::Account,
        folder: &'a Path,
        chain: Arc<crate::stores_android::Stores>,
    ) -> Self {
        Self {
            env: RefCell::new(env),
            app,
            worker,
            account,
            folder,
            chain,
        }
    }

    /// Whether the phone leaves the account, so that nothing is told.
    fn leaving(&self) -> bool {
        let store = &self.account.store;
        crate::pairing::leaving(store.folder())
            || store.phone_confirmation().unwrap_or(true)
            || store.phone_cancelling().unwrap_or(true)
            || store.phone_unwiped().unwrap_or(true)
    }

    fn tell(&self, actions: serde_json::Value) -> Result<bool, jni::errors::Error> {
        let mut env = self.env.borrow_mut();
        let actions = env.new_string(actions.to_string())?;
        env.call_method(
            self.worker,
            jni_str!("tell"),
            jni_sig!((java.lang.String) -> boolean),
            &[(&actions).into()],
        )?
        .z()
    }
}

impl World for Beside<'_, '_, '_> {
    fn now(&self) -> u64 {
        crate::mail::now_millis()
    }

    fn words(&self) -> Result<Option<serde_json::Value>, Unread> {
        let (held, _, _) = (self.account.client.account_snapshot()).map_err(|_| Unread)?;
        let chain = Arc::clone(&self.chain);
        let words = crate::outgoing::Words::new(0, *held.id(), self.folder.to_path_buf(), chain);
        words.peek().map_err(|_| Unread)
    }

    fn stands(
        &self,
        ids: &[Id],
    ) -> Result<Vec<chord_link::account_mail::Stand>, chord_link::account_api::Error> {
        chord_link::account_mail::stands(&self.account.client, ids)
    }

    fn onward(&self, further: &Further) -> Onward {
        let folder = crate::mail::folder(self.folder);
        crate::mail::onward(&folder, &self.account.client, further)
    }

    fn in_front(&self, machine: &str, token: &str) -> bool {
        APP.get().is_some_and(|app| {
            let phone = app.try_state::<crate::Phone>();
            let presence = &app.state::<crate::sessions::Sessions>().presence;
            phone.is_some_and(|phone| phone.gate.is_open()) && presence.in_front(machine, token)
        })
    }

    fn says(&self, tells: &[Tell]) -> Vec<Says> {
        let sessions = Sessions::read(&self.account.client);
        let listed = self
            .account
            .client
            .account_snapshot()
            .ok()
            .and_then(|(held, _, _)| {
                let words = crate::outgoing::Words::new(
                    0,
                    *held.id(),
                    self.folder.to_path_buf(),
                    self.chain.clone(),
                );
                crate::history_cache::listed(self.folder, *held.id(), &words.key(false).ok()??)
            });
        let says = tells.iter().map(|tell| {
            let Ok(sessions) = &sessions else {
                return Says::Later;
            };
            let Some(mut says) = sessions.of(
                &tell.machine,
                listed.as_ref().and_then(|list| {
                    list[tell.machine.to_string()]
                        .as_array()?
                        .iter()
                        .find(|s| s["token"] == tell.token)
                }),
            ) else {
                return Says::Unwanted;
            };
            says["kind"] = "message".into();
            says["text"] = not_sent::because(tell.why).into();
            Says::This(says)
        });
        says.collect()
    }

    fn show(&self, id: &Id, says: &serde_json::Value, left: u64, only: bool) -> bool {
        let mut details = says.clone();
        details["remaining"] = left.into();
        let mut actions =
            serde_json::json!({ "details": details, "update": id, "cancel": [], "clear": false });
        if !only {
            actions["show"] = serde_json::json!([id, left]);
        }
        !self.leaving() && self.tell(actions).unwrap_or(false)
    }

    fn asks(&self, plan: &Plan) -> bool {
        !self.leaving() && asks(&mut self.env.borrow_mut(), self.app, plan).unwrap_or(false)
    }
}

/// Has Android look at `plan`'s times, and take its notices away. Answers
/// whether it stored that.
fn asks(env: &mut jni::Env, app: &JObject, plan: &Plan) -> Result<bool, jni::errors::Error> {
    let at = |at: Option<u64>| at.map_or(-1, |at| at as i64);
    let times = plan.times.unwrap_or_default();
    let withdraw = env.new_string(serde_json::json!(plan.withdraw).to_string())?;
    in_class(
        env,
        app,
        "com.elvalabs.chord.Notifications",
        |env, app, class| {
            env.call_static_method(
                class,
                jni_str!("messages"),
                jni_sig!((android.content.Context, java.lang.String, boolean, long, long) -> boolean),
                &[
                    app.into(),
                    (&withdraw).into(),
                    plan.times.is_some().into(),
                    at(times.next).into(),
                    at(times.online).into(),
                ],
            )?
            .z()
        },
    )
}

/// The same from the app, as the page's words are saved.
pub fn looks(plan: &Plan) -> bool {
    in_kotlin(|env, app| asks(env, app, plan)).unwrap_or_else(|error| {
        eprintln!("chord-phone: Android was not asked to look at messages: {error}");
        false
    })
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
            let life = folder.life();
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
            let mut looked = true;
            if folder.ended_here() && !crate::pairing::leaving(Path::new(&account)) {
                let asks = RefCell::new(env);
                let asks = |plan: &Plan| {
                    crate::background_android::asks(&mut asks.borrow_mut(), &app, plan)
                        .unwrap_or(false)
                };
                looked = Told::of(Arc::clone(&folder), life).look_at(now, &asks);
            }
            // The wipe deletes the files.
            Ok((more || !looked) && !crate::pairing::leaving(Path::new(&account)))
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
