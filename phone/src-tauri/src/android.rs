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
//! registers and calls itself rather than through the scanner's Tauri
//! plugin, so what it reads comes to the app's Rust and never to the page.
//! It shows the camera behind the page, which it makes transparent, and
//! needs Google services for its reader.

use std::sync::{mpsc, Arc, OnceLock};
use std::time::Duration;

use crate::stores_android::Stores as SystemKeychain;
use chord_link::account_store::{Keychain, KeychainError};
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{Manager, Wry};
use tauri_plugin_biometric::{AuthOptions, Biometric, BiometricExt};
use zeroize::Zeroizing;

use crate::platform::{
    Camera, Heard, Lock, Network, Platform, PlatformError, Prompted, Scanned, Standing, Wrapped,
};
use crate::reports::{kept_name, lock, network, prompted, Report, Reported, Told};

/// The app's Kotlin plugin, once it is registered.
struct System(PluginHandle<Wry>);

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

/// The barcode scanner's Kotlin plugin, once it is registered.
struct Scanner(PluginHandle<Wry>);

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
    scanner: Option<PluginHandle<Wry>>,
    app: tauri::AppHandle<Wry>,
    keychain: OnceLock<Arc<SystemKeychain>>,
}

impl Android {
    /// Android's platform, or none when the app's Kotlin plugin did not
    /// register.
    pub fn new(app: &tauri::AppHandle<Wry>) -> Option<Self> {
        let system = app.try_state::<System>()?.0.clone();
        let scanner = app.try_state::<Scanner>().map(|scanner| scanner.0.clone());
        Some(Android {
            system,
            scanner,
            app: app.clone(),
            keychain: OnceLock::new(),
        })
    }

    fn opened(&self) -> Result<&SystemKeychain, PlatformError> {
        self.keychain
            .get()
            .map(|keychain| &**keychain)
            .ok_or(PlatformError::Unavailable)
    }

    fn device(&self) -> Option<Device> {
        self.system.run_mobile_plugin("device", ()).ok()
    }

    fn state(&self) -> Option<Told> {
        self.system.run_mobile_plugin("state", ()).ok()
    }
}

#[derive(Serialize)]
struct Follow {
    channel: Channel<serde_json::Value>,
}

/// What the Kotlin plugin says of the phone itself.
#[derive(Deserialize)]
struct Device {
    name: String,
    camera: bool,
    services: bool,
}

/// What the scanner says of the camera's permission.
#[derive(Deserialize)]
struct Permissions {
    camera: String,
}

#[derive(Serialize)]
struct ScanOptions {
    formats: [&'static str; 1],
    windowed: bool,
}

/// What the scanner read. Only its content is taken.
#[derive(Deserialize)]
struct Read {
    content: String,
}

#[derive(Serialize)]
struct Shield {
    on: bool,
}

#[derive(Serialize)]
struct Uncover {
    cover: i32,
}

/// How long the page has to hear what it was told before its cover goes
/// all the same: the lock has closed by then, and a page that does not
/// answer, as one being loaded, must not stay covered.
const HEARD_WITHIN: Duration = Duration::from_secs(2);

/// Has the plugin lift the app's cover with this number, once the page has
/// heard the events sent to it before. The script runs behind theirs,
/// since all of them reach the page in the order they are sent.
fn uncover(app: &tauri::AppHandle<Wry>, system: &PluginHandle<Wry>, cover: i32) {
    if let Some(page) = app.get_webview_window("main") {
        let (answer, answered) = mpsc::channel();
        let asked = page.eval_with_callback("null", move |_| {
            let _ = answer.send(());
        });
        if asked.is_ok() {
            let _ = answered.recv_timeout(HEARD_WITHIN);
        }
    }
    if let Err(error) = system.run_mobile_plugin::<()>("uncover", Uncover { cover }) {
        eprintln!("chord-phone: the cover did not lift: {error}");
    }
}

/// The store's refusal in its own words, which never hold an item's bytes.
fn refused(error: KeychainError) -> PlatformError {
    PlatformError::Refused(error.to_string())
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
        let mut name = [0u8; 16];
        getrandom::fill(&mut name).map_err(|_| PlatformError::Refused("no random bytes".into()))?;
        let wrapped = Wrapped(name.to_vec());
        self.opened()?
            .set(&kept_name(&wrapped), key)
            .map_err(refused)?;
        Ok(wrapped)
    }

    fn unwrap(&self, wrapped: &Wrapped) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        self.opened()?
            .get(&kept_name(wrapped))
            .map_err(refused)?
            .ok_or(PlatformError::KeyGone)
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
        let biometric: &Biometric<Wry> = self.app.biometric();
        let options = AuthOptions {
            allow_device_credential: true,
            title: Some(reason.to_string()),
            confirmation_required: Some(false),
            ..AuthOptions::default()
        };
        match biometric.authenticate(reason.to_string(), options) {
            Ok(()) => Ok(Prompted::Passed),
            Err(tauri_plugin_biometric::Error::PluginInvoke(
                tauri::plugin::mobile::PluginInvokeError::InvokeRejected(rejected),
            )) => Ok(prompted(rejected.code.as_deref())),
            Err(error) => Err(PlatformError::Refused(error.to_string())),
        }
    }

    fn network(&self) -> Network {
        self.state().map_or(Network::Offline, |told| {
            network(told.online, told.metered, told.identity)
        })
    }

    /// The plugin reports on Android's main thread, which every call into
    /// the plugin waits on, so the reports are handed to a thread of their
    /// own and `heard` is never called on the main thread. A cover is
    /// lifted from another thread, so waiting on the page holds no change
    /// back.
    fn follow(&self, heard: Heard) -> Result<(), PlatformError> {
        let (send, reports) = mpsc::channel::<Report>();
        let (app, system) = (self.app.clone(), self.system.clone());
        std::thread::spawn(move || {
            for report in reports {
                match report {
                    Report::Change(change) => heard(change),
                    Report::Settled(cover) => {
                        let (app, system) = (app.clone(), system.clone());
                        std::thread::spawn(move || uncover(&app, &system, cover));
                    }
                }
            }
        });
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Json(json) = body {
                match serde_json::from_str::<Reported>(&json) {
                    Ok(reported) => {
                        let _ = send.send(reported.into());
                    }
                    Err(error) => eprintln!("chord-phone: an unknown change: {error}"),
                }
            }
            Ok(())
        });
        self.system
            .run_mobile_plugin::<()>("follow", Follow { channel })
            .map_err(|error| PlatformError::Refused(error.to_string()))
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
        let scanner = self.scanner.as_ref().ok_or(PlatformError::Unavailable)?;
        let asked: Permissions = scanner
            .run_mobile_plugin("requestPermissions", ())
            .map_err(|_| PlatformError::Refused("the camera's permission was not asked".into()))?;
        Ok(asked.camera == "granted")
    }

    /// The scanner's answer carries what it read; it is never logged.
    fn scan(&self) -> Result<Scanned, PlatformError> {
        let scanner = self.scanner.as_ref().ok_or(PlatformError::Unavailable)?;
        let options = ScanOptions {
            formats: ["QR_CODE"],
            windowed: true,
        };
        match scanner.run_mobile_plugin::<Read>("scan", options) {
            Ok(read) => Ok(Scanned::Read(Zeroizing::new(read.content))),
            Err(tauri::plugin::mobile::PluginInvokeError::InvokeRejected(rejected))
                if rejected.message.as_deref() == Some("cancelled") =>
            {
                Ok(Scanned::Cancelled)
            }
            Err(_) => Err(PlatformError::Refused("the scanner did not scan".into())),
        }
    }

    fn settle_scan(&self) -> Result<(), PlatformError> {
        self.system
            .run_mobile_plugin::<()>("settleCamera", ())
            .map_err(|_| PlatformError::Refused("the camera provider did not settle".into()))?;
        self.scanner
            .as_ref()
            .ok_or(PlatformError::Unavailable)?
            .run_mobile_plugin::<()>("cancel", ())
            .map_err(|_| PlatformError::Refused("the camera did not close".into()))
    }

    fn cancel_scan(&self) {
        if let Some(scanner) = &self.scanner {
            if scanner.run_mobile_plugin::<()>("cancel", ()).is_err() {
                eprintln!("chord-phone: the camera was not put away");
            }
        }
    }
}
