//! The start of the app where a Chord under its earlier identifier was
//! used. To the system that was another app: it may still be open after an
//! update has put this one in its place, and what its window kept is in a
//! folder of its own.
//!
//! Both are looked at before anything else of the app starts. While the
//! earlier one is open this one says so and ends, since both would write
//! the same sessions and settings. What its window kept is then brought
//! over, as [`chord_core::migrate::window_data`] says, and where that
//! cannot be done the user chooses whether to open without it: a window
//! with nothing stored would show no projects and its settings as new.
//!
//! A debug build does neither, unless it is told to move an install: it
//! runs beside the installed app.

use std::path::PathBuf;
use std::thread::JoinHandle;

use chord_core::migrate::{self, window_data};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::local_daemon;

/// Why the app does not start.
pub enum Halt {
    /// The app under its earlier identifier is open.
    StillOpen,
    /// What its window kept could not be brought over, and why. The folder
    /// is the one this app's window keeps its storage in.
    NotBrought { error: String, kept: PathBuf },
}

/// Whether the earlier app is open, so this one must not start.
pub fn still_open() -> Option<Halt> {
    (migrate::on_start() && running()).then_some(Halt::StillOpen)
}

/// Brings what the earlier app's window kept over to the folder of
/// `identifier`, when that has not been done. It has to come before the
/// web view opens the folder.
pub fn bring_window_data(identifier: &str) -> Option<Halt> {
    if !migrate::on_start() {
        return None;
    }
    let home = chord_core::api::home_directory()?;
    let folders = web_view_folders()?;
    let kept = folders.join(identifier);
    let earlier = folders.join(window_data::EARLIER_IDENTIFIER);
    let error = window_data::run(&home, &earlier, &kept).err()?;
    eprintln!("bringing over what the window kept: {error}");
    Some(Halt::NotBrought { error, kept })
}

/// Says why the app does not start, in a dialog with no window behind it,
/// and ends or, where the user would rather go on without what the window
/// kept, starts again. `moved` is how the move of an install from before
/// Chord went, when this start made one: the next start may find it made
/// and say nothing of it, so its error is said here first, and the daemon its
/// renamed entries run is put in place before the app ends.
pub fn say(halt: Halt, moved: Option<Result<(), String>>, mut context: tauri::Context) {
    context.config_mut().app.windows.clear();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            let daemon = moved.is_some().then(|| place_daemon(&handle));
            let ask = move || halt_dialog(handle, halt, daemon);
            match moved {
                Some(Err(error)) => crate::move_failed(app.handle(), &error).show(move |_| ask()),
                _ => ask(),
            }
            Ok(())
        })
        .build(context)
        .expect("error while building tauri application")
        .run(|_, _| {});
}

/// Puts the daemon in place on a thread of its own, since it may wait for
/// another process that does.
fn place_daemon(app: &AppHandle) -> JoinHandle<()> {
    let resources = app.path().resource_dir().ok();
    std::thread::spawn(move || {
        let Some(home) = chord_core::api::home_directory() else {
            return;
        };
        if let Err(error) = local_daemon::ensure_local_daemon(&home, resources.as_deref()) {
            eprintln!("putting the daemon in place: {error}");
        }
    })
}

/// Shows why the app does not start, and ends it or starts it again once
/// the user has answered and `daemon` is done.
fn halt_dialog(handle: AppHandle, halt: Halt, daemon: Option<JoinHandle<()>>) {
    let app = handle.clone();
    let placed = move || {
        if let Some(daemon) = daemon {
            let _ = daemon.join();
        }
    };
    match halt {
        Halt::StillOpen => app
            .dialog()
            .message("The app that was here before the update is still running, as Chord or under its earlier name, Agent Workbench. Both would use the same sessions and settings. Quit it, then open Chord again.")
            .title("An earlier Chord or Agent Workbench is still open")
            .kind(MessageDialogKind::Warning)
            .show(move |_| {
                placed();
                handle.exit(0)
            }),
        Halt::NotBrought { error, kept } => app
            .dialog()
            .message(format!(
                "Chord could not bring over what its window kept before the update: your open projects, session names and look. Nothing is lost: it is still where it was.\n\nQuit and open Chord again to try once more, or open it without them, which is not asked again.\n\n{error}."
            ))
            .title("Moving what the window kept")
            .kind(MessageDialogKind::Warning)
            // Closing the dialog is the second answer.
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Open Without Them".into(),
                "Quit".into(),
            ))
            .show(move |without| {
                placed();
                if !without {
                    handle.exit(0);
                } else if let Err(error) = window_data::settle(&kept) {
                    eprintln!("opening without what the window kept: {error}");
                    handle.exit(1);
                } else {
                    handle.request_restart();
                }
            }),
    }
}

/// The folder the system's web view keeps a folder for each identifier in.
/// On macOS WebKit chooses it, from the user's home as the system knows it.
#[cfg(target_os = "macos")]
fn web_view_folders() -> Option<PathBuf> {
    let home = objc2_foundation::NSHomeDirectory().to_string();
    Some(PathBuf::from(home).join("Library/WebKit"))
}

/// Elsewhere Tauri names the folder, under the user's local data.
#[cfg(not(target_os = "macos"))]
fn web_view_folders() -> Option<PathBuf> {
    dirs::data_local_dir()
}

#[cfg(target_os = "macos")]
fn running() -> bool {
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;
    let identifier = NSString::from_str(window_data::EARLIER_IDENTIFIER);
    !NSRunningApplication::runningApplicationsWithBundleIdentifier(&identifier).is_empty()
}

/// The name on the session bus that a running app owns, so that a second
/// launch finds it. Without a bus none can be found.
#[cfg(target_os = "linux")]
fn running() -> bool {
    let name = format!("{}.SingleInstance", window_data::EARLIER_IDENTIFIER);
    let asked: zbus::Result<bool> = zbus::block_on(async {
        let connection = zbus::Connection::session().await?;
        let bus = zbus::fdo::DBusProxy::new(&connection).await?;
        Ok(bus.name_has_owner(name.as_str().try_into()?).await?)
    });
    asked.unwrap_or(false)
}

/// The window a running app makes to hear of a second launch.
#[cfg(windows)]
fn running() -> bool {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    let class = HSTRING::from(format!("{}-sic", window_data::EARLIER_IDENTIFIER));
    let name = HSTRING::from(format!("{}-siw", window_data::EARLIER_IDENTIFIER));
    unsafe { FindWindowW(&class, &name) }.is_ok_and(|window| !window.is_invalid())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn running() -> bool {
    false
}
