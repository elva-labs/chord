//! Chord for phones.
//!
//! The app's commands sit over chord-link alone, the account, its keys and
//! the relay, and over what the phone's operating system provides, which
//! is behind the [`platform::Platform`] trait. Every command catches a
//! panic at its edge, so a fault in one answers the page with an error and
//! leaves the app running. Keys and tokens stay in Rust: no command
//! answers the page with one.

pub mod edge;
pub mod platform;
pub mod stage;

use std::sync::Arc;

use edge::{edge, Failure};
use platform::Platform;

/// What the commands share.
pub struct Phone {
    /// Not called yet: the pairing and the lock that use it build on it.
    pub platform: Arc<dyn Platform>,
}

/// The account service this build talks to.
#[tauri::command]
fn stage() -> Result<stage::Stage, Failure> {
    edge("stage", || Ok(stage::configured()))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    edge::log_panics_by_location();
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Phone {
            platform: Arc::new(platform::Unprovided),
        })
        .invoke_handler(tauri::generate_handler![stage])
        .run(tauri::generate_context!())
        .expect("the phone app could not start");
}
