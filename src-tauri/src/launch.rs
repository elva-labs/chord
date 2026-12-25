//! Folders the app is asked to open from outside its window.
//!
//! They come three ways: named on the command line the app starts with;
//! handed over on Linux and Windows by a second launch, which then exits;
//! and on macOS sent by the system, which is what `open -a` and the `chord`
//! command do, to a running app and a starting one alike. Each lands on one
//! list and the window is told. The window takes the list when told, and
//! once when it has loaded, since the first ones arrive before it has.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

pub const OPEN_REQUESTED: &str = "open_requested";

/// The folders asked for and not yet taken by the window.
#[derive(Default)]
pub struct Launches(Mutex<Vec<String>>);

/// The folders a command line names, a relative one taken from where the
/// command ran. The first argument is the program itself; flags, files and
/// paths that are not there are passed over.
pub fn folders(args: impl IntoIterator<Item = String>, cwd: &Path) -> Vec<PathBuf> {
    args.into_iter()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .map(|arg| cwd.join(arg).components().collect::<PathBuf>())
        .filter(|path| path.is_dir())
        .collect()
}

/// What the program prints in place of starting the app, where its command
/// line asks for its help or its version.
pub fn answer(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().skip(1).find_map(|arg| match arg.as_str() {
        "-h" | "--help" => Some(
            "usage: chord [folder ...]\n\
                 Starts Chord and opens each folder named in it.\n\n  \
                 -h, --help     show this help\n  \
                 -v, --version  show the version of Chord"
                .into(),
        ),
        "-v" | "--version" => Some(format!("chord {}", env!("CARGO_PKG_VERSION"))),
        _ => None,
    })
}

/// Puts folders on the list and tells the window.
pub fn request(app: &AppHandle, folders: Vec<PathBuf>) {
    if crate::ending::under_way(app) {
        eprintln!("folders asked for while the app is exiting are dropped: {folders:?}");
        return;
    }
    let paths: Vec<String> = folders
        .into_iter()
        .filter_map(|path| path.into_os_string().into_string().ok())
        .collect();
    if paths.is_empty() {
        return;
    }
    app.state::<Launches>().0.lock().unwrap().extend(paths);
    let _ = app.emit(OPEN_REQUESTED, ());
}

/// The folders asked for since the window last took them, in order.
#[tauri::command]
pub fn take_opened(launches: State<'_, Launches>) -> Vec<String> {
    std::mem::take(&mut *launches.0.lock().unwrap())
}

/// The app's run loop events. On macOS the folders `open` names arrive as
/// one, whether the app was running or is starting for them. When the app
/// is asked to exit with sessions running, it goes off the screen and the
/// sessions are stopped apart from the main thread, so that no agent
/// outlives it and nothing on screen waits for them; see the ending module.
/// The run is kept as one that ended in order, at the request to exit and
/// at the exit, since the system's own ways of ending the app come to the
/// exit alone; see the core's `last_end`.
/// At the exit the machines attached to this one are told it is quitting,
/// and a refresh of the account's tokens under way is given a few seconds
/// to save; see the relay and power modules.
pub fn on_event(app: &AppHandle, event: RunEvent) {
    if let RunEvent::ExitRequested { code, api, .. } = &event {
        let Some(core) = app.try_state::<std::sync::Arc<chord_core::Core>>() else {
            return;
        };
        let core = std::sync::Arc::clone(&*core);
        crate::welcome::run_ends(app, &core);
        let stopping = std::sync::Arc::clone(&core);
        let app = app.clone();
        let code = code.unwrap_or(0);
        let held = app.state::<crate::ending::Ending>().exit_requested(
            core.integrated_running() || core.cloning(),
            crate::ending::CEILING,
            || crate::ending::vanish(&app),
            move || {
                stopping.stop_clones();
                stopping.sign_in_cancel_all();
                stopping.integrated_stop_all();
                stopping.wait_clones();
            },
            {
                let app = app.clone();
                move || app.exit(code)
            },
        );
        if held {
            api.prevent_exit();
        }
        return;
    }
    if let RunEvent::Exit = event {
        if let Some(relay) = app.try_state::<std::sync::Arc<crate::relay::Relay>>() {
            relay.quit();
        }
        if let Some(core) = app.try_state::<std::sync::Arc<chord_core::Core>>() {
            crate::welcome::run_ends(app, &core);
            crate::power::ending(&core);
            core.stop_clones();
            core.sign_in_cancel_all();
            core.integrated_stop_all();
        }
        return;
    }
    #[cfg(target_os = "macos")]
    if let RunEvent::Opened { urls } = event {
        let folders = urls
            .iter()
            .filter_map(|url| url.to_file_path().ok())
            .filter(|path| path.is_dir())
            .collect();
        request(app, folders);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, event);
}

/// Makes a second launch on Linux and Windows hand its folders to the
/// running app, which comes to the front, and exit. The welcome comes
/// forward in place of the main window while it is open.
#[cfg(any(target_os = "linux", windows))]
pub fn single_instance() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_single_instance::init(|app, args, cwd| {
        request(app, folders(args, Path::new(&cwd)));
        if crate::ending::under_way(app) {
            return;
        }
        let welcome = app.get_window(crate::welcome::WELCOME);
        if let Some(window) = welcome.or_else(|| crate::welcome::main_window(app)) {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chord_core::scratch::Scratch;

    fn temp(name: &str) -> Scratch {
        Scratch::new(name)
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn takes_the_folders_a_command_line_names() {
        let dir = temp("workbench-launch-folders");
        std::fs::create_dir(dir.join("project")).unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        let elsewhere = temp("workbench-launch-elsewhere");
        let named = args(&[
            "chord",
            "project",
            "notes.txt",
            "--verbose",
            "missing",
            elsewhere.to_str().unwrap(),
        ]);
        assert_eq!(
            folders(named, &dir),
            vec![dir.join("project"), elsewhere.to_path_buf()]
        );
    }

    #[test]
    fn help_and_version_are_answered_and_nothing_else_is() {
        let version = format!("chord {}", env!("CARGO_PKG_VERSION"));
        for flag in ["-v", "--version"] {
            assert_eq!(answer(args(&["chord", flag])).as_ref(), Some(&version));
        }
        for flag in ["-h", "--help"] {
            let help = answer(args(&["chord", "project", flag])).unwrap();
            assert!(help.starts_with("usage: chord"), "{help}");
        }
        assert_eq!(answer(args(&["chord"])), None);
        assert_eq!(answer(args(&["--help"])), None);
        assert_eq!(answer(args(&["chord", "help", "--verbose"])), None);
    }

    #[test]
    fn a_dot_is_where_the_command_ran() {
        let dir = temp("workbench-launch-dot");
        assert_eq!(
            folders(args(&["chord", "."]), &dir),
            vec![dir.to_path_buf()]
        );
    }

    #[test]
    fn the_program_is_not_a_folder_to_open() {
        let dir = temp("workbench-launch-program");
        assert!(folders(args(&[dir.to_str().unwrap()]), &dir).is_empty());
    }
}
