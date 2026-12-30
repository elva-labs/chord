//! What the Android and iPhone platforms do alike, through the app's own
//! plugin on each, the biometric plugin and the barcode scanner.

use std::sync::{mpsc, Arc};
use std::time::Duration;

use chord_link::account_store::{Keychain, KeychainError};
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::PluginHandle;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_biometric::{AuthOptions, BiometricExt};
use zeroize::Zeroizing;

use crate::platform::{Heard, PlatformError, Prompted, Scanned, Wrapped};
use crate::reports::{kept_name, prompted, Report, Reported, Unheard};

#[derive(Serialize)]
struct Follow {
    channel: Channel<serde_json::Value>,
    #[cfg(target_os = "android")]
    direct: bool,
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
fn uncover(app: &AppHandle<Wry>, system: &PluginHandle<Wry>, cover: i32) {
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

/// Follows what the app's plugin reports. The plugin reports on the main
/// thread, which every call into the plugin waits on, so the reports are
/// handed to a thread of their own and `heard` is never called on the main
/// thread. `unheard` counts the locks between the two. A cover is lifted
/// from another thread, so waiting on the page holds no change back.
pub(crate) fn follow(
    app: &AppHandle<Wry>,
    system: &PluginHandle<Wry>,
    unheard: &Arc<Unheard>,
    heard: Heard,
) -> Result<(), PlatformError> {
    let (send, reports) = mpsc::channel::<Report>();
    let (app, lifting) = (app.clone(), system.clone());
    let (arriving, hearing) = (unheard.clone(), unheard.clone());
    std::thread::spawn(move || {
        for report in reports {
            match report {
                Report::Change(change) => {
                    heard(change);
                    hearing.heard(change);
                }
                Report::Settled(cover) => {
                    let (app, system) = (app.clone(), lifting.clone());
                    std::thread::spawn(move || uncover(&app, &system, cover));
                }
            }
        }
    });
    #[cfg(target_os = "android")]
    let direct = crate::background_android::APP.get();
    let channel = Channel::new(move |body| {
        if let InvokeResponseBody::Json(json) = body {
            #[cfg(target_os = "android")]
            if let Some(handle) = direct {
                use chord_link::relay_client::Event;
                #[derive(serde::Deserialize)]
                #[serde(tag = "kind", rename_all = "camelCase")]
                enum DirectReport {
                    Viewing { device: String },
                    LocalNetwork,
                    LocalGrant,
                }
                if let Ok(local) = serde_json::from_str::<DirectReport>(&json) {
                    handle
                        .state::<crate::sessions::Sessions>()
                        .direct(match local {
                            DirectReport::Viewing { device } => Event::Viewing(device.parse().ok()),
                            DirectReport::LocalNetwork => Event::LocalNetwork,
                            DirectReport::LocalGrant => Event::LocalGrant,
                        });
                    return Ok(());
                }
            }
            match serde_json::from_str::<Reported>(&json) {
                Ok(reported) => {
                    let report = reported.into();
                    arriving.arrived(&report);
                    let _ = send.send(report);
                }
                Err(error) => eprintln!("chord-phone: an unknown change: {error}"),
            }
        }
        Ok(())
    });
    system
        .run_mobile_plugin::<()>(
            "follow",
            Follow {
                channel,
                #[cfg(target_os = "android")]
                direct: chord_link::relay::direct::driver::ENABLED,
            },
        )
        .map_err(|error| PlatformError::Refused(error.to_string()))
}

/// Shows the system's prompt, which takes the phone's code beside a
/// fingerprint or face. Only its own word that the person passed counts.
pub(crate) fn prompt(app: &AppHandle<Wry>, reason: &str) -> Result<Prompted, PlatformError> {
    let options = AuthOptions {
        allow_device_credential: true,
        title: Some(reason.to_string()),
        confirmation_required: Some(false),
        ..AuthOptions::default()
    };
    match app.biometric().authenticate(reason.to_string(), options) {
        Ok(()) => Ok(Prompted::Passed),
        Err(tauri_plugin_biometric::Error::PluginInvoke(PluginInvokeError::InvokeRejected(
            rejected,
        ))) => Ok(prompted(
            rejected.code.as_deref(),
            rejected.message.as_deref(),
        )),
        Err(error) => Err(PlatformError::Refused(error.to_string())),
    }
}

/// The store's refusal in its own words, which never hold an item's bytes.
pub(crate) fn refused(error: KeychainError) -> PlatformError {
    PlatformError::Refused(error.to_string())
}

/// Keeps a device key in the keychain under a random name, which is all
/// the wrapped key holds.
pub(crate) fn wrap(
    keychain: &dyn Keychain,
    key: &Zeroizing<Vec<u8>>,
) -> Result<Wrapped, PlatformError> {
    let mut name = [0u8; 16];
    getrandom::fill(&mut name).map_err(|_| PlatformError::Refused("no random bytes".into()))?;
    let wrapped = Wrapped(name.to_vec());
    keychain.set(&kept_name(&wrapped), key).map_err(refused)?;
    Ok(wrapped)
}

pub(crate) fn unwrap(
    keychain: &dyn Keychain,
    wrapped: &Wrapped,
) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
    keychain
        .get(&kept_name(wrapped))
        .map_err(refused)?
        .ok_or(PlatformError::KeyGone)
}

/// The barcode scanner's own plugin, once it is registered. The app calls it
/// itself rather than through the scanner's Tauri plugin, so what it reads
/// comes to the app's Rust and never to the page, which has no permission to
/// call it. It shows the camera behind the page, which it makes transparent.
#[derive(Clone)]
pub(crate) struct Scanner(pub PluginHandle<Wry>);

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

impl Scanner {
    /// Asks for the camera unless the person has answered before, and says
    /// whether the app may use it.
    pub(crate) fn allow(&self) -> Result<bool, PlatformError> {
        let asked: Permissions = self
            .0
            .run_mobile_plugin("requestPermissions", ())
            .map_err(|_| PlatformError::Refused("the camera's permission was not asked".into()))?;
        Ok(asked.camera == "granted")
    }

    /// The scanner's answer carries what it read; it is never logged.
    pub(crate) fn scan(&self) -> Result<Scanned, PlatformError> {
        let options = ScanOptions {
            formats: ["QR_CODE"],
            windowed: true,
        };
        match self.0.run_mobile_plugin::<Read>("scan", options) {
            Ok(read) => Ok(Scanned::Read(Zeroizing::new(read.content))),
            Err(PluginInvokeError::InvokeRejected(rejected))
                if rejected.message.as_deref() == Some("cancelled") =>
            {
                Ok(Scanned::Cancelled)
            }
            Err(_) => Err(PlatformError::Refused("the scanner did not scan".into())),
        }
    }

    /// Puts the camera away and says whether it did.
    pub(crate) fn put_away(&self) -> Result<(), PlatformError> {
        self.0
            .run_mobile_plugin::<()>("cancel", ())
            .map_err(|_| PlatformError::Refused("the camera did not close".into()))
    }

    pub(crate) fn cancel(&self) {
        if self.put_away().is_err() {
            eprintln!("chord-phone: the camera was not put away");
        }
    }
}
