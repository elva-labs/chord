//! One running copy of the app on macOS.
//!
//! WebKit names the folder it keeps the window's storage in by the bundle's
//! identifier, and two processes that write one storage at the same time
//! can break it: WebKit goes on answering the first one's window that its
//! writes are kept, and drops every one of them until that process ends,
//! also once the other is gone. What is then on the disk is what the other
//! copy wrote, so the next start brings back its sessions. The second copy
//! would also resume the sessions that run in the first.
//!
//! `open`, Finder and the Dock go to the running app, but running the
//! program inside the bundle starts another, whatever its arguments, as do
//! `open -n` and opening the app once its bundle has been replaced. So a
//! copy opens nothing before it knows that it is the only one. On Linux and
//! Windows the single instance plugin does this; see the launch module.
//!
//! Two things tell. The running copy holds a lock for as long as it lives,
//! so of two that start together one gets it. A version that takes no lock
//! is found in the system's list of running apps, and a copy gives way to
//! one that started before it. Every copy that knows the lock marks itself
//! as one, so that a copy that is only saying why it does not start is not
//! taken for a running one.
//!
//! A program outside a bundle, as `tauri dev` runs, has no identifier and
//! a storage of its own, and is let through.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
};
use objc2_foundation::{NSBundle, NSString};
use tauri::{AppHandle, RunEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// How long a copy that is ending is given, from when it is first seen to:
/// longer than the app takes at the most. It gives its sessions
/// [`crate::ending::CEILING`], then the same stop again at the exit, beside
/// the machines it tells and the account's tokens it saves.
const ENDING: Duration = Duration::from_secs(35);
/// How long a copy that does not look to be ending is given. One that quits
/// with no session running never looks it.
const OPEN: Duration = Duration::from_secs(10);
const BETWEEN: Duration = Duration::from_millis(100);

/// The copy that keeps this one from starting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Other {
    /// None where it was gone before it could be named.
    pid: Option<i32>,
    /// It has left the Dock, as the app does when it ends with sessions
    /// running.
    ending: bool,
}

/// Makes this the only copy, for as long as the process lives. Returns the
/// other one when that goes on running.
pub fn claim() -> Result<(), Other> {
    let Some(identifier) = NSBundle::mainBundle().bundleIdentifier() else {
        return Ok(());
    };
    // Closing the file would let go of the lock, and of the mark, which a
    // copy that does not start needs while it says why.
    static COPIES: OnceLock<Option<Copies>> = OnceLock::new();
    let copies = COPIES.get_or_init(|| {
        Copies::open(&lock_path(&identifier.to_string()))
            .inspect_err(|error| eprintln!("the lock that keeps one copy running: {error}"))
            .ok()
    });
    let started = Instant::now();
    wait(
        || other(&identifier, copies.as_ref()),
        || started.elapsed(),
        || std::thread::sleep(BETWEEN),
    )
}

/// Looks until there is no other copy, or until the one there has had its
/// time. Whether it is ending is asked at every look, as it may begin to
/// meanwhile.
fn wait(
    mut look: impl FnMut() -> Option<Other>,
    mut elapsed: impl FnMut() -> Duration,
    mut pause: impl FnMut(),
) -> Result<(), Other> {
    let mut ending_since = None;
    while let Some(other) = look() {
        let now = elapsed();
        let over = if other.ending {
            now - *ending_since.get_or_insert(now) >= ENDING
        } else {
            ending_since = None;
            now >= OPEN
        };
        if over {
            return Err(other);
        }
        pause();
    }
    Ok(())
}

/// The copy this one gives way to now. Without one, this copy has the lock.
fn other(identifier: &NSString, copies: Option<&Copies>) -> Option<Other> {
    let listed: Vec<Listed> =
        NSRunningApplication::runningApplicationsWithBundleIdentifier(identifier)
            .iter()
            .filter_map(|app| {
                Some(Listed {
                    launch: Launch::of(app.processIdentifier())?,
                    knows_lock: copies.is_some_and(|copies| copies.marked(app.processIdentifier())),
                })
            })
            .collect();
    let pid = match gives_way(Launch::of(own_pid())?, &listed) {
        Some(pid) => Some(pid),
        None => match copies?.take() {
            Taken::Ours => return None,
            Taken::Theirs(pid) => pid,
        },
    };
    let ending = pid
        .and_then(NSRunningApplication::runningApplicationWithProcessIdentifier)
        .is_some_and(|app| app.activationPolicy() == NSApplicationActivationPolicy::Accessory);
    Some(Other { pid, ending })
}

/// A running app with this one's identifier.
struct Listed {
    launch: Launch,
    /// The lock decides between it and this copy.
    knows_lock: bool,
}

/// The copy in the list that `own` gives way to: the first to start, of
/// those that know no lock and started before it.
fn gives_way(own: Launch, listed: &[Listed]) -> Option<i32> {
    listed
        .iter()
        .filter(|copy| !copy.knows_lock && copy.launch < own)
        .map(|copy| copy.launch)
        .min()
        .map(|launch| launch.pid)
}

/// When a process started, in seconds and microseconds, and its id, which
/// decides between two that started at the same moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Launch {
    at: (u64, u64),
    pid: i32,
}

impl Launch {
    /// None for a process that is gone. The system's list has no time for
    /// a program that was run directly, so the process is asked.
    fn of(pid: i32) -> Option<Launch> {
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: the struct is plain data, for which zeroes are a value.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        // SAFETY: at most `size` bytes are written, the struct's own size.
        let written = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size)
        };
        (written == size).then_some(Launch {
            at: (info.pbi_start_tvsec, info.pbi_start_tvusec),
            pid,
        })
    }
}

fn own_pid() -> i32 {
    std::process::id() as i32
}

/// The lock's file, in a folder of the identifier's own beside no storage.
/// It is found from the home WebKit finds its folder from.
fn lock_path(identifier: &str) -> PathBuf {
    Path::new(&objc2_foundation::NSHomeDirectory().to_string())
        .join("Library/Application Support")
        .join(identifier)
        .join("running.lock")
}

/// The file the copies lock bytes of: the first is the running copy's, and
/// the one numbered by a process's id marks it as a copy that knows the
/// lock. The system lets go of both when the process ends, however it ends,
/// no process it starts inherits them, and it names the process that holds
/// one. Closing any descriptor of the file lets go of them too, so a
/// process opens it once.
struct Copies(File);

enum Taken {
    Ours,
    /// Another copy has it, and its process where it still did when asked.
    Theirs(Option<i32>),
}

impl Copies {
    /// Opens the file and marks this process as a copy.
    fn open(path: &Path) -> std::io::Result<Copies> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        let copies = Copies(file);
        copies.set(own_pid().into())?;
        Ok(copies)
    }

    fn take(&self) -> Taken {
        match self.set(0) {
            Ok(()) => Taken::Ours,
            Err(_) => Taken::Theirs(self.holder(0)),
        }
    }

    fn marked(&self, pid: i32) -> bool {
        self.holder(pid.into()).is_some()
    }

    fn set(&self, byte: libc::off_t) -> std::io::Result<()> {
        let lock = whole(byte);
        // SAFETY: the descriptor is the open file's own and the lock is
        // read during the call alone.
        match unsafe { libc::fcntl(self.0.as_raw_fd(), libc::F_SETLK, &raw const lock) } {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    /// The other process that holds a byte.
    fn holder(&self, byte: libc::off_t) -> Option<i32> {
        let mut lock = whole(byte);
        // SAFETY: as in `set`; the answer is written over the lock.
        let asked = unsafe { libc::fcntl(self.0.as_raw_fd(), libc::F_GETLK, &raw mut lock) };
        (asked != -1 && lock.l_type != libc::F_UNLCK as libc::c_short).then_some(lock.l_pid)
    }
}

fn whole(byte: libc::off_t) -> libc::flock {
    libc::flock {
        l_start: byte,
        l_len: 1,
        l_pid: 0,
        l_type: libc::F_WRLCK as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
    }
}

/// Says that this copy does not start, and ends it. Run from a program, it
/// says so on the standard error alone. Opened by the system, which nobody
/// reads that of, it brings the running copy to the front, and shows a
/// dialog where that one is ending or folders were given.
pub fn refuse(other: Other, mut context: tauri::Context) {
    let cwd = std::env::current_dir().unwrap_or_default();
    let named = crate::launch::folders(std::env::args(), &cwd);
    eprintln!("{}", told(other, &named));
    // SAFETY: the call has no preconditions.
    if unsafe { libc::getppid() } != 1 {
        std::process::exit(1);
    }
    context.config_mut().app.windows.clear();
    let folders = Arc::new(Mutex::new(named));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .build(context)
        .expect("error while building tauri application")
        .run(move |app, event| match event {
            RunEvent::Ready => {
                let (app, folders) = (app.clone(), Arc::clone(&folders));
                std::thread::spawn(move || show(&app, other, &folders));
            }
            RunEvent::Opened { urls } => folders
                .lock()
                .unwrap()
                .extend(urls.iter().filter_map(|url| url.to_file_path().ok())),
            _ => {}
        });
}

/// How long after its start this copy has been handed the folders it was
/// opened for, which come as events of their own.
const HANDED: Duration = Duration::from_millis(500);

fn show(app: &AppHandle, other: Other, folders: &Mutex<Vec<PathBuf>>) {
    std::thread::sleep(HANDED);
    let folders = std::mem::take(&mut *folders.lock().unwrap());
    let handle = app.clone();
    // After the dialog, which the running copy's window would cover.
    let leave = move || {
        to_front(other);
        handle.exit(1);
    };
    let Some((title, message)) = dialog(other, &folders) else {
        return leave();
    };
    app.dialog()
        .message(message)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .show(move |_| leave());
}

/// Brings the running copy to the front, unless it is ending.
fn to_front(other: Other) {
    let running = other
        .pid
        .filter(|_| !other.ending)
        .and_then(NSRunningApplication::runningApplicationWithProcessIdentifier);
    if let Some(app) = running {
        app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    }
}

/// What the standard error says.
fn told(other: Other, folders: &[PathBuf]) -> String {
    let state = if other.ending {
        "still quitting"
    } else {
        "already open"
    };
    let mut told = format!("Chord is {state}, and one copy of it runs at a time. This one ends.");
    if !folders.is_empty() {
        told += " Not opened, to be opened from Chord's window:";
    }
    for folder in folders {
        told += &format!("\n{}", folder.display());
    }
    told
}

/// The title and the message of the dialog. None where the running copy is
/// not ending and nothing was lost. Until the dialog is closed the system
/// takes this copy for the running one and sends it what is opened next, so
/// closing it is the first thing the message asks for.
fn dialog(other: Other, folders: &[PathBuf]) -> Option<(&'static str, String)> {
    let named = names(folders);
    let (kind, it, was) = if folders.len() == 1 {
        ("folder", "it", "was")
    } else {
        ("folders", "them", "were")
    };
    if !other.ending {
        let message = format!(
            "Close this message, then open the {kind} {} from Chord's window. Chord did not open {it}.",
            named?
        );
        return Some(("Chord is already open", message));
    }
    let mut message = String::from(
        "Close this message and wait a moment, then open Chord again. If it still does not open, quit Chord in Activity Monitor first.",
    );
    if let Some(named) = named {
        message +=
            &format!("\n\nThe {kind} {named} {was} not opened. Open {it} from Chord's window.");
    }
    Some(("Chord is still quitting", message))
}

/// The folders by their names, as a sentence lists them.
fn names(folders: &[PathBuf]) -> Option<String> {
    let names: Vec<_> = folders
        .iter()
        .map(|folder| {
            let name = folder.file_name().unwrap_or(folder.as_os_str());
            format!("“{}”", name.to_string_lossy())
        })
        .collect();
    let (last, before) = names.split_last()?;
    Some(if before.is_empty() {
        last.clone()
    } else {
        format!("{} and {last}", before.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chord_core::scratch::Scratch;
    use std::cell::Cell;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, Command, Stdio};

    fn at(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn copy(ending: bool) -> Option<Other> {
        Some(Other {
            pid: Some(7),
            ending,
        })
    }

    /// Waits on a clock that goes a second on at each pause, with what
    /// `look` finds at each second. Returns how it went and when.
    fn waited(look: impl Fn(u64) -> Option<Other>) -> (Result<(), Other>, u64) {
        let clock = Cell::new(0);
        let went = wait(
            || look(clock.get()),
            || at(clock.get()),
            || clock.set(clock.get() + 1),
        );
        (went, clock.get())
    }

    #[test]
    fn a_copy_alone_starts_at_once() {
        assert_eq!(waited(|_| None), (Ok(()), 0));
    }

    #[test]
    fn an_open_copy_keeps_this_one_out_after_ten_seconds() {
        assert_eq!(waited(|_| copy(false)), (Err(copy(false).unwrap()), 10));
    }

    #[test]
    fn an_ending_copy_is_given_as_long_as_the_app_takes_to_quit() {
        assert!(ENDING > crate::ending::CEILING * 2);
        assert_eq!(waited(|_| copy(true)), (Err(copy(true).unwrap()), 35));
        assert_eq!(
            waited(|now| if now < 32 { copy(true) } else { None }),
            (Ok(()), 32)
        );
    }

    #[test]
    fn a_copy_that_begins_to_end_meanwhile_has_its_time_from_then() {
        assert_eq!(waited(|now| copy(now >= 9)), (Err(copy(true).unwrap()), 44));
        assert_eq!(
            waited(|now| if now < 40 { copy(now >= 9) } else { None }),
            (Ok(()), 40)
        );
    }

    #[test]
    fn an_open_copy_in_place_of_one_that_ended_keeps_this_one_out() {
        assert_eq!(
            waited(|now| copy(now < 20)),
            (Err(copy(false).unwrap()), 20)
        );
    }

    fn launch(secs: u64, micros: u64, pid: i32) -> Launch {
        Launch {
            at: (secs, micros),
            pid,
        }
    }

    fn listed(launch: Launch, knows_lock: bool) -> Listed {
        Listed { launch, knows_lock }
    }

    #[test]
    fn of_two_copies_without_the_lock_the_later_gives_way_and_never_both() {
        for (first, second) in [
            (launch(5, 900, 80), launch(6, 100, 20)),
            (launch(5, 100, 80), launch(5, 900, 20)),
            (launch(5, 100, 20), launch(5, 100, 80)),
        ] {
            let both = [listed(first, false), listed(second, false)];
            assert_eq!(gives_way(first, &both), None);
            assert_eq!(gives_way(second, &both), Some(first.pid));
        }
    }

    #[test]
    fn a_copy_that_knows_the_lock_is_left_to_the_lock() {
        let own = launch(9, 0, 90);
        assert_eq!(gives_way(own, &[listed(launch(5, 0, 50), true)]), None);
        assert_eq!(
            gives_way(
                own,
                &[
                    listed(launch(5, 0, 50), true),
                    listed(launch(7, 0, 70), false),
                    listed(launch(6, 0, 60), false)
                ]
            ),
            Some(60)
        );
    }

    #[test]
    fn a_process_is_asked_when_it_started() {
        let own = Launch::of(own_pid()).unwrap();
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(own < Launch::of(child.id() as i32).unwrap());
        drop(child.stdin.take());
        child.wait().unwrap();
        assert_eq!(Launch::of(child.id() as i32), None);
    }

    const HOLDS: &str = "CHORD_TEST_HOLDS_LOCK";

    /// Not a test of its own: the other process of the one below. It takes
    /// the lock, starts a child that outlives it, says so and waits.
    #[test]
    #[allow(clippy::zombie_processes)]
    fn holds_the_lock_for_another_test() {
        let Some(path) = std::env::var_os(HOLDS) else {
            return;
        };
        let copies = Copies::open(Path::new(&path)).unwrap();
        assert!(matches!(copies.take(), Taken::Ours));
        let child = Command::new("/bin/sleep")
            .arg("600")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        println!("\nholding {}", child.id());
        std::io::stdout().flush().unwrap();
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    fn holder(path: &Path) -> (Child, i32) {
        let mut holder = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "only_copy::tests::holds_the_lock_for_another_test",
                "--nocapture",
            ])
            .env(HOLDS, path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let child = BufReader::new(holder.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .find_map(|line| line.strip_prefix("holding ")?.parse().ok())
            .expect("takes the lock");
        (holder, child)
    }

    #[test]
    fn the_lock_is_one_process_s_until_it_is_killed_and_none_of_its_children_s() {
        let dir = Scratch::new("chord-only-copy");
        let path = dir.join("made/running.lock");
        let (mut holder, child) = holder(&path);
        let pid = holder.id() as i32;
        let copies = Copies::open(&path).unwrap();
        assert!(matches!(copies.take(), Taken::Theirs(Some(held)) if held == pid));
        assert!(copies.marked(pid));
        assert!(!copies.marked(child));
        holder.kill().unwrap();
        holder.wait().unwrap();
        let taken = copies.take();
        let marked = copies.marked(pid);
        // SAFETY: the child is the test's own and has not been waited for,
        // so the id is still its.
        let child_lived = unsafe { libc::kill(child, libc::SIGKILL) } == 0;
        assert!(child_lived);
        assert!(matches!(taken, Taken::Ours));
        assert!(!marked);
    }

    #[test]
    fn a_program_outside_a_bundle_is_let_through() {
        assert_eq!(claim(), Ok(()));
    }

    #[test]
    fn an_open_copy_that_missed_no_folder_needs_no_dialog() {
        assert_eq!(dialog(copy(false).unwrap(), &[]), None);
    }

    #[test]
    fn the_dialog_names_the_folders_that_were_not_opened() {
        let folders = ["/a/one", "/a/two", "/a/three"].map(PathBuf::from);
        let said = |ending, folders: &[PathBuf]| dialog(copy(ending).unwrap(), folders).unwrap();
        assert_eq!(
            said(false, &folders[..1]),
            (
                "Chord is already open",
                "Close this message, then open the folder “one” from Chord's window. Chord did not open it.".into()
            )
        );
        assert_eq!(
            said(false, &folders).1,
            "Close this message, then open the folders “one”, “two” and “three” from Chord's window. Chord did not open them."
        );
        let (title, quitting) = said(true, &[]);
        assert_eq!(title, "Chord is still quitting");
        assert_eq!(
            said(true, &folders[..1]).1,
            format!("{quitting}\n\nThe folder “one” was not opened. Open it from Chord's window.")
        );
        for ending in [false, true] {
            assert!(told(copy(ending).unwrap(), &folders).ends_with("\n/a/one\n/a/two\n/a/three"));
        }
    }

    #[test]
    fn the_dialog_first_asks_to_be_closed() {
        let folder = [PathBuf::from("/a/one")];
        for (ending, folders) in [(false, &folder[..]), (true, &[]), (true, &folder)] {
            let (_, message) = dialog(copy(ending).unwrap(), folders).unwrap();
            assert!(message.starts_with("Close this message"), "{message}");
        }
    }
}
