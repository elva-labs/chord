//! The welcome and About, each a small window of its own.
//!
//! The welcome says what the app found on the machine: an agent, one of
//! which it needs, and git. It opens in place of the main window at the
//! first launch, and at any later launch that finds no agent on the PATH,
//! and the main window shows only once the welcome is gone through.
//!
//! In a build that shows the Chord account, the welcome at launch also
//! asks the user to sign in until the ask is answered, by signing in or by
//! putting it off. A machine that went through the welcome before the ask
//! existed is shown it once more, at a launch that finds an agent, over the
//! main window once the keychain says the machine is signed out; closing
//! that window puts the ask off as Not now does. A machine signed in
//! already, or whose keychain cannot be read, is not asked.
//! Closing the welcome before it is gone through quits the app the way
//! Quit does, asking first when work would be lost. Settings and the
//! palette open it again over the main window, with the checks alone.
//!
//! The account shows in a build made with `VITE_CHORD_ACCOUNT=1`. The
//! window also shows it in a dev build, but the reopening for the ask
//! looks at the flag alone, so it is tried in a build made with the flag.
//!
//! About shows the mark, the version and the project's page. It opens from
//! About in the app menu on macOS and from the popup elsewhere.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use chord_core::account_here::Standing;
use chord_core::Core;
use tauri::{
    AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window,
    WindowEvent,
};

pub const WELCOME: &str = "welcome";
pub const ABOUT: &str = "about";
const MAIN: &str = "main";

/// Whether this build shows the Chord account: one built with
/// `VITE_CHORD_ACCOUNT=1`, as the window's own builds are.
fn account_wanted() -> bool {
    option_env!("VITE_CHORD_ACCOUNT") == Some("1")
}

/// How long a launch looks for the keychain to say whether the machine is
/// signed in, while the main window shows, before it gives the ask up
/// until the next launch.
const ACCOUNT_READ: Duration = Duration::from_secs(10);

/// The welcome open now was opened for the account's ask alone.
static ASK_OPEN: AtomicBool = AtomicBool::new(false);

/// Why the welcome opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening {
    /// The first launch.
    Welcome,
    /// The user asked for it, from Settings or the palette: the checks
    /// alone, without the account's ask.
    Shown,
    /// A later launch that finds no agent: the checks show at once,
    /// without the animation.
    Again,
    /// A later launch that found an agent, for the account's ask alone.
    Ask,
}

/// The welcome's page for `opening`. An opening at launch carries `ask`
/// while the account's ask is due; the window shows it only in a build
/// that shows the account.
fn welcome_url(opening: Opening, ask_due: bool) -> String {
    let mut asked = Vec::new();
    if opening == Opening::Again {
        asked.push("again");
    }
    if opening == Opening::Ask || (ask_due && opening != Opening::Shown) {
        asked.push("ask");
    }
    if opening == Opening::Ask {
        asked.push("new");
    }
    if asked.is_empty() {
        "welcome".to_string()
    } else {
        format!("welcome?{}", asked.join("&"))
    }
}

/// Opens the welcome, or brings it forward when it is open.
pub fn open_welcome<R: Runtime>(app: &AppHandle<R>, opening: Opening) {
    if let Some(window) = app.get_webview_window(WELCOME) {
        let _ = window.set_focus();
        return;
    }
    let ask_due = chord_core::api::home_directory()
        .as_deref()
        .is_some_and(chord_core::setup::ask_due);
    let url = welcome_url(opening, ask_due);
    let (width, height) = (440.0, 460.0);
    let builder = WebviewWindowBuilder::new(app, WELCOME, WebviewUrl::App(url.into()))
        .title("Welcome to Chord")
        .inner_size(width, height)
        .resizable(false)
        .maximizable(false)
        .focused(true);
    let builder = match over_main(app, width, height).filter(|_| opening == Opening::Ask) {
        Some((x, y)) => builder.position(x, y),
        None => builder.center(),
    };
    match small(builder).build() {
        Ok(_) => ASK_OPEN.store(opening == Opening::Ask, Ordering::SeqCst),
        Err(error) => {
            eprintln!("welcome: {error}");
            show_main(app);
        }
    }
}

/// Opens About over the main window, or brings it forward when it is open.
pub fn open_about<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(ABOUT) {
        let _ = window.set_focus();
        return;
    }
    let (width, height) = (300.0, 318.0);
    let builder = WebviewWindowBuilder::new(app, ABOUT, WebviewUrl::App("about".into()))
        .title("About Chord")
        .inner_size(width, height)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .focused(true);
    let builder = match over_main(app, width, height) {
        Some((x, y)) => builder.position(x, y),
        None => builder.center(),
    };
    if let Err(error) = small(builder).build() {
        eprintln!("about: {error}");
    }
}

/// On macOS the title bar is drawn over the page, which leaves room for the
/// window's controls; elsewhere the system draws it.
fn small<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true);
    builder
}

/// Where a window of `width` by `height` sits centred over the main window,
/// in logical points, when the main window is showing.
fn over_main<R: Runtime>(app: &AppHandle<R>, width: f64, height: f64) -> Option<(f64, f64)> {
    let main = main_window(app).filter(|main| main.is_visible().unwrap_or(false))?;
    let scale = main.scale_factor().ok()?;
    let position = main.outer_position().ok()?.to_logical::<f64>(scale);
    let size = main.outer_size().ok()?.to_logical::<f64>(scale);
    Some((
        position.x + (size.width - width) / 2.0,
        position.y + (size.height - height) / 2.0,
    ))
}

/// The main window. It is looked up as a window rather than a webview
/// window: a browser tab is a webview of its own inside it, and Tauri finds
/// no webview window under a label whose window holds a webview of another.
pub fn main_window<R: Runtime>(app: &AppHandle<R>) -> Option<Window<R>> {
    app.get_window(MAIN)
}

/// Whether the main window is showing; it is hidden while the welcome
/// stands in for it.
pub fn main_shown<R: Runtime>(app: &AppHandle<R>) -> bool {
    main_window(app).is_some_and(|main| main.is_visible().unwrap_or(false))
}

/// The welcome or About, when one of them has the focus.
pub fn small_in_front<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    [WELCOME, ABOUT]
        .into_iter()
        .filter_map(|label| app.get_webview_window(label))
        .find(|window| window.is_focused().unwrap_or(false))
}

fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(main) = main_window(app) {
        let _ = main.show();
        let _ = main.set_focus();
    }
}

/// Shows the welcome at the first launch, and at a later one that finds no
/// agent on the PATH, in place of the main window; the main window shows
/// otherwise, with the account's ask over it once the keychain says the
/// machine is signed out. Looking runs no program, but it waits on the
/// login shell's environment, so it runs aside while the main window loads
/// unseen, and the ask waits on the keychain after the main window shows.
pub fn at_launch<R: Runtime>(app: &AppHandle<R>) {
    let due = chord_core::api::home_directory()
        .as_deref()
        .is_some_and(chord_core::setup::welcome_due);
    if due {
        open_welcome(app, Opening::Welcome);
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if !app.state::<Arc<Core>>().agent_on_path() {
            open_welcome(&app, Opening::Again);
            return;
        }
        show_main(&app);
        if ask_opens(&app) && app.get_webview_window(WELCOME).is_none() {
            open_welcome(&app, Opening::Ask);
        }
    });
}

/// Whether the account's ask opens the welcome at a launch that found an
/// agent: in a build that shows the account, while the ask is due, on a
/// machine the keychain says is signed out. A machine found signed in has
/// the ask noted as answered; one whose keychain cannot be used or read,
/// or is not read in time, is not asked at this launch.
fn ask_opens<R: Runtime>(app: &AppHandle<R>) -> bool {
    if !account_wanted() {
        return false;
    }
    let Some(home) = chord_core::api::home_directory() else {
        return false;
    };
    if !chord_core::setup::ask_due(&home) {
        return false;
    }
    let Some(core) = app.try_state::<Arc<Core>>() else {
        return false;
    };
    let Ok(account) = core.account() else {
        return false;
    };
    let started = Instant::now();
    loop {
        match account.standing() {
            Standing::SignedOut => return true,
            Standing::SignedIn => {
                chord_core::setup::ask_answered(&home);
                return false;
            }
            Standing::NoKeychain | Standing::Unreadable => return false,
            Standing::Unread if started.elapsed() >= ACCOUNT_READ => return false,
            Standing::Unread => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Closing the welcome opened for the account's ask puts the ask off, as
/// Not now does. Closing the welcome before it is gone through quits the
/// app, and closing the main window closes the small ones with it, so the
/// app ends then too.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if !matches!(event, WindowEvent::Destroyed) {
        return;
    }
    let app = window.app_handle();
    match window.label() {
        WELCOME if ASK_OPEN.swap(false, Ordering::SeqCst) => {
            if let Some(home) = chord_core::api::home_directory() {
                chord_core::setup::ask_answered(&home);
            }
            show_main(app);
        }
        WELCOME if !main_shown(app) => crate::leaving::quit(app),
        MAIN => {
            for label in [WELCOME, ABOUT] {
                if let Some(small) = app.get_webview_window(label) {
                    let _ = small.close();
                }
            }
        }
        _ => {}
    }
}

/// The welcome is gone through: it is noted as seen, with the account's
/// ask as answered when `answered`, and the main window takes its place.
/// With `motion`, on macOS, the two windows cross-fade:
/// the welcome fades out over the first part while the main window fades
/// in. Elsewhere, and without motion, they swap at once.
#[tauri::command]
pub async fn welcome_continue(app: AppHandle, motion: Option<bool>, answered: Option<bool>) {
    // The way on says itself whether the ask is answered; closing the
    // window after it does not.
    ASK_OPEN.store(false, Ordering::SeqCst);
    if let Some(home) = chord_core::api::home_directory() {
        chord_core::setup::welcome_seen(&home);
        if answered.unwrap_or(false) {
            chord_core::setup::ask_answered(&home);
        }
    }
    #[cfg(target_os = "macos")]
    if motion.unwrap_or(false) {
        if let Some(welcome) = app.get_webview_window(WELCOME) {
            cross_fade(&app, welcome);
            return;
        }
    }
    let _ = motion;
    show_main(&app);
    if let Some(welcome) = app.get_webview_window(WELCOME) {
        let _ = welcome.close();
    }
}

/// How long the welcome takes to fade out, and the main window to fade in.
#[cfg(target_os = "macos")]
const FADE_OUT: std::time::Duration = std::time::Duration::from_millis(150);
#[cfg(target_os = "macos")]
const FADE_IN: std::time::Duration = std::time::Duration::from_millis(400);

/// Fades the welcome out and the main window in, then closes the welcome.
/// A main window already showing stays as it is.
#[cfg(target_os = "macos")]
fn cross_fade(app: &AppHandle, welcome: WebviewWindow) {
    let main = main_window(app);
    let fade_main = main.as_ref().filter(|_| !main_shown(app)).cloned();
    if let Some(main) = &fade_main {
        let shown = main.clone();
        let _ = main.run_on_main_thread(move || {
            set_alpha(&shown, 0.0);
            let _ = shown.show();
            let _ = shown.set_focus();
        });
    } else if let Some(main) = &main {
        let _ = main.set_focus();
    }
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        loop {
            let t = started.elapsed();
            let out = (t.as_secs_f64() / FADE_OUT.as_secs_f64()).min(1.0);
            let into = (t.as_secs_f64() / FADE_IN.as_secs_f64()).min(1.0);
            let (welcome_step, main_step) = (welcome.clone(), fade_main.clone());
            let _ = welcome.run_on_main_thread(move || {
                set_alpha(&welcome_step.as_ref().window(), 1.0 - out);
                if let Some(main) = &main_step {
                    set_alpha(main, into * (2.0 - into));
                }
            });
            if into >= 1.0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        let _ = welcome.close();
    });
}

/// Sets how opaque a window is, from 0 to 1. Runs on the main thread.
#[cfg(target_os = "macos")]
fn set_alpha(window: &Window, alpha: f64) {
    if let Ok(pointer) = window.ns_window() {
        // The pointer is the window's own NSWindow, alive while the window is.
        let window = unsafe { &*(pointer as *const objc2_app_kit::NSWindow) };
        window.setAlphaValue(alpha);
    }
}

/// Opens the welcome over the main window. The window commands are async:
/// a window built from a synchronous one blocks on Windows.
#[tauri::command]
pub async fn welcome_show(app: AppHandle) {
    open_welcome(&app, Opening::Shown);
}

/// Opens About.
#[tauri::command]
pub async fn about_open(app: AppHandle) {
    open_about(&app);
}

/// This run of the app, told from every other run: what the window keeps
/// under another run is from before the app last started.
static RUN: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().to_string());

/// The app ends in order: this run is kept as one that did, with whether
/// it ends for an update, for the next start to tell which turns an update
/// cut.
pub fn run_ends(app: &AppHandle, core: &Core) {
    let Some(home) = core.home() else { return };
    let disk = version_on_disk(app);
    let end = chord_core::last_end::Ended {
        run: RUN.clone(),
        update: chord_core::last_end::updates(env!("CARGO_PKG_VERSION"), disk.as_deref()),
    };
    if let Err(error) = chord_core::last_end::ended(home, &end) {
        eprintln!("the end of the app: {error}");
    }
}

/// The version of the app in place on the disk, where it can have changed
/// under the running one. On macOS the bundle says it.
#[cfg(target_os = "macos")]
fn version_on_disk(_app: &AppHandle) -> Option<String> {
    chord_core::last_end::bundle_version(&std::env::current_exe().ok()?)
}

/// The version of the app in place on the disk, where a package was
/// installed over the running one: the system then says the program it
/// runs is deleted, and the daemon the package carries, which is of the
/// app's version, says it. An AppImage runs from a mount of its own, which
/// a newer file does not change.
#[cfg(target_os = "linux")]
fn version_on_disk(app: &AppHandle) -> Option<String> {
    let running = std::fs::read_link("/proc/self/exe").ok()?;
    if !running.to_string_lossy().ends_with(" (deleted)") {
        return None;
    }
    let daemon = crate::local_daemon::bundled(&app.path().resource_dir().ok()?)?;
    chord_core::daemon::on_disk(daemon)()
}

/// On Windows the program cannot be replaced while it runs.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn version_on_disk(_app: &AppHandle) -> Option<String> {
    None
}

/// The app's version, the commit it was built from, the system with its
/// version, and the processor, which About shows and copies for an issue,
/// with this run of the app and the last one where it ended for an update.
#[tauri::command]
pub fn about_info(app: AppHandle) -> serde_json::Value {
    let updated = app
        .try_state::<Arc<Core>>()
        .and_then(|core| chord_core::last_end::last(core.home()?))
        .filter(|end| end.update)
        .map(|end| end.run);
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    };
    serde_json::json!({
        "version": app.package_info().version.to_string(),
        "commit": option_env!("CHORD_COMMIT").filter(|commit| !commit.is_empty()),
        "os": os,
        "osVersion": chord_core::setup::system_version(),
        "arch": arch,
        "run": RUN.as_str(),
        "updateRun": updated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not on Windows, where the test binary cannot link the mock runtime;
    /// `Cargo.toml` says why.
    #[cfg(not(windows))]
    #[test]
    fn the_main_window_is_found_with_a_browser_tab_inside_it() {
        use tauri::webview::WebviewBuilder;
        use tauri::{LogicalPosition, LogicalSize};

        let app = tauri::test::mock_app();
        let main = WebviewWindowBuilder::new(&app, MAIN, WebviewUrl::default())
            .build()
            .unwrap();
        assert!(main_shown(app.handle()));
        main.as_ref()
            .window()
            .add_child(
                WebviewBuilder::new("browser-tab", WebviewUrl::default()),
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(1.0, 1.0),
            )
            .unwrap();
        assert!(main_shown(app.handle()));
        assert!(main_window(app.handle()).is_some());
    }

    #[test]
    fn the_page_carries_why_the_welcome_opens_and_whether_the_ask_is_due() {
        assert_eq!(welcome_url(Opening::Welcome, false), "welcome");
        assert_eq!(welcome_url(Opening::Welcome, true), "welcome?ask");
        assert_eq!(welcome_url(Opening::Shown, false), "welcome");
        assert_eq!(welcome_url(Opening::Shown, true), "welcome");
        assert_eq!(welcome_url(Opening::Again, false), "welcome?again");
        assert_eq!(welcome_url(Opening::Again, true), "welcome?again&ask");
        assert_eq!(welcome_url(Opening::Ask, true), "welcome?ask&new");
        assert_eq!(welcome_url(Opening::Ask, false), "welcome?ask&new");
    }
}
