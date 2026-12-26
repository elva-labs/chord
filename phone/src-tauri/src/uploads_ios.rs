//! The iPhone's own uploads, made by the app's Swift plugin `UploadsPlugin`.

use std::sync::{Arc, OnceLock};

use chord_link::account_signin::http::Ureq;
use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};

use crate::ios_storage;
use crate::uploads::{ByIphone, Found, Start, Told, Until, Uploads};

tauri::ios_plugin_binding!(init_plugin_chord_uploads);

/// The Swift plugin, which the page has no permission to call.
struct Plugin(PluginHandle<Wry>);

/// Registers the Swift plugin, which takes its place in the app's delegate
/// before iOS tells that why it started the app.
pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("chord-uploads")
        .setup(|app, api| {
            let handle = api.register_ios_plugin(init_plugin_chord_uploads)?;
            app.manage(Plugin(handle));
            Ok(())
        })
        .build()
}

#[derive(Serialize)]
struct Follow {
    channel: Channel,
}

#[derive(Serialize)]
struct Cancel {
    /// None for all.
    tags: Option<Vec<String>>,
}

impl Uploads for PluginHandle<Wry> {
    fn start(&self, start: Start) -> bool {
        let started = self.run_mobile_plugin::<()>("start", start);
        if started.is_err() {
            // Its reason may name the address, which is a credential.
            eprintln!("chord-phone: iOS did not take an upload");
        }
        started.is_ok()
    }

    fn cancel(&self, tags: Vec<String>) {
        let tags = Some(tags);
        let _ = self.run_mobile_plugin::<()>("cancel", Cancel { tags });
    }

    fn cancel_all(&self) {
        let _ = self.run_mobile_plugin::<()>("cancel", Cancel { tags: None });
    }

    fn rest(&self, until: Until) {
        let _ = self.run_mobile_plugin::<()>("rest", until);
    }
}

/// Has iOS send the sealed messages from here on. It opens no key and waits
/// for no unlocking: iOS may have started the app for this alone.
pub fn begin(app: &AppHandle<Wry>) -> Result<(), String> {
    let Some(issuer) = crate::stage::configured().issuer else {
        return Ok(());
    };
    let within = ios_storage::no_backup_folder().map_err(|error| error.to_string())?;
    let account = crate::data_folder(app).ok_or("the app has no folder")?;
    let plugin = app
        .try_state::<Plugin>()
        .ok_or("the uploads did not register")?;
    let plugin = plugin.0.clone();
    let hearing: Arc<OnceLock<Arc<ByIphone>>> = Arc::default();
    let heard = Arc::clone(&hearing);
    let (told, tells) = std::sync::mpsc::channel::<Told>();
    let channel = Channel::new(move |body| {
        if let InvokeResponseBody::Json(json) = body {
            match serde_json::from_str(&json) {
                Ok(one) => _ = told.send(one),
                Err(_) => eprintln!("chord-phone: iOS told something unknown of an upload"),
            }
        }
        Ok(())
    });
    let app = app.clone();
    // The plugin answers on another thread, once iOS has listed what it has.
    std::thread::spawn(move || {
        let followed = plugin.run_mobile_plugin::<Found>("follow", Follow { channel });
        let Ok(found) = followed else {
            eprintln!("chord-phone: iOS did not list its uploads");
            return;
        };
        let by = ByIphone::new(
            crate::mail::folder(&within),
            issuer,
            Arc::new(plugin),
            found,
            Arc::new(Ureq::new()),
            move || crate::pairing::leaving(&account),
            crate::mail::now_millis,
        );
        let _ = heard.set(Arc::clone(&by));
        let giving = Arc::clone(&by);
        let mail = Arc::clone(&app.state::<crate::sessions::Sessions>().mail);
        mail.hand_over_by(Box::new(move || giving.hand(false)));
        // The session can finish tasks while follow is listing them.
        for one in tells.try_iter() {
            by.told(one);
        }
        by.begin();
        for one in tells {
            by.told(one);
        }
    });
    Ok(())
}
