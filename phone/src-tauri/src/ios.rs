//! What the iPhone provides, behind [`Platform`].
//!
//! Whether the phone is locked or has a passcode, the network, the phone's
//! name and the app's page in Settings come from the app's own Swift
//! plugin, `SystemPlugin`, and the prompt from the biometric plugin, which
//! allows the phone's passcode beside Face ID and Touch ID. The camera is
//! the barcode scanner's Swift plugin, which reads codes with iOS itself. TLS is checked
//! by the system's own trust evaluation, which needs nothing opened.
//!
//! iOS tells a suspended app nothing, so leaving the screen counts as the
//! phone locking, and the plugin asks everything again when the app is
//! back. An answer that is missing or uncertain reads as a locked phone.

use std::sync::{Arc, OnceLock};

use chord_link::account_store::Keychain;
use serde::Deserialize;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};
use zeroize::Zeroizing;

use crate::platform::{
    Camera, Heard, Lock, Network, Platform, PlatformError, Prompted, Scanned, Standing, Wrapped,
};
use crate::reports::{iphone::ToldByIphone, Unheard};
use crate::{
    ios_storage,
    mobile::{self, Scanner},
};

// Links the scanner's Swift, which only the app's own binding below calls.
use tauri_plugin_barcode_scanner as _;

tauri::ios_plugin_binding!(init_plugin_chord_system);
tauri::ios_plugin_binding!(init_plugin_barcode_scanner);

/// The app's Swift plugin, once it is registered.
struct System(PluginHandle<Wry>);

pub mod notices;

#[derive(Deserialize)]
struct Environment {
    sandbox: bool,
}

/// The plugin that registers the app's Swift plugin, and puts the page's
/// bridge on the window before the page loads.
pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("chord-system")
        .js_init_script(include_str!("iphone_bridge.js"))
        .setup(|app, api| {
            let handle = api.register_ios_plugin(init_plugin_chord_system)?;
            app.manage(System(handle));
            app.manage(notices::reports(app));
            Ok(())
        })
        .build()
}

/// The plugin that registers the barcode scanner's Swift plugin, which the
/// page has no permission to call.
pub fn scanner() -> TauriPlugin<Wry> {
    Builder::new("chord-scanner")
        .setup(|app, api| {
            let handle = api.register_ios_plugin(init_plugin_barcode_scanner)?;
            app.manage(Scanner(handle));
            Ok(())
        })
        .build()
}

pub struct Iphone {
    system: PluginHandle<Wry>,
    scanner: Scanner,
    app: AppHandle<Wry>,
    keychain: OnceLock<Arc<dyn Keychain>>,
    /// The locks reported that the app's lock has yet to hear of.
    unheard: Arc<Unheard>,
}

/// What the Swift plugin says of the phone itself.
#[derive(Deserialize)]
struct Device {
    name: String,
    camera: bool,
}

#[derive(Deserialize)]
struct Unlocked {
    waited: bool,
}

impl Iphone {
    /// The iPhone's platform, or none when the Swift plugins did not
    /// register.
    pub fn new(app: &AppHandle<Wry>) -> Option<Self> {
        Some(Iphone {
            system: app.try_state::<System>()?.0.clone(),
            scanner: app.try_state::<Scanner>()?.inner().clone(),
            app: app.clone(),
            keychain: OnceLock::new(),
            unheard: Arc::default(),
        })
    }

    fn opened(&self) -> Result<&Arc<dyn Keychain>, PlatformError> {
        self.keychain.get().ok_or(PlatformError::Unavailable)
    }

    /// Waits until the app is on the screen of an unlocked phone, and says
    /// whether it was not at first.
    fn unlocked(&self) -> Result<bool, PlatformError> {
        self.system
            .run_mobile_plugin::<Unlocked>("unlocked", ())
            .map(|unlocked| unlocked.waited)
            .map_err(|error| PlatformError::Refused(error.to_string()))
    }

    fn device(&self) -> Option<Device> {
        self.system.run_mobile_plugin("device", ()).ok()
    }

    fn state(&self) -> Option<ToldByIphone> {
        self.system.run_mobile_plugin("state", ()).ok()
    }
}

impl Platform for Iphone {
    /// iOS can start the app while the phone is locked, when the keychain
    /// cannot be read. This then waits for the phone to be unlocked, and
    /// the app says meanwhile that it is starting.
    fn open(&self) -> Result<(), PlatformError> {
        if self.keychain.get().is_none() {
            use chord_link::account_inbox::PushTarget;
            let environment = self
                .system
                .run_mobile_plugin::<Environment>("noticeEnvironment", ())
                .map_err(|_| PlatformError::Unavailable)?;
            let _ = notices::TARGET.set(if environment.sandbox {
                PushTarget::AppleSandbox
            } else {
                PushTarget::AppleProduction
            });
            let opened = ios_storage::open_unlocked(|| self.unlocked(), ios_storage::keychain)?;
            let _ = self.keychain.set(opened);
        }
        Ok(())
    }

    fn no_backup_folder(&self) -> Result<std::path::PathBuf, PlatformError> {
        ios_storage::no_backup_folder()
    }

    fn wrap(&self, key: &Zeroizing<Vec<u8>>) -> Result<Wrapped, PlatformError> {
        mobile::wrap(&**self.opened()?, key)
    }

    fn unwrap(&self, wrapped: &Wrapped) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        mobile::unwrap(&**self.opened()?, wrapped)
    }

    fn lock(&self) -> Lock {
        ToldByIphone::lock(self.state())
    }

    fn secured(&self) -> bool {
        self.known_secured() == Some(true)
    }

    fn known_secured(&self) -> Option<bool> {
        self.state()?.secured
    }

    fn standing(&self) -> Standing {
        ToldByIphone::standing(self.state())
    }

    /// An iPhone lets every app be photographed. The Swift plugin covers
    /// the page in the app switcher whether the app is open or not, so the
    /// lock has nothing to raise or lower.
    fn shield(&self, _on: bool) {}

    fn open_lock_settings(&self) -> Result<(), PlatformError> {
        self.system
            .run_mobile_plugin::<()>("openLockSettings", ())
            .map_err(|error| PlatformError::Refused(error.to_string()))
    }

    /// iOS cancels a prompt asked for before the app is active, as at a
    /// slow start.
    fn wait_to_prompt(&self) -> Result<bool, PlatformError> {
        self.unlocked()
    }

    fn prompt(&self, reason: &str) -> Result<Prompted, PlatformError> {
        mobile::prompt(&self.app, reason)
    }

    fn network(&self) -> Network {
        self.state().map_or(Network::Offline, |told| told.network())
    }

    fn follow(&self, heard: Heard) -> Result<(), PlatformError> {
        mobile::follow(&self.app, &self.system, &self.unheard, heard)
    }

    fn lock_unheard(&self) -> bool {
        self.unheard.any()
    }

    fn keychain(&self) -> Result<Arc<dyn Keychain>, PlatformError> {
        self.opened().map(Arc::clone)
    }

    fn name(&self) -> String {
        self.device()
            .map(|device| device.name)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "iPhone".to_string())
    }

    /// A simulator has no camera.
    fn camera(&self) -> Camera {
        match self.device() {
            Some(device) if device.camera => Camera::Ready,
            _ => Camera::Missing,
        }
    }

    fn allow_camera(&self) -> Result<bool, PlatformError> {
        self.scanner.allow()
    }

    fn scan(&self) -> Result<Scanned, PlatformError> {
        self.scanner.scan()
    }

    /// A cancel can end the scan while its camera is still on its way up. The
    /// scanner does both on the main thread in turn, so a second cancel comes
    /// after the camera and puts it away.
    fn settle_scan(&self) -> Result<(), PlatformError> {
        self.scanner.put_away()
    }

    fn cancel_scan(&self) {
        self.scanner.cancel();
    }
}
