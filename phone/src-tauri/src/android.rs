//! What Android provides, behind [`Platform`].
//!
//! The keystore is the store the account's keys use on Android: each
//! secret is sealed with a key the Keystore holds and kept in the app's
//! own preferences. A wrapped device key is the random name the key is
//! kept under there. The trust store is Android's certificate verifier,
//! reached through the small Kotlin part of the platform verifier, which
//! is given the app's context when the stores open.
//!
//! Whether the phone is locked or has a screen lock, the shield, the
//! network, the phone's name and whether it can scan come from the app's
//! own Kotlin plugin, `SystemPlugin`, and the prompt from the biometric
//! plugin, which allows the phone's code beside a fingerprint or face.
//!
//! The camera is the barcode scanner's Kotlin plugin, which this module
//! registers itself. It needs Google services for its reader.

use std::sync::{Arc, OnceLock};

use crate::stores_android::Stores as SystemKeychain;
use chord_link::account_store::Keychain;
use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, Wry};
use zeroize::Zeroizing;

use crate::mobile::{self, refused, Scanner};
use crate::platform::{
    Camera, Heard, Lock, Network, Platform, PlatformError, Prompted, Scanned, Standing, Wrapped,
};
use crate::reports::{lock, network, Told, Unheard};

/// The app's Kotlin plugin, once it is registered.
struct System(PluginHandle<Wry>);

/// The plugin reads the current default again at offer and bind time.
pub(crate) fn direct(
    journal: chord_link::relay::journal::Journal,
) -> Option<chord_link::relay::direct::driver::Setup> {
    use chord_link::relay::journal::Direct;
    use tauri::plugin::mobile::PluginInvokeError;
    let failure = |error: PluginInvokeError| {
        let PluginInvokeError::InvokeRejected(reason) = error else {
            return Direct::Bridge;
        };
        match reason.message.as_deref() {
            Some("disabled") => Direct::Disabled,
            Some("locked") => Direct::Locked,
            Some("denied") => Direct::Denied,
            Some("offline") => Direct::Offline,
            Some("untrusted") => Direct::Untrusted,
            Some("transport") => Direct::Transport,
            Some("interface") => Direct::Interface,
            Some("address") => Direct::Address,
            Some("changed") => Direct::Changed,
            Some("deferred") => Direct::Deferred,
            _ => Direct::Bridge,
        }
    };
    let reads = journal.clone();
    use chord_link::relay::direct::driver::{Local, Setup};
    let app = crate::background_android::APP.get()?;
    let system = app.try_state::<System>()?.0.clone();
    let ask = system.clone();
    Some(Setup::phone(
        move || {
            if !app
                .try_state::<crate::Phone>()
                .is_some_and(|p| p.gate.is_open())
            {
                reads.direct(Direct::Locked);
                return None;
            }
            system
                .run_mobile_plugin::<Local>("localNetwork", ())
                .map_err(|error| reads.direct(failure(error)))
                .ok()
        },
        move |device| {
            if app
                .try_state::<crate::Phone>()
                .is_some_and(|phone| phone.gate.is_open())
            {
                let result = ask.run_mobile_plugin::<()>(
                    "requestLocal",
                    serde_json::json!({"device":device.to_string()}),
                );
                journal.direct(result.map_or_else(failure, |_| Direct::Permission));
            } else {
                journal.direct(Direct::Locked);
            }
        },
    ))
}

/// The plugin that registers the app's Kotlin plugin.
pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("chord-system")
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.elvalabs.chord", "SystemPlugin")?;
            app.manage(System(handle));
            Ok(())
        })
        .build()
}

/// The plugin that registers the barcode scanner's Kotlin plugin, which
/// the page has no permission to call.
pub fn scanner() -> TauriPlugin<Wry> {
    Builder::new("chord-scanner")
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("app.tauri.barcodescanner", "BarcodeScannerPlugin")?;
            app.manage(Scanner(handle));
            Ok(())
        })
        .build()
}

pub struct Android {
    system: PluginHandle<Wry>,
    scanner: Option<Scanner>,
    app: tauri::AppHandle<Wry>,
    keychain: OnceLock<Arc<SystemKeychain>>,
    /// The locks reported that the app's lock has yet to hear of.
    unheard: Arc<Unheard>,
}

impl Android {
    /// Android's platform, or none when the app's Kotlin plugin did not
    /// register.
    pub fn new(app: &tauri::AppHandle<Wry>) -> Option<Self> {
        let system = app.try_state::<System>()?.0.clone();
        let scanner = app
            .try_state::<Scanner>()
            .map(|scanner| scanner.inner().clone());
        Some(Android {
            system,
            scanner,
            app: app.clone(),
            keychain: OnceLock::new(),
            unheard: Arc::default(),
        })
    }

    fn opened(&self) -> Result<&SystemKeychain, PlatformError> {
        self.keychain
            .get()
            .map(|keychain| &**keychain)
            .ok_or(PlatformError::Unavailable)
    }

    fn scanner(&self) -> Result<&Scanner, PlatformError> {
        self.scanner.as_ref().ok_or(PlatformError::Unavailable)
    }

    fn device(&self) -> Option<Device> {
        self.system.run_mobile_plugin("device", ()).ok()
    }

    fn state(&self) -> Option<Told> {
        self.system.run_mobile_plugin("state", ()).ok()
    }
}

/// What the Kotlin plugin says of the phone itself.
#[derive(Deserialize)]
struct Device {
    name: String,
    camera: bool,
    services: bool,
}

#[derive(Serialize)]
struct Shield {
    on: bool,
}

/// Gives the platform verifier the app's context, and checks its Kotlin
/// part is in the app, so a build without it fails here and not at the
/// first connection.
fn open_trust_store() -> Result<(), PlatformError> {
    use jni::objects::JObject;
    use jni::JavaVM;

    let context = ndk_context::android_context();
    // SAFETY: Tauri's runtime sets the VM and the application context
    // before the app's code runs, and keeps both for the process's life.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) };
    vm.attach_current_thread(|env| -> Result<(), jni::errors::Error> {
        // SAFETY: as above; the reference is a global one.
        let application = unsafe { JObject::from_raw(env, context.context().cast()) };
        trust_with_context(env, application)
    })
    .map_err(|error| {
        // A Java exception thrown inside is caught and cleared on the way
        // out of the attach, and arrives here as an error.
        PlatformError::Refused(format!("the trust store did not open: {error}"))
    })
}

pub(crate) fn trust_with_context(
    env: &mut jni::Env,
    application: jni::objects::JObject,
) -> Result<(), jni::errors::Error> {
    use jni::objects::JString;
    use jni::{jni_sig, jni_str};
    let loader = env
        .call_method(
            &application,
            jni_str!("getClassLoader"),
            jni_sig!(() -> java.lang.ClassLoader),
            &[],
        )?
        .l()?;
    let name: JString = env.new_string("org.rustls.platformverifier.CertificateVerifier")?;
    env.call_method(
        &loader,
        jni_str!("loadClass"),
        jni_sig!((java.lang.String) -> java.lang.Class),
        &[(&name).into()],
    )?;
    rustls_platform_verifier::android::init_with_env(env, application)
}

impl Platform for Android {
    fn open(&self) -> Result<(), PlatformError> {
        if self.keychain.get().is_none() {
            let keychain = {
                let context = ndk_context::android_context();
                // SAFETY: Tauri owns these references for the Activity lifetime.
                let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) };
                vm.attach_current_thread(|env| {
                    let application =
                        unsafe { jni::objects::JObject::from_raw(env, context.context().cast()) };
                    Ok::<_, jni::errors::Error>(SystemKeychain::open(env, &application))
                })
                .map_err(|_| PlatformError::Unavailable)?
                .map_err(refused)?
            };
            // A read shows the store and its Keystore key answer.
            keychain.get("phone-opened").map_err(refused)?;
            let _ = self.keychain.set(Arc::new(keychain));
        }
        open_trust_store()
    }

    fn no_backup_folder(&self) -> Result<std::path::PathBuf, PlatformError> {
        #[derive(Deserialize)]
        struct Folder {
            path: String,
        }
        let folder: Folder = self
            .system
            .run_mobile_plugin("noBackupFolder", ())
            .map_err(|e| PlatformError::Refused(e.to_string()))?;
        Ok(folder.path.into())
    }

    fn wrap(&self, key: &Zeroizing<Vec<u8>>) -> Result<Wrapped, PlatformError> {
        mobile::wrap(self.opened()?, key)
    }

    fn unwrap(&self, wrapped: &Wrapped) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        mobile::unwrap(self.opened()?, wrapped)
    }

    fn lock(&self) -> Lock {
        self.state().map_or(Lock::Locked, |told| lock(told.locked))
    }

    fn secured(&self) -> bool {
        self.state().is_some_and(|told| told.secured)
    }

    fn known_secured(&self) -> Option<bool> {
        self.state().map(|told| told.secured)
    }

    fn standing(&self) -> Standing {
        self.state().map_or(
            Standing {
                lock: Lock::Locked,
                secured: true,
            },
            |told| Standing {
                lock: lock(told.locked),
                secured: told.secured,
            },
        )
    }

    fn shield(&self, on: bool) {
        if let Err(error) = self.system.run_mobile_plugin::<()>("shield", Shield { on }) {
            eprintln!("chord-phone: the shield did not change: {error}");
        }
    }

    fn open_lock_settings(&self) -> Result<(), PlatformError> {
        self.system
            .run_mobile_plugin::<()>("openLockSettings", ())
            .map_err(|error| PlatformError::Refused(error.to_string()))
    }

    fn prompt(&self, reason: &str) -> Result<Prompted, PlatformError> {
        // The unlock that follows asks again.
        mobile::prompt(&self.app, reason).map(|answer| match answer {
            Prompted::Interrupted => Prompted::Cancelled,
            answer => answer,
        })
    }

    fn network(&self) -> Network {
        self.state().map_or(Network::Offline, |told| {
            network(told.online, told.metered, told.identity)
        })
    }

    fn follow(&self, heard: Heard) -> Result<(), PlatformError> {
        mobile::follow(&self.app, &self.system, &self.unheard, heard)
    }

    fn lock_unheard(&self) -> bool {
        self.unheard.any()
    }

    fn keychain(&self) -> Result<Arc<dyn Keychain>, PlatformError> {
        let keychain = self.keychain.get().ok_or(PlatformError::Unavailable)?;
        Ok(Arc::clone(keychain) as Arc<dyn Keychain>)
    }

    fn name(&self) -> String {
        self.device()
            .map(|device| device.name)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Android phone".to_string())
    }

    fn camera(&self) -> Camera {
        match self.device() {
            Some(device) if !device.camera => Camera::Missing,
            Some(device) if !device.services => Camera::NoServices,
            Some(_) if self.scanner.is_some() => Camera::Ready,
            _ => Camera::Missing,
        }
    }

    fn allow_camera(&self) -> Result<bool, PlatformError> {
        self.scanner()?.allow()
    }

    fn scan(&self) -> Result<Scanned, PlatformError> {
        self.scanner()?.scan()
    }

    fn settle_scan(&self) -> Result<(), PlatformError> {
        self.system
            .run_mobile_plugin::<()>("settleCamera", ())
            .map_err(|_| PlatformError::Refused("the camera provider did not settle".into()))?;
        self.scanner()?.put_away()
    }

    fn cancel_scan(&self) {
        if let Ok(scanner) = self.scanner() {
            scanner.cancel();
        }
    }
}
