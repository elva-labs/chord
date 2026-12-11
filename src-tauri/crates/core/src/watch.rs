//! Noticing that the working tree moved, and that a file on screen did.
//!
//! The agent edits files; the pane has to react without being asked. A
//! filesystem watcher on the worktree, debounced, that emits one event the
//! frontend answers by asking for the status again. The core does not diff the
//! two states, because re-running `git status` is cheap and being right is
//! worth more than being clever.
//!
//! What git ignores, and what happens inside a repository nested in the
//! tree, never refreshes the pane. Where the system's watcher costs one
//! watch per folder, as inotify does on Linux, those folders are not watched
//! at all: the tree is watched folder by folder, up to a share of the
//! system's limit, and the folders past it are polled. Where one watch
//! covers a tree of any size, as FSEvents on macOS does, the tree is watched
//! whole and the events from those folders are dismissed by their path.
//!
//! The files the viewer shows as they are on disk are watched too, wherever
//! they are: a document presented from a scratchpad, a picture in an ignored
//! directory. A change to one of them is news of its own, since the tree
//! watcher ignores or never sees it, and the viewer reads the file again.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use git2::Repository;
use notify::event::ModifyKind;
use notify::{
    Config, Event, EventKind, PollWatcher, RecommendedWatcher, RecursiveMode, Watcher as _,
};

use crate::events::Sink;

/// How long a burst waits for the tree to go quiet, and how long at most.
/// A burst that never stops, a build writing into an unignored folder say,
/// still reaches the pane: after `most` the refresh goes out whether or not
/// the tree has gone quiet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pace {
    quiet: Duration,
    most: Duration,
}

/// A save is several syscalls, and an agent editing a file is several saves.
/// Waiting for the noise to stop turns a burst into one refresh.
const CALM: Pace = Pace {
    quiet: Duration::from_millis(150),
    most: Duration::from_secs(1),
};

/// The pace of a burst of more than `FLOOD` changes that can show in the
/// status, such as an agent writing a folder of thousands of files, and of
/// every burst after one that ran into its `most`. Each refresh reads the
/// whole folder, so fewer of them keep the window free.
const FLOODED: Pace = Pace {
    quiet: Duration::from_millis(500),
    most: Duration::from_secs(4),
};

const FLOOD: usize = 256;

/// The share of the system's limit on watches a tree may take one folder at
/// a time. The limit is shared by every program the user runs.
const WATCH_SHARE: usize = 4;

/// The limit assumed when the system does not say: the kernel's default.
const WATCH_LIMIT: usize = 8192;

/// How often the folders past the budget are looked at.
const POLL_EVERY: Duration = Duration::from_secs(3);

/// The most folders remembered as covered or not; past it they are
/// forgotten and asked about again.
const KNOWN_FOLDERS: usize = 100_000;

pub const GIT_CHANGED: &str = "git_changed";
/// A file the viewer shows changed on disk. The payload is the paths that
/// did, as the window gave them.
pub const SHOWN_CHANGED: &str = "shown_changed";

pub struct Watchers {
    current: Mutex<Option<Active>>,
    /// The files the viewer shows, kept apart from the watcher so they
    /// outlive it: a new watcher on another tree takes them up again.
    shown: Arc<Shown>,
}

struct Active {
    root: PathBuf,
    /// The hook's file, once it has joined the watch.
    extra: Option<PathBuf>,
    registry: Arc<Mutex<Registry>>,
    stop: Arc<Stop>,
}

impl Default for Watchers {
    fn default() -> Self {
        Self {
            current: Mutex::new(None),
            shown: Arc::new(Shown::default()),
        }
    }
}

/// How a tree is put to the system's watcher.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    /// One recursive watch on the root.
    Whole,
    /// One watch per folder, none in a folder whose changes cannot show.
    PerFolder,
}

/// The mode and bounds a watch runs with.
#[derive(Clone, Copy, Debug)]
struct Tuning {
    mode: Mode,
    /// The most folders watched one by one.
    budget: usize,
    poll_every: Duration,
}

impl Tuning {
    /// inotify costs a watch per folder; FSEvents and ReadDirectoryChangesW
    /// cost the same for a tree of any size.
    fn for_system() -> Self {
        if cfg!(any(target_os = "linux", target_os = "android")) {
            Self {
                mode: Mode::PerFolder,
                budget: watch_limit().unwrap_or(WATCH_LIMIT) / WATCH_SHARE,
                poll_every: POLL_EVERY,
            }
        } else {
            Self {
                mode: Mode::Whole,
                budget: usize::MAX,
                poll_every: POLL_EVERY,
            }
        }
    }
}

fn watch_limit() -> Option<usize> {
    std::fs::read_to_string("/proc/sys/fs/inotify/max_user_watches")
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// The files the viewer shows, as the window gave them and resolved, since
/// a watcher reports a file by its real path and the window may know it
/// through a symlink.
#[derive(Default)]
struct Shown {
    given: Mutex<Vec<PathBuf>>,
    known: Mutex<HashSet<PathBuf>>,
    /// The directories watched for them outside the tree, as given and
    /// resolved: a change in one of those is not the tree moving.
    outside: Mutex<HashSet<PathBuf>>,
}

impl Shown {
    fn set(&self, files: &[PathBuf]) {
        let mut known = HashSet::new();
        for file in files {
            known.insert(file.clone());
            known.insert(real(file));
        }
        *self.known.lock().expect("shown lock") = known;
        *self.given.lock().expect("shown lock") = files.to_vec();
    }

    fn set_outside(&self, dirs: &HashSet<PathBuf>) {
        let mut outside = HashSet::new();
        for dir in dirs {
            outside.insert(dir.clone());
            outside.insert(real(dir));
        }
        *self.outside.lock().expect("shown lock") = outside;
    }

    /// Whether every path of an event is in a directory watched only for
    /// a shown file, outside the tree.
    fn only_outside(&self, event: &notify::Result<Event>) -> bool {
        let Ok(event) = event else { return false };
        let outside = self.outside.lock().expect("shown lock");
        if outside.is_empty() || event.paths.is_empty() {
            return false;
        }
        event.paths.iter().all(|path| {
            path.parent()
                .map(|dir| outside.contains(dir) || outside.contains(&real(dir)))
                .unwrap_or(false)
        })
    }

    /// The paths of an event that are shown files, as the window gave
    /// them. Empty when none is, and for a file merely opened, which is
    /// what the viewer itself does to read it.
    fn hits(&self, event: &notify::Result<Event>) -> Vec<PathBuf> {
        let Ok(event) = event else { return Vec::new() };
        if accessed(event) {
            return Vec::new();
        }
        let known = self.known.lock().expect("shown lock");
        if known.is_empty() {
            return Vec::new();
        }
        let given = self.given.lock().expect("shown lock");
        event
            .paths
            .iter()
            .filter(|path| known.contains(*path) || known.contains(&real(path)))
            .filter_map(|path| {
                let resolved = real(path);
                given
                    .iter()
                    .find(|file| *file == path || real(file) == resolved)
                    .cloned()
            })
            .collect()
    }
}

/// Tells the debounce thread to give up when its watcher is replaced.
#[derive(Default)]
pub struct Stop(std::sync::atomic::AtomicBool);

impl Stop {
    fn stopped(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn stop(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Whether a changed path is worth a refresh.
///
/// Everything in the worktree is. Inside `.git` almost nothing is: the
/// directory churns constantly during any git operation, and watching it whole
/// is how a watcher feeds itself. The exceptions are the few files that mean
/// the status genuinely changed without a worktree file moving, which is what
/// a commit or a `git add` looks like from out here, and the repository's own
/// list of ignored paths.
pub fn is_interesting(path: &Path) -> bool {
    if !inside_git(path) {
        return true;
    }

    let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_string()) else {
        return false;
    };
    if name.ends_with(".lock") {
        return false;
    }
    matches!(
        name.as_str(),
        "index" | "HEAD" | "MERGE_HEAD" | "ORIG_HEAD" | "exclude"
    )
}

fn inside_git(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str() == ".git")
}

/// The directory git keeps a worktree's index and HEAD in, when it is not
/// inside the worktree itself.
///
/// A linked worktree holds a file where a repository holds a directory, and
/// its index lives under the main repository as `.git/worktrees/<name>`. A
/// commit or a `git add` made in the worktree writes there and nowhere in the
/// tree, so without watching it too those never reach the pane.
fn admin_dir(root: &Path) -> Option<PathBuf> {
    let git = Repository::open(root).ok()?.path().to_path_buf();
    // Both sides resolved, because one of them comes from git and the other
    // from the caller, and a temporary directory or a home behind a symlink
    // would otherwise look like somewhere else entirely.
    if real(&git).starts_with(real(root)) {
        return None;
    }
    Some(git)
}

/// The directories outside the tree whose files say what the tree ignores
/// or what its status is: a linked worktree's own directory under the main
/// repository, and the main repository's `info`, which holds `exclude`.
fn outside_git_dirs(root: &Path) -> Vec<PathBuf> {
    let Some(admin) = admin_dir(root) else {
        return Vec::new();
    };
    let mut dirs = vec![admin];
    if let Ok(repo) = Repository::open(root) {
        let info = repo.commondir().join("info");
        if info.is_dir() && !real(&info).starts_with(real(root)) {
            dirs.push(info);
        }
    }
    dirs
}

/// The file of ignored paths every repository of the user shares: the one
/// `core.excludesFile` names, or git's default under the config home.
fn global_excludes(root: &Path) -> Option<PathBuf> {
    let named = Repository::open(root)
        .ok()
        .and_then(|repo| repo.config().ok())
        .and_then(|config| config.get_path("core.excludesFile").ok());
    let path = named.or_else(|| {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| crate::api::home_directory().map(|home| home.join(".config")))?;
        Some(config.join("git").join("ignore"))
    })?;
    path.is_file().then_some(path)
}

fn real(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Watches a worktree, and optionally one more path: the file the PostToolUse
/// hook writes. Both mean the same thing to the pane, which is that the tree
/// may have moved. The shown files, when there are any, join the new watcher.
pub fn watch(
    sink: Arc<dyn Sink>,
    watchers: &Watchers,
    root: PathBuf,
    also: Option<PathBuf>,
) -> Result<(), String> {
    watch_with(sink, watchers, root, also, Tuning::for_system())
}

fn watch_with(
    sink: Arc<dyn Sink>,
    watchers: &Watchers,
    root: PathBuf,
    also: Option<PathBuf>,
    tuning: Tuning,
) -> Result<(), String> {
    let mut current = watchers.current.lock().expect("watchers lock");

    if let Some(active) = current.as_mut() {
        if active.root == root {
            // Same tree, so keep the watcher; the only thing that can be new
            // is the hook's file, which exists now if it was just installed.
            attach_extra(active, also);
            return Ok(());
        }
    }
    // Dropping the old watcher stops the notifications; the flag stops the
    // thread that was debouncing them.
    if let Some(active) = current.take() {
        active.stop.stop();
    }

    let (sender, receiver) = channel::<notify::Result<Event>>();
    let mut watcher = notify::recommended_watcher({
        let sender = sender.clone();
        move |event| {
            // A closed receiver means this watcher has been replaced.
            let _ = sender.send(event);
        }
    })
    .map_err(|e| format!("could not start watching: {e}"))?;

    let recursive = match tuning.mode {
        Mode::Whole => RecursiveMode::Recursive,
        Mode::PerFolder => RecursiveMode::NonRecursive,
    };
    watcher
        .watch(&root, recursive)
        .map_err(|e| format!("could not watch {}: {e}", root.display()))?;

    // Best effort: a tree whose index cannot be watched still follows every
    // edit, and only a commit made inside it waits for the next one.
    for dir in outside_git_dirs(&root) {
        let _ = watcher.watch(&dir, RecursiveMode::NonRecursive);
    }
    let global = global_excludes(&root);
    if let Some(file) = &global {
        let _ = watcher.watch(file, RecursiveMode::NonRecursive);
    }

    let mut registry = Registry::new(root.clone(), watcher, sender, tuning);
    registry.global = global.clone();
    if tuning.mode == Mode::PerFolder {
        registry.folders.insert(root.clone());
    }
    let shown = watchers.shown.given.lock().expect("shown lock").clone();
    registry.attach_shown(&watchers.shown, &shown);
    let registry = Arc::new(Mutex::new(registry));

    let stop = Arc::new(Stop::default());
    std::thread::spawn({
        let stop = Arc::clone(&stop);
        let root = root.clone();
        let shown = Arc::clone(&watchers.shown);
        let registry = Arc::clone(&registry);
        move || {
            let ignored = Ignored::for_root(&root, global);
            debounce(sink, receiver, root, stop, shown, registry, ignored)
        }
    });

    let mut active = Active {
        root,
        extra: None,
        registry,
        stop,
    };
    attach_extra(&mut active, also);
    *current = Some(active);
    Ok(())
}

/// Watches the files the viewer shows, replacing the set each time; an
/// empty set, which is a viewer showing none, stops it. A file the tree's
/// watches already see needs nothing more; any other is watched through its
/// directory, flat, so an editor that saves by writing a new file and
/// renaming it over the old is seen too. A change to any of them is
/// `SHOWN_CHANGED`, whatever the tree watcher makes of it.
pub fn watch_shown(watchers: &Watchers, files: &[PathBuf]) {
    watchers.shown.set(files);
    let current = watchers.current.lock().expect("watchers lock");
    if let Some(active) = current.as_ref() {
        active
            .registry
            .lock()
            .expect("registry lock")
            .attach_shown(&watchers.shown, files);
    }
}

/// Absent until the hook has been installed, which is not an error: the
/// filesystem watch already covers everything on its own.
fn attach_extra(active: &mut Active, also: Option<PathBuf>) {
    let Some(extra) = also else { return };
    if active.extra.as_ref() == Some(&extra) || !extra.exists() {
        return;
    }
    let mut registry = active.registry.lock().expect("registry lock");
    if registry
        .watcher
        .watch(&extra, RecursiveMode::NonRecursive)
        .is_ok()
    {
        active.extra = Some(extra);
    }
}

pub fn unwatch(watchers: &Watchers) {
    let mut current = watchers.current.lock().expect("watchers lock");
    if let Some(active) = current.take() {
        active.stop.stop();
    }
}

/// The system's watches on one tree.
struct Registry {
    root: PathBuf,
    mode: Mode,
    watcher: RecommendedWatcher,
    /// The tree's folders watched one by one, when it is watched per folder.
    folders: HashSet<PathBuf>,
    /// The most folders watched one by one; past it they are polled.
    budget: usize,
    /// The folders past the budget, and what polls them.
    polled: HashSet<PathBuf>,
    poller: Option<PollWatcher>,
    poll_every: Duration,
    sender: Sender<notify::Result<Event>>,
    /// The directories watched for the shown files.
    dirs: HashSet<PathBuf>,
    global: Option<PathBuf>,
    /// Set when the watches may no longer match the tree: the system lost
    /// events, or a folder appeared that was not seen being made.
    stale: bool,
}

impl Registry {
    fn new(
        root: PathBuf,
        watcher: RecommendedWatcher,
        sender: Sender<notify::Result<Event>>,
        tuning: Tuning,
    ) -> Self {
        Self {
            root,
            mode: tuning.mode,
            watcher,
            folders: HashSet::new(),
            budget: tuning.budget,
            polled: HashSet::new(),
            poller: None,
            poll_every: tuning.poll_every,
            sender,
            dirs: HashSet::new(),
            global: None,
            stale: false,
        }
    }

    /// Brings the folders watched in line with the tree: every folder whose
    /// changes can show, breadth first so a tree past the budget has its
    /// upper folders watched and its deepest polled.
    fn sync(&mut self, ignored: &Ignored) {
        self.stale = false;
        if self.mode != Mode::PerFolder {
            return;
        }
        let wanted = folders(ignored, &self.root);
        let set: HashSet<&PathBuf> = wanted.iter().collect();
        let gone: Vec<PathBuf> = self
            .folders
            .iter()
            .chain(self.polled.iter())
            .filter(|dir| !set.contains(dir))
            .cloned()
            .collect();
        for dir in gone {
            self.forget(&dir);
        }
        for dir in &wanted {
            self.add(dir);
        }
    }

    fn add(&mut self, dir: &Path) {
        if self.folders.contains(dir) || self.polled.contains(dir) {
            return;
        }
        if self.folders.len() < self.budget {
            if self.dirs.contains(dir) {
                self.folders.insert(dir.to_path_buf());
                return;
            }
            match self.watcher.watch(dir, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    self.folders.insert(dir.to_path_buf());
                    return;
                }
                Err(error) if matches!(error.kind, notify::ErrorKind::MaxFilesWatch) => {
                    eprintln!(
                        "watch: the system's limit on watches was reached at {} folders of {}",
                        self.folders.len(),
                        self.root.display()
                    );
                    self.budget = self.folders.len();
                }
                // Gone since it was seen, or not readable: nothing to watch.
                Err(_) => return,
            }
        }
        self.poll(dir);
    }

    fn poll(&mut self, dir: &Path) {
        if self.poller.is_none() {
            let sender = self.sender.clone();
            let config = Config::default().with_poll_interval(self.poll_every);
            match PollWatcher::new(move |event| drop(sender.send(event)), config) {
                Ok(poller) => {
                    eprintln!(
                        "watch: {} has more folders than the {} watched one by one; \
                         the rest are looked at every {:?}",
                        self.root.display(),
                        self.budget,
                        self.poll_every
                    );
                    self.poller = Some(poller);
                }
                Err(error) => {
                    eprintln!("watch: could not poll {}: {error}", dir.display());
                    return;
                }
            }
        }
        if let Some(poller) = self.poller.as_mut() {
            if poller.watch(dir, RecursiveMode::NonRecursive).is_ok() {
                self.polled.insert(dir.to_path_buf());
            }
        }
    }

    fn forget(&mut self, dir: &Path) {
        if self.folders.remove(dir) && !self.dirs.contains(dir) {
            let _ = self.watcher.unwatch(dir);
        }
        if self.polled.remove(dir) {
            if let Some(poller) = self.poller.as_mut() {
                let _ = poller.unwatch(dir);
            }
        }
    }

    /// Follows the folders an event made, moved or removed, so the watches
    /// keep matching the tree as it changes.
    fn follow(&mut self, event: &notify::Result<Event>, ignored: &Ignored) {
        let Ok(event) = event else {
            self.stale = true;
            return;
        };
        if event.need_rescan() {
            self.stale = true;
        }
        if self.mode != Mode::PerFolder {
            return;
        }
        let made = matches!(
            event.kind,
            EventKind::Create(_)
                | EventKind::Modify(ModifyKind::Name(_))
                | EventKind::Any
                | EventKind::Other
        );
        let gone = matches!(
            event.kind,
            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) | EventKind::Any
        );
        for path in &event.paths {
            if self.global.as_ref() == Some(path) {
                // A watch on a file follows the file it was put on, which a
                // save by rename replaces.
                let _ = self.watcher.unwatch(path);
                let _ = self.watcher.watch(path, RecursiveMode::NonRecursive);
                continue;
            }
            if gone && !path.exists() {
                // A folder removed whole may be told of deepest first, so
                // the outermost watched folder gone with it is let go.
                let mut top = None;
                for dir in path.ancestors() {
                    if !dir.starts_with(&self.root) || dir == self.root || dir.exists() {
                        break;
                    }
                    if self.folders.contains(dir) || self.polled.contains(dir) {
                        top = Some(dir.to_path_buf());
                    }
                }
                if let Some(top) = top {
                    ignored.forget(&top);
                    let under: Vec<PathBuf> = self
                        .folders
                        .iter()
                        .chain(self.polled.iter())
                        .filter(|dir| dir.starts_with(&top))
                        .cloned()
                        .collect();
                    for dir in under {
                        self.forget(&dir);
                    }
                }
            }
            // A folder made where one was watched before is another folder,
            // and is watched again.
            if made
                && std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
                && path.starts_with(&self.root)
                && path != &self.root
                && !inside_git(path.strip_prefix(&self.root).unwrap_or(path))
                && !ignored.dir_covered(path)
            {
                for dir in folders(ignored, path) {
                    self.forget(&dir);
                    self.add(&dir);
                }
            }
        }
    }

    /// Watches the directories of the shown files the tree's watches do
    /// not see, flat, and lets go of the ones no longer needed.
    fn attach_shown(&mut self, shown: &Shown, files: &[PathBuf]) {
        let root = real(&self.root);
        let wanted: HashSet<PathBuf> = files
            .iter()
            .filter_map(|file| file.parent())
            .filter(|dir| dir.is_dir())
            .filter(|dir| {
                let resolved = real(dir);
                !resolved.starts_with(&root)
                    || (self.mode == Mode::PerFolder
                        && !self.folders.contains(*dir)
                        && !self.folders.contains(&resolved))
            })
            .map(Path::to_path_buf)
            .collect();
        for gone in self.dirs.difference(&wanted) {
            if !self.folders.contains(gone) {
                let _ = self.watcher.unwatch(gone);
            }
        }
        for new in wanted.difference(&self.dirs) {
            if !self.folders.contains(new) {
                let _ = self.watcher.watch(new, RecursiveMode::NonRecursive);
            }
        }
        let outside: HashSet<PathBuf> = wanted
            .iter()
            .filter(|dir| !real(dir).starts_with(&root))
            .cloned()
            .collect();
        shown.set_outside(&outside);
        self.dirs = wanted;
    }
}

/// The folders from `start` down worth a watch of their own, breadth first:
/// none inside a folder whose changes cannot show in the status, and of the
/// repository's own directory only itself and `info`, where the files that
/// matter are.
fn folders(ignored: &Ignored, start: &Path) -> Vec<PathBuf> {
    let git = ignored.root.join(".git");
    let mut found = Vec::new();
    let mut queue = VecDeque::from([start.to_path_buf()]);
    while let Some(dir) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        found.push(dir);
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let path = entry.path();
            if entry.file_name() == ".git" {
                if path == git {
                    found.push(path.clone());
                    let info = path.join("info");
                    if info.is_dir() {
                        found.push(info);
                    }
                }
                continue;
            }
            if !ignored.dir_covered(&path) {
                queue.push_back(path);
            }
        }
    }
    found
}

/// One event per burst to the pane, and one more naming the shown files
/// a burst touched, when it touched any. The shown files come down the
/// same channel as the tree and are told apart by path.
fn debounce(
    sink: Arc<dyn Sink>,
    receiver: Receiver<notify::Result<Event>>,
    root: PathBuf,
    stop: Arc<Stop>,
    shown: Arc<Shown>,
    registry: Arc<Mutex<Registry>>,
    ignored: Ignored,
) {
    let resync = |files: &[PathBuf]| {
        let mut registry = registry.lock().expect("registry lock");
        registry.sync(&ignored);
        registry.attach_shown(&shown, files);
    };
    resync(&shown.given.lock().expect("shown lock").clone());
    let mut flooded = false;
    loop {
        // Block until something happens, then wait for the burst to finish.
        let Ok(first) = receiver.recv() else { return };
        if stop.stopped() {
            return;
        }

        let tree = |event: &notify::Result<Event>| {
            interesting(event) && !ignored.covers(event) && !shown.only_outside(event)
        };
        let every = |event: &notify::Result<Event>| {
            ignored.heed(event);
            registry
                .lock()
                .expect("registry lock")
                .follow(event, &ignored);
            ignored.news(event) && !shown.only_outside(event)
        };
        let Some(burst) = gather(&first, &receiver, flooded, tree, every, &shown) else {
            return;
        };
        flooded = burst.flooded;

        if stop.stopped() {
            return;
        }
        let stale = registry.lock().expect("registry lock").stale;
        if ignored.moved.take() || stale {
            resync(&shown.given.lock().expect("shown lock").clone());
        }
        if burst.worth_it {
            sink.emit(
                GIT_CHANGED,
                serde_json::Value::String(root.to_string_lossy().to_string()),
            );
        }
        if !burst.hits.is_empty() {
            sink.emit(
                SHOWN_CHANGED,
                serde_json::Value::Array(
                    burst
                        .hits
                        .iter()
                        .map(|path| serde_json::Value::String(path.to_string_lossy().to_string()))
                        .collect(),
                ),
            );
        }
    }
}

/// What a burst came to.
struct Burst {
    /// Whether any event in it is worth a refresh.
    worth_it: bool,
    /// The shown files it touched.
    hits: Vec<PathBuf>,
    /// Whether it was still running when it was cut off, which makes the
    /// burst after it flooded.
    flooded: bool,
}

/// Waits out the burst `first` opened, at the calm pace or, when `flooded`,
/// the flooded one, which a burst also takes once it holds more than
/// `FLOOD` events `every` calls news. A burst cut off by its pace's `most`
/// is flooded for the next. `every` sees each event; `tree`, which
/// asks git, is asked only until one event is worth it, since a build in a
/// nested repository sends thousands. None when the watcher is gone.
fn gather(
    first: &notify::Result<Event>,
    receiver: &Receiver<notify::Result<Event>>,
    flooded: bool,
    tree: impl Fn(&notify::Result<Event>) -> bool,
    mut every: impl FnMut(&notify::Result<Event>) -> bool,
    shown: &Shown,
) -> Option<Burst> {
    let started = Instant::now();
    let mut pace = if flooded { FLOODED } else { CALM };
    let mut news = 0usize;
    let mut worth_it = false;
    let mut hits: Vec<PathBuf> = Vec::new();
    let mut take = |event: &notify::Result<Event>| {
        if every(event) {
            news += 1;
        }
        worth_it = worth_it || tree(event);
        for hit in shown.hits(event) {
            if !hits.contains(&hit) {
                hits.push(hit);
            }
        }
        news
    };
    let mut seen = take(first);
    let capped = loop {
        if seen > FLOOD {
            pace = FLOODED;
        }
        let left = pace.most.saturating_sub(started.elapsed());
        if left.is_zero() {
            break true;
        }
        let wait = pace.quiet.min(left);
        match receiver.recv_timeout(wait) {
            Ok(event) => seen = take(&event),
            Err(RecvTimeoutError::Timeout) => break wait < pace.quiet,
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    };
    Some(Burst {
        worth_it,
        hits,
        flooded: capped,
    })
}

/// Asks git whether a path is ignored, so a build writing into `target/` does
/// not refresh a pane that would show nothing new. Opening the repository
/// once per watch rather than per event, because the answer for a path does
/// not change often and the events come in bursts.
///
/// Each folder asked about is remembered as covered or not, so the
/// thousands of events a build writes into one are dismissed by their path
/// without asking git again. A change to a `.gitignore`, to the
/// repository's `info/exclude` or to the global excludes file forgets them,
/// as does a repository made or removed in the tree.
struct Ignored {
    root: PathBuf,
    repo: Option<Repository>,
    /// The global excludes file, when there is one.
    global: Option<PathBuf>,
    /// Folders by their place under the root, and whether they are covered.
    folders: RefCell<HashMap<PathBuf, bool>>,
    /// Set when what is covered may have changed since it was last taken.
    moved: Cell<bool>,
}

impl Ignored {
    fn for_root(root: &Path, global: Option<PathBuf>) -> Self {
        let mut ignored = Self::with(root, Repository::open(root).ok());
        ignored.global = global;
        ignored
    }

    fn with(root: &Path, repo: Option<Repository>) -> Self {
        Self {
            root: root.to_path_buf(),
            repo,
            global: None,
            folders: RefCell::new(HashMap::new()),
            moved: Cell::new(false),
        }
    }

    /// Forgets the folders when the event touches a file of ignore rules,
    /// or a repository's directory, either of which can change which
    /// folders are covered.
    fn heed(&self, event: &notify::Result<Event>) {
        let Ok(event) = event else { return };
        if event.paths.iter().any(|path| self.rules(path)) {
            self.folders.borrow_mut().clear();
            self.moved.set(true);
        }
    }

    fn rules(&self, path: &Path) -> bool {
        path.file_name()
            .is_some_and(|name| name == ".gitignore" || name == ".git")
            || (path.ends_with("info/exclude") && inside_git(path))
            || self.global.as_deref() == Some(path)
    }

    /// Forgets what is known of a folder that is gone.
    fn forget(&self, path: &Path) {
        if let Ok(relative) = path.strip_prefix(&self.root) {
            self.folders.borrow_mut().remove(relative);
        }
    }

    /// True only when no path in the event can change what status shows.
    /// Unsure means it can: a spurious refresh is cheap and a missed one is
    /// not.
    fn covers(&self, event: &notify::Result<Event>) -> bool {
        let Ok(event) = event else { return false };
        let Some(repo) = self.repo.as_ref() else {
            return false;
        };
        !event.paths.is_empty()
            && event.paths.iter().all(|path| {
                path.strip_prefix(&self.root)
                    .is_ok_and(|relative| self.covers_path(repo, relative))
            })
    }

    /// Whether an event may change what status shows, judged by the folders
    /// its paths are in alone, which are remembered as it goes. It is asked
    /// of every event of a burst, so it never asks git about a single file.
    fn news(&self, event: &notify::Result<Event>) -> bool {
        if !interesting(event) {
            return false;
        }
        let Ok(event) = event else { return false };
        let Some(repo) = self.repo.as_ref() else {
            return true;
        };
        event.need_rescan()
            || event.paths.iter().any(|path| {
                let Ok(relative) = path.strip_prefix(&self.root) else {
                    return true;
                };
                inside_git(relative)
                    || relative
                        .parent()
                        .filter(|parent| !parent.as_os_str().is_empty())
                        .is_none_or(|parent| !self.folder_covered(repo, parent))
            })
    }

    /// Git counts everything under `.git` as ignored, but `is_interesting`
    /// has already chosen which of those matter. Of those, only the index
    /// and HEAD of another worktree are covered: they are that worktree's
    /// status, not this one's.
    fn covers_path(&self, repo: &Repository, relative: &Path) -> bool {
        if inside_git(relative) {
            return relative.starts_with(".git/worktrees");
        }
        if relative
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .is_some_and(|parent| self.folder_covered(repo, parent))
        {
            return true;
        }
        repo.status_should_ignore(relative).unwrap_or(false)
    }

    /// Whether the folder at `path`, anywhere, is covered.
    fn dir_covered(&self, path: &Path) -> bool {
        let Some(repo) = self.repo.as_ref() else {
            return false;
        };
        path.strip_prefix(&self.root).is_ok_and(|relative| {
            !relative.as_os_str().is_empty() && self.folder_covered(repo, relative)
        })
    }

    /// Whether nothing in the folder `relative` can change what status
    /// shows: it is ignored, inside an ignored folder, or a repository of
    /// its own.
    ///
    /// A repository nested in the tree, a linked worktree or a clone that
    /// is not a submodule, shows in status as one untracked folder whatever
    /// happens inside it, so nothing inside it is a change here. A folder
    /// the project tracks files in is the exception: git still reports
    /// those, whatever repository has landed in it since.
    ///
    /// A folder that is not on disk is answered without being remembered,
    /// since what git makes of it depends on whether it is a folder.
    fn folder_covered(&self, repo: &Repository, relative: &Path) -> bool {
        if let Some(&known) = self.folders.borrow().get(relative) {
            return known;
        }
        let covered = relative
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .is_some_and(|parent| self.folder_covered(repo, parent))
            || repo.status_should_ignore(relative).unwrap_or(false)
            || self.nested_repository(repo, relative);
        if self.root.join(relative).is_dir() {
            let mut folders = self.folders.borrow_mut();
            if folders.len() >= KNOWN_FOLDERS {
                folders.clear();
            }
            folders.insert(relative.to_path_buf(), covered);
        }
        covered
    }

    fn nested_repository(&self, repo: &Repository, relative: &Path) -> bool {
        self.root.join(relative).join(".git").exists()
            && relative.to_str().is_some_and(|name| {
                !tracked_under(repo, name) && repo.find_submodule(name).is_err()
            })
    }
}

/// Whether the project's index holds any file under the folder `name`, as
/// it stands on disk now. Unsure means it does.
fn tracked_under(repo: &Repository, name: &str) -> bool {
    let Ok(mut index) = repo.index() else {
        return true;
    };
    if index.read(false).is_err() {
        return true;
    }
    let prefix = format!("{}/", name.replace('\\', "/"));
    index.find_prefix(prefix.as_str()).is_ok()
}

/// Whether an event may be worth a refresh by its paths alone. Events the
/// system lost are: what they were is not known.
fn interesting(event: &notify::Result<Event>) -> bool {
    match event {
        Ok(event) => {
            !accessed(event)
                && (event.need_rescan() || event.paths.iter().any(|path| is_interesting(path)))
        }
        Err(_) => false,
    }
}

/// A file opened or closed, which Linux reports and nothing else does:
/// reading the index to answer a status, or a shown file to draw it, moved
/// nothing, and counting it would have every read ask for the next.
fn accessed(event: &Event) -> bool {
    matches!(event.kind, EventKind::Access(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn worktree_changes_are_interesting() {
        assert!(is_interesting(Path::new("/repo/src/main.rs")));
        assert!(is_interesting(Path::new("/repo/README.md")));
    }

    // Watching .git whole is how a watcher feeds itself.
    #[test]
    fn most_of_the_git_directory_is_not() {
        assert!(!is_interesting(Path::new("/repo/.git/objects/ab/cdef")));
        assert!(!is_interesting(Path::new("/repo/.git/logs/HEAD.lock")));
        assert!(!is_interesting(Path::new("/repo/.git/refs/heads/main")));
    }

    // A commit or a `git add` moves no worktree file, so these have to pass.
    #[test]
    fn the_files_that_mean_the_status_changed_are() {
        assert!(is_interesting(Path::new("/repo/.git/index")));
        assert!(is_interesting(Path::new("/repo/.git/HEAD")));
        assert!(is_interesting(Path::new("/repo/.git/MERGE_HEAD")));
        assert!(is_interesting(Path::new("/repo/.git/info/exclude")));
    }

    #[test]
    fn lock_files_never_are() {
        assert!(!is_interesting(Path::new("/repo/.git/index.lock")));
        assert!(!is_interesting(Path::new("/repo/.git/HEAD.lock")));
    }

    #[test]
    fn a_directory_merely_named_git_is_still_worktree() {
        // ".gitignore" is not ".git", and neither is "src/git".
        assert!(is_interesting(Path::new("/repo/.gitignore")));
        assert!(is_interesting(Path::new("/repo/src/git/status.rs")));
    }

    fn event(paths: &[PathBuf]) -> notify::Result<Event> {
        let mut event = Event::new(notify::EventKind::Any);
        for path in paths {
            event = event.add_path(path.clone());
        }
        Ok(event)
    }

    // Linux reports every open; reading HEAD to answer a status is not a
    // change, and neither is the viewer reading the file it shows.
    #[test]
    fn opening_a_file_is_not_a_change() {
        use notify::event::{AccessKind, AccessMode};
        let opened = Ok(
            Event::new(EventKind::Access(AccessKind::Open(AccessMode::Any)))
                .add_path(PathBuf::from("/repo/.git/HEAD")),
        );
        assert!(!interesting(&opened));
        let shown = Shown::default();
        shown.set(&[PathBuf::from("/elsewhere/draft.md")]);
        let read = Ok(
            Event::new(EventKind::Access(AccessKind::Close(AccessMode::Read)))
                .add_path(PathBuf::from("/elsewhere/draft.md")),
        );
        assert!(shown.hits(&read).is_empty());
        let written = Ok(
            Event::new(EventKind::Modify(notify::event::ModifyKind::Any))
                .add_path(PathBuf::from("/elsewhere/draft.md")),
        );
        assert_eq!(
            shown.hits(&written),
            vec![PathBuf::from("/elsewhere/draft.md")]
        );
    }

    fn repo_with_ignore(name: &str) -> Scratch {
        let dir = Scratch::new(&format!("watch-{name}"));
        Repository::init(&dir).unwrap();
        std::fs::write(dir.join(".gitignore"), "target/\n").unwrap();
        dir
    }

    // A build writing into target/ must not refresh a pane that would show
    // nothing new.
    #[test]
    fn a_burst_entirely_inside_ignored_paths_is_covered() {
        let dir = repo_with_ignore("ignored");
        let ignored = Ignored::for_root(&dir, None);
        assert!(ignored.covers(&event(&[dir.join("target/debug/app")])));
        assert!(!ignored.covers(&event(&[dir.join("src/main.rs")])));
        assert!(!ignored.covers(&event(&[dir.join("target/x"), dir.join("src/main.rs")])));
    }

    // A build writes thousands of files into one ignored folder: once the
    // folder is known, git is not asked about the rest, and a change to a
    // .gitignore forgets what was known.
    #[test]
    fn an_ignored_folder_is_known_by_its_path_until_a_gitignore_changes() {
        let dir = repo_with_ignore("ignored-folder");
        std::fs::create_dir_all(dir.join("target/debug/deps")).unwrap();
        let ignored = Ignored::for_root(&dir, None);
        assert!(ignored.covers(&event(&[dir.join("target/debug/deps/one.o")])));
        assert_eq!(
            ignored.folders.borrow().get(Path::new("target")),
            Some(&true)
        );
        assert!(ignored.dir_covered(&dir.join("target/release")));
        assert!(!ignored.dir_covered(&dir.join("src")));

        // The folder is no longer ignored once the rule goes, and is seen.
        std::fs::write(dir.join(".gitignore"), "").unwrap();
        ignored.heed(&event(&[dir.join(".gitignore")]));
        assert!(ignored.folders.borrow().is_empty());
        assert!(!ignored.covers(&event(&[dir.join("target/debug/deps/one.o")])));
    }

    // A commit in a plain repository writes only under .git, which git itself
    // reports as ignored.
    #[test]
    fn a_commit_is_never_covered() {
        let dir = repo_with_ignore("commit");
        let ignored = Ignored::for_root(&dir, None);
        assert!(!ignored.covers(&event(&[dir.join(".git/index")])));
        assert!(!ignored.covers(&event(&[dir.join(".git/HEAD"), dir.join("target/x")])));
    }

    // Unsure means not ignored: a spurious refresh is cheap, a missed one is not.
    #[test]
    fn without_a_repository_nothing_is_covered() {
        let dir = Scratch::new("watch-norepo");
        let ignored = Ignored::with(&dir, None);
        assert!(!ignored.covers(&event(&[dir.join("target/debug/app")])));
        assert!(!ignored.covers(&event(&[])));
    }

    /// A repository with a linked worktree under it, and the worktree's path.
    fn repo_with_worktree(name: &str) -> (Scratch, PathBuf) {
        let dir = Scratch::new(&format!("watch-{name}"));
        let git = |args: &[&str], at: &Path| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(at)
                .output()
                .expect("git should be installed");
        };
        git(&["init", "-q", "-b", "main"], &dir);
        git(&["config", "user.email", "test@example.com"], &dir);
        git(&["config", "user.name", "Test"], &dir);
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        git(&["add", "-A"], &dir);
        git(&["commit", "-qm", "one"], &dir);
        let tree = dir.join(".claude/worktrees/feature");
        git(
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feature",
                "--",
                &tree.to_string_lossy(),
            ],
            &dir,
        );
        (dir, tree)
    }

    // A commit made in a worktree writes under the main repository, which is
    // outside the tree the watcher is on.
    #[test]
    fn a_worktree_index_is_watched_where_git_keeps_it() {
        let (dir, tree) = repo_with_worktree("admin");
        let admin = admin_dir(&tree).expect("a linked worktree keeps its index elsewhere");
        assert!(
            real(&admin).starts_with(real(&dir).join(".git")),
            "{}",
            admin.display()
        );
        assert!(is_interesting(&admin.join("index")));
    }

    // A project holding its own worktrees sees every write and every git run
    // in them. Status shows each as one untracked folder whatever happens
    // inside it, so none of that is a change to the project.
    #[test]
    fn work_inside_a_nested_repository_is_covered() {
        let (dir, tree) = repo_with_worktree("nested");
        let ignored = Ignored::for_root(&dir, None);
        assert!(ignored.covers(&event(&[tree.join("a.txt")])));
        assert!(ignored.covers(&event(&[tree.join("src/deep/new.png")])));
        assert!(ignored.covers(&event(&[dir.join(".git/worktrees/feature/index")])));
        assert!(!ignored.covers(&event(&[dir.join("a.txt")])));
        assert!(!ignored.covers(&event(&[dir.join(".git/index")])));
        assert!(!ignored.covers(&event(&[dir.join(".git/HEAD")])));
        assert!(!ignored.covers(&event(std::slice::from_ref(&tree))));
        assert!(!ignored.covers(&event(&[tree.join("a.txt"), dir.join("a.txt")])));
    }

    // A deleted nested repository has no .git left, so its last events
    // refresh the project, which shows the folder gone.
    #[test]
    fn a_deleted_nested_repository_is_not_covered() {
        let (dir, tree) = repo_with_worktree("nested-gone");
        let ignored = Ignored::for_root(&dir, None);
        std::fs::remove_dir_all(&tree).unwrap();
        assert!(!ignored.covers(&event(&[tree.join("a.txt")])));
        assert!(!ignored.covers(&event(std::slice::from_ref(&tree))));
    }

    // Git still reports the files a project tracks in a folder, whatever
    // repository has been made in it since.
    #[test]
    fn a_tracked_folder_holding_a_repository_is_not_covered() {
        let (dir, _) = repo_with_worktree("nested-tracked");
        let ignored = Ignored::for_root(&dir, None);
        let vendored = dir.join("v");
        std::fs::create_dir_all(&vendored).unwrap();
        std::fs::write(vendored.join("a.txt"), "one\n").unwrap();
        let repo = Repository::open(&dir).unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("v/a.txt")).unwrap();
        index.write().unwrap();
        Repository::init(&vendored).unwrap();
        assert!(!ignored.covers(&event(&[vendored.join("a.txt")])));
        assert!(!ignored.covers(&event(&[vendored.join("new.txt")])));
    }

    // A build in a nested repository sends thousands of events, and once
    // one is worth a refresh the rest need not be asked about.
    #[test]
    fn a_burst_stops_asking_once_it_is_worth_a_refresh() {
        let (sender, receiver) = channel::<notify::Result<Event>>();
        for n in 0..5 {
            sender
                .send(event(&[PathBuf::from(format!("/repo/{n}"))]))
                .unwrap();
        }
        let shown = Shown::default();
        shown.set(&[PathBuf::from("/repo/4")]);
        let asked = std::cell::Cell::new(0);
        let tree = |_: &notify::Result<Event>| {
            asked.set(asked.get() + 1);
            true
        };
        let burst = gather(
            &event(&[PathBuf::from("/repo/first")]),
            &receiver,
            false,
            tree,
            |_| true,
            &shown,
        )
        .expect("the watcher is still there");
        assert!(burst.worth_it);
        assert_eq!(asked.get(), 1);
        assert_eq!(burst.hits, vec![PathBuf::from("/repo/4")]);
        assert!(!burst.flooded);
        drop(sender);
    }

    // A dirty submodule is a change to the project that holds it.
    #[test]
    fn work_inside_a_submodule_is_not_covered() {
        let dir = Scratch::new("watch-submodule");
        let outer = Repository::init(&dir).unwrap();
        let url = format!("file://{}", dir.join("elsewhere").display());
        outer
            .submodule(&url, Path::new("m"), true)
            .unwrap()
            .open()
            .unwrap();
        assert!(dir.join("m/.git").is_file());
        let ignored = Ignored::for_root(&dir, None);
        assert!(!ignored.covers(&event(&[dir.join("m/a.txt")])));
    }

    // A repository's own index is already inside what is being watched.
    #[test]
    fn a_plain_repository_has_nothing_else_to_watch() {
        let (dir, _) = repo_with_worktree("admin-own");
        assert_eq!(admin_dir(&dir), None);
    }

    /// A registry on `root` in `mode`, its watcher's events dropped.
    fn registry(root: &Path, mode: Mode, budget: usize) -> Registry {
        let (sender, _) = channel();
        let watcher = notify::recommended_watcher(|_: notify::Result<Event>| {}).unwrap();
        let tuning = Tuning {
            mode,
            budget,
            poll_every: Duration::from_millis(100),
        };
        let mut registry = Registry::new(root.to_path_buf(), watcher, sender, tuning);
        if mode == Mode::PerFolder {
            registry.folders.insert(root.to_path_buf());
        }
        registry
    }

    // A shown file the tree's watches see needs nothing more; any other is
    // watched through its directory, when the directory exists. Watched
    // whole, that is every file under the tree; folder by folder, not one
    // in an ignored folder.
    #[test]
    fn shown_files_are_watched_by_directory_where_the_tree_watch_misses_them() {
        let dir = repo_with_ignore("shown-dirs");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        let elsewhere = Scratch::new("watch-shown-elsewhere");
        let files = [
            dir.join("docs/a.md"),
            dir.join("target/b.md"),
            elsewhere.join("c.md"),
            PathBuf::from("/nowhere/at/all/d.md"),
        ];
        let shown = Shown::default();
        let mut whole = registry(&dir, Mode::Whole, usize::MAX);
        whole.attach_shown(&shown, &files);
        assert_eq!(whole.dirs, HashSet::from([elsewhere.to_path_buf()]));

        let mut each = registry(&dir, Mode::PerFolder, usize::MAX);
        each.sync(&Ignored::for_root(&dir, None));
        each.attach_shown(&shown, &files);
        assert_eq!(
            each.dirs,
            HashSet::from([elsewhere.to_path_buf(), dir.join("target")])
        );
        // Only the directory outside the tree is not the tree moving.
        assert!(shown.only_outside(&event(&[elsewhere.join("c.md")])));
        assert!(!shown.only_outside(&event(&[dir.join("target/b.md")])));
    }

    use crate::events::testing::Recorder;
    use std::time::Instant;

    /// The shown files the sink was told changed, each once, in the order
    /// it was told of them.
    fn told(recorder: &Recorder) -> Vec<PathBuf> {
        let mut told = Vec::new();
        for (name, payload) in recorder.events.lock().unwrap().iter() {
            if name != SHOWN_CHANGED {
                continue;
            }
            for path in payload.as_array().into_iter().flatten() {
                let path = PathBuf::from(path.as_str().unwrap_or_default());
                if !told.contains(&path) {
                    told.push(path);
                }
            }
        }
        told
    }

    /// What `told` holds besides the marks.
    fn told_unmarked(recorder: &Recorder) -> Vec<PathBuf> {
        told(recorder)
            .into_iter()
            .filter(|path| {
                !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("mark-"))
            })
            .collect()
    }

    /// Waits for the sink to be told `file` changed. The bound is only for
    /// a watcher that never tells.
    fn until_told(recorder: &Recorder, file: &Path) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !told(recorder).iter().any(|path| path == file) {
            assert!(
                Instant::now() < deadline,
                "never told of {}; the sink saw {:?}",
                file.display(),
                recorder.events.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Makes a new file in `dir`, shows it beside the others, writes it,
    /// and waits for the sink to be told of it. A watcher reports what
    /// happened in a directory in the order it happened, so by then
    /// whatever happened in `dir` before has been told as well.
    fn mark(watchers: &Watchers, recorder: &Recorder, shown: &mut Vec<PathBuf>, dir: &Path) {
        let mark = dir.join(format!("mark-{}", uuid::Uuid::new_v4().simple()));
        // There before it is shown, so that it resolves to the path the
        // watcher reports it by.
        std::fs::write(&mark, "made").unwrap();
        shown.push(mark.clone());
        watch_shown(watchers, shown);
        std::fs::write(&mark, "written").unwrap();
        until_told(recorder, &mark);
    }

    // A document presented from outside the tree, or a file the tree
    // watcher would ignore, is still news when it changes.
    #[test]
    fn a_change_to_a_shown_file_is_emitted_wherever_it_is() {
        let dir = repo_with_ignore("shown-change");
        let elsewhere = Scratch::new("watch-shown-change-elsewhere");
        let outside = elsewhere.join("draft.md");
        std::fs::write(&outside, "one\n").unwrap();
        let target = dir.join("target");
        std::fs::create_dir_all(&target).unwrap();
        let ignored = target.join("shot.png");
        std::fs::write(&ignored, "x").unwrap();

        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn Sink> = Arc::clone(&recorder) as Arc<dyn Sink>;
        let watchers = Watchers::default();
        // The tree by its real path: what git ignores is looked up by an
        // event's place under the root, and the watcher reports real paths.
        watch(sink, &watchers, real(&dir), None).unwrap();
        let mut shown = vec![outside.clone(), ignored.clone()];
        watch_shown(&watchers, &shown);
        // macOS may still deliver the writes made before the watch began.
        // They come ahead of the marks, and are cleared with them.
        mark(&watchers, &recorder, &mut shown, &elsewhere);
        mark(&watchers, &recorder, &mut shown, &target);
        recorder.events.lock().unwrap().clear();

        std::fs::write(&outside, "two\n").unwrap();
        until_told(&recorder, &outside);
        // Whatever else the write is news of has been told by the time the
        // mark after it has.
        mark(&watchers, &recorder, &mut shown, &elsewhere);
        assert_eq!(told_unmarked(&recorder), [outside.as_path()]);
        let seen = recorder.events.lock().unwrap().clone();
        assert!(
            !seen.iter().any(|(name, _)| name == GIT_CHANGED),
            "a file outside the tree is not the tree moving, but the sink saw {seen:?}"
        );

        recorder.events.lock().unwrap().clear();
        std::fs::write(&ignored, "y").unwrap();
        until_told(&recorder, &ignored);
        mark(&watchers, &recorder, &mut shown, &target);
        assert_eq!(told_unmarked(&recorder), [ignored.as_path()]);

        // Shown no more: a change is nobody's news. The marks there keep
        // its directory watched, so the mark after the change is told only
        // after whatever the change was going to tell.
        shown.retain(|file| file != &outside);
        watch_shown(&watchers, &shown);
        recorder.events.lock().unwrap().clear();
        std::fs::write(&outside, "three\n").unwrap();
        mark(&watchers, &recorder, &mut shown, &elsewhere);
        let seen = recorder.events.lock().unwrap().clone();
        assert!(
            told_unmarked(&recorder).is_empty()
                && !seen.iter().any(|(name, _)| name == GIT_CHANGED),
            "the draft is not shown, but the sink saw {seen:?}"
        );

        // A viewer showing nothing has nothing outside the tree watched.
        watch_shown(&watchers, &[]);
        let current = watchers.current.lock().unwrap();
        assert!(current
            .as_ref()
            .unwrap()
            .registry
            .lock()
            .unwrap()
            .dirs
            .is_empty());
        drop(current);

        // And the system agrees, where a watch ends at once: with only
        // marks under the tree shown, a write to the draft is no news at
        // all, the tree's least of all. The first mark is told after
        // whatever was still on its way from the directory let go; Windows
        // ends a watch in its own time, so there the set above is the check.
        #[cfg(not(windows))]
        {
            let mut inside = Vec::new();
            mark(&watchers, &recorder, &mut inside, &target);
            recorder.events.lock().unwrap().clear();
            std::fs::write(&outside, "four\n").unwrap();
            mark(&watchers, &recorder, &mut inside, &target);
            let seen = recorder.events.lock().unwrap().clone();
            assert!(
                told_unmarked(&recorder).is_empty()
                    && !seen.iter().any(|(name, _)| name == GIT_CHANGED),
                "the draft's directory is let go, but the sink saw {seen:?}"
            );
        }
        unwatch(&watchers);
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < deadline, "never {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn per_folder(budget: usize) -> Tuning {
        Tuning {
            mode: Mode::PerFolder,
            budget,
            poll_every: Duration::from_millis(100),
        }
    }

    fn folders_of(watchers: &Watchers) -> HashSet<PathBuf> {
        let current = watchers.current.lock().unwrap();
        let registry = current.as_ref().unwrap().registry.lock().unwrap();
        registry.folders.clone()
    }

    fn refreshed(recorder: &Recorder) -> bool {
        recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|(name, _)| name == GIT_CHANGED)
    }

    // Folder by folder, an ignored folder, a nested repository and the
    // repository's objects take no watch at all, so node_modules or target
    // cost nothing against the system's limit.
    #[test]
    fn a_tree_watched_per_folder_skips_what_cannot_show() {
        let (dir, tree) = repo_with_worktree("per-folder-skips");
        let dir = real(&dir);
        std::fs::write(dir.join(".gitignore"), "target/\n").unwrap();
        for folder in ["src/deep", "target/debug/deps", "empty"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        std::fs::create_dir_all(tree.join("inside")).unwrap();
        let mut registry = registry(&dir, Mode::PerFolder, usize::MAX);
        registry.sync(&Ignored::for_root(&dir, None));
        let watched: HashSet<PathBuf> = registry
            .folders
            .iter()
            .map(|path| path.strip_prefix(&dir).unwrap().to_path_buf())
            .collect();
        let expected: HashSet<PathBuf> = [
            "",
            ".git",
            ".git/info",
            ".claude",
            ".claude/worktrees",
            "src",
            "src/deep",
            "empty",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(watched, expected);
        assert!(registry.polled.is_empty());
    }

    // A folder made in the tree is watched as it appears, deep ones with
    // it, and one made in an ignored folder is not; a folder removed is
    // let go.
    #[test]
    fn a_tree_watched_per_folder_follows_its_folders() {
        let dir = repo_with_ignore("per-folder-follows");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn Sink> = Arc::clone(&recorder) as Arc<dyn Sink>;
        let watchers = Watchers::default();
        watch_with(sink, &watchers, dir.clone(), None, per_folder(usize::MAX)).unwrap();
        until("watched src", || {
            folders_of(&watchers).contains(&dir.join("src"))
        });

        std::fs::create_dir_all(dir.join("target/release")).unwrap();
        std::fs::create_dir_all(dir.join("src/new/deep")).unwrap();
        until("watched the new folders", || {
            folders_of(&watchers).contains(&dir.join("src/new/deep"))
        });
        let watched = folders_of(&watchers);
        assert!(!watched.contains(&dir.join("target")));
        assert!(!watched.contains(&dir.join("target/release")));

        recorder.events.lock().unwrap().clear();
        std::fs::write(dir.join("src/new/deep/a.txt"), "a").unwrap();
        until("refreshed for a file in a new folder", || {
            refreshed(&recorder)
        });

        std::fs::remove_dir_all(dir.join("src/new")).unwrap();
        until("let go of the removed folders", || {
            let watched = folders_of(&watchers);
            !watched.contains(&dir.join("src/new")) && !watched.contains(&dir.join("src/new/deep"))
        });

        // Made again, it is watched again.
        std::fs::create_dir_all(dir.join("src/new")).unwrap();
        until("watched the folder made again", || {
            folders_of(&watchers).contains(&dir.join("src/new"))
        });
        recorder.events.lock().unwrap().clear();
        std::fs::write(dir.join("src/new/b.txt"), "b").unwrap();
        until("refreshed for a file in a folder made again", || {
            refreshed(&recorder)
        });
        unwatch(&watchers);
    }

    // Past the budget, the deepest folders are polled instead, and a write
    // in one still refreshes the pane.
    #[test]
    fn folders_past_the_budget_are_polled() {
        let dir = repo_with_ignore("per-folder-budget");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn Sink> = Arc::clone(&recorder) as Arc<dyn Sink>;
        let watchers = Watchers::default();
        watch_with(sink, &watchers, dir.clone(), None, per_folder(3)).unwrap();
        let polled = || {
            let current = watchers.current.lock().unwrap();
            let registry = current.as_ref().unwrap().registry.lock().unwrap();
            registry.polled.clone()
        };
        until("polled the deepest folder", || {
            polled().contains(&dir.join("a/b"))
        });
        let watched = folders_of(&watchers);
        assert_eq!(watched.len(), 3, "{watched:?}");
        assert!(watched.contains(&dir) && watched.contains(&dir.join(".git")));
        assert!(!watched.contains(&dir.join("a/b")));

        recorder.events.lock().unwrap().clear();
        std::fs::write(dir.join("a/b/new.txt"), "new").unwrap();
        until("refreshed for a file in a polled folder", || {
            refreshed(&recorder)
        });
        unwatch(&watchers);
    }

    // The repository's own exclude list and the global one change what is
    // ignored as a .gitignore does: the folders known are forgotten, and
    // a folder ignored no more is watched again.
    #[test]
    fn every_list_of_ignored_paths_forgets_the_folders() {
        let dir = repo_with_ignore("rules");
        let dir = real(&dir);
        std::fs::write(dir.join(".gitignore"), "").unwrap();
        std::fs::write(dir.join(".git/info/exclude"), "build/\n").unwrap();
        std::fs::create_dir_all(dir.join("build/out")).unwrap();
        let global = dir.join("global-ignore");
        let ignored = Ignored::for_root(&dir, Some(global.clone()));
        let mut registry = registry(&dir, Mode::PerFolder, usize::MAX);
        registry.sync(&ignored);
        assert!(!registry.folders.contains(&dir.join("build")));
        assert_eq!(
            ignored.folders.borrow().get(Path::new("build")),
            Some(&true)
        );

        std::fs::write(dir.join(".git/info/exclude"), "").unwrap();
        ignored.heed(&event(&[dir.join(".git/info/exclude")]));
        assert!(ignored.moved.take());
        assert!(ignored.folders.borrow().is_empty());
        registry.sync(&ignored);
        assert!(registry.folders.contains(&dir.join("build/out")));

        ignored.folder_covered(ignored.repo.as_ref().unwrap(), Path::new("build"));
        ignored.heed(&event(std::slice::from_ref(&global)));
        assert!(ignored.moved.take());
        assert!(ignored.folders.borrow().is_empty());

        // A change to the exclude list is itself worth a refresh.
        assert!(interesting(&event(&[dir.join(".git/info/exclude")])));
    }

    // The folders of every event in a burst are learned, not only those
    // before the first worth a refresh, so the next burst into them is
    // dismissed by path.
    #[test]
    fn a_burst_learns_the_ignored_folders_of_every_event() {
        let dir = repo_with_ignore("learns");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let ignored = Ignored::for_root(&dir, None);
        let (sender, receiver) = channel::<notify::Result<Event>>();
        sender.send(event(&[dir.join("target/debug/app")])).unwrap();
        let burst = gather(
            &event(&[dir.join("src/main.rs")]),
            &receiver,
            false,
            |event| !ignored.covers(event),
            |event| ignored.news(event),
            &Shown::default(),
        )
        .unwrap();
        assert!(burst.worth_it);
        assert_eq!(
            ignored.folders.borrow().get(Path::new("target/debug")),
            Some(&true)
        );
        assert!(!ignored.news(&event(&[dir.join("target/debug/other")])));
        assert!(ignored.news(&event(&[dir.join("src/lib.rs")])));
        drop(sender);
    }

    fn noise(n: usize) -> notify::Result<Event> {
        event(&[PathBuf::from(format!("/repo/flood/{n}"))])
    }

    // A burst of more changes than a flood waits longer to settle, and
    // gives one refresh once it does.
    #[test]
    fn a_flooded_burst_waits_longer_to_settle() {
        let (sender, receiver) = channel::<notify::Result<Event>>();
        for n in 0..=FLOOD {
            sender.send(noise(n)).unwrap();
        }
        let started = Instant::now();
        let burst = gather(
            &noise(0),
            &receiver,
            false,
            |_| true,
            |_| true,
            &Shown::default(),
        )
        .unwrap();
        assert!(started.elapsed() >= FLOODED.quiet);
        assert!(burst.worth_it);
        // It settled, so the next burst starts calm.
        assert!(!burst.flooded);
        drop(sender);
    }

    // A stream that never settles still refreshes now and then; the burst
    // after one cut off waits at the flooded pace, and is cut off in turn.
    #[test]
    fn a_stream_that_never_settles_is_cut_off() {
        let (sender, receiver) = channel::<notify::Result<Event>>();
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = std::thread::spawn({
            let done = Arc::clone(&done);
            move || {
                let mut n = 0;
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    if sender.send(noise(n)).is_err() {
                        return;
                    }
                    n += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });
        let calm = gather(
            &noise(0),
            &receiver,
            false,
            |_| true,
            |_| true,
            &Shown::default(),
        )
        .unwrap();
        assert!(calm.flooded);
        let started = Instant::now();
        let flooded = gather(
            &noise(0),
            &receiver,
            true,
            |_| true,
            |_| true,
            &Shown::default(),
        )
        .unwrap();
        let took = started.elapsed();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        writer.join().unwrap();
        assert!(took >= FLOODED.most, "{took:?}");
        assert!(flooded.flooded && flooded.worth_it);
    }

    // Events the system lost are worth a refresh: what they were is not
    // known.
    #[test]
    fn lost_events_are_worth_a_refresh() {
        let lost = Ok(Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan));
        assert!(interesting(&lost));
        let ignored = Ignored::with(Path::new("/repo"), None);
        assert!(!ignored.covers(&lost));
    }

    #[test]
    fn a_fresh_registry_holds_nothing() {
        let watchers = Watchers::default();
        assert!(watchers.current.lock().unwrap().is_none());
    }

    #[test]
    fn unwatching_nothing_is_not_an_error() {
        let watchers = Watchers::default();
        unwatch(&watchers);
        assert!(watchers.current.lock().unwrap().is_none());
    }
}
