//! The debug worker's JNI boundary. It neither creates nor opens a Gate.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use jni::objects::{JObject, JString};
use jni::{jni_sig, jni_str, EnvUnowned};

use crate::notification_spike::{self, Bounded, BUDGET};

#[no_mangle]
pub extern "system" fn Java_com_elvalabs_chord_NotificationNative_run<'local>(
    mut unowned: EnvUnowned<'local>,
    this: JObject<'local>,
    context: JObject<'local>,
    _opaque_id: JString<'local>,
) -> jni::sys::jboolean {
    unowned
        .with_env(|env| -> Result<_, jni::errors::Error> {
            let start = Instant::now();
            let application = env
                .call_method(
                    context,
                    jni_str!("getApplicationContext"),
                    jni_sig!(() -> android.content.Context),
                    &[],
                )?
                .l()?;
            let folder = env
                .call_method(
                    &application,
                    jni_str!("getDataDir"),
                    jni_sig!(() -> java.io.File),
                    &[],
                )?
                .l()?;
            let path = env
                .call_method(
                    folder,
                    jni_str!("getAbsolutePath"),
                    jni_sig!(() -> java.lang.String),
                    &[],
                )?
                .l()?;
            let path = env.cast_local::<JString>(path)?.to_string();
            log_step(env, &this, start, "native_start");
            log_step(env, &this, start, "trust_start");
            let trust_context = env.new_local_ref(&application)?;
            let opened = crate::android::trust_with_context(env, trust_context)
                .map_err(|_| "trust_failed")
                .and_then(|()| {
                    log_step(env, &this, start, "trust_open");
                    log_step(env, &this, start, "keystore_start");
                    crate::stores_android::Stores::open(env, &application)
                        .map_err(|_| "keystore_failed")
                });
            let mut step = |name| log_step(env, &this, start, name);
            let result = opened.and_then(|stores| {
                step("keystore_open");
                let http = Arc::new(Bounded {
                    http: chord_link::account_signin::http::Ureq::new(),
                    until: start + BUDGET,
                });
                let account = crate::account::open(&PathBuf::from(path), Arc::new(stores), http)
                    .ok_or("stage_unavailable")?;
                notification_spike::fetch(&account.client, &mut step)
            });
            match result {
                Ok(()) if start.elapsed() <= BUDGET => {
                    step("native_done");
                    Ok(jni::sys::JNI_TRUE)
                }
                Ok(()) => {
                    step("budget_exceeded");
                    Ok(jni::sys::JNI_FALSE)
                }
                Err(name) => {
                    step(name);
                    Ok(jni::sys::JNI_FALSE)
                }
            }
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

fn log_step(env: &mut jni::Env, this: &JObject, start: Instant, name: &'static str) {
    if let Ok(name) = env.new_string(name) {
        let _ = env.call_method(
            this,
            jni_str!("step"),
            jni_sig!((java.lang.String, long)),
            &[(&name).into(), (start.elapsed().as_millis() as i64).into()],
        );
    }
}
