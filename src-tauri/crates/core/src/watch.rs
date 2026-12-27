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
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use git2::Repository;
use notify::event::{ModifyKind, RenameMode};
use notify::{Config, Event, EventKind, PollWatcher, RecursiveMode, Watcher as _};

use crate::events::Sink;

mod backend;
pub(crate) use backend::{Backend, FileWatcher, Stream};

#[cfg(not(target_os = "macos"))]
type TreeWatcher = FileWatcher;

#[cfg(not(target_os = "macos"))]
fn tree_watcher(
    backend: Backend,
    sender: Sender<notify::Result<Event>>,
) -> notify::Result<TreeWatcher> {
    backend.open(move |event| drop(sender.send(event)))
}

// Changing the paths of an FSEvents stream stops and recreates it from
// "now", losing pending changes on unrelated paths. The recursive tree and
// each additional location keep their streams until that watch ends.
#[cfg(target_os = "macos")]
struct TreeWatcher {
    backend: Backend,
    sender: Sender<notify::Result<Event>>,
    streams: HashMap<PathBuf, FileWatcher>,
}

#[cfg(target_os = "macos")]
fn tree_watcher(
    backend: Backend,
    sender: Sender<notify::Result<Event>>,
) -> notify::Result<TreeWatcher> {
    Ok(TreeWatcher {
        backend,
        sender,
        streams: HashMap::new(),
    })
}

#[cfg(target_os = "macos")]
impl TreeWatcher {
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        let sender = self.sender.clone();
        let stream = self
            .backend
            .subscribe(path, mode, move |event| drop(sender.send(event)))?;
        self.streams.insert(path.to_owned(), stream);
        Ok(())
    }

    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        self.streams
            .remove(path)
            .map(drop)
            .ok_or_else(notify::Error::watch_not_found)
    }
}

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

/// How often the folders past the budget are looked at, when there are
/// up to `POLLED_AT_PACE` of them. Each such share more stretches the
/// interval by as much again, up to `POLL_MOST`, so the poller's one thread
/// is not kept statting folders all the time.
const POLL_EVERY: Duration = Duration::from_secs(3);
const POLLED_AT_PACE: usize = 2048;
const POLL_MOST: Duration = Duration::from_secs(30);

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
    backend: Backend,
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
                backend: Backend::Native,
                mode: Mode::PerFolder,
                budget: watch_limit().unwrap_or(WATCH_LIMIT) / WATCH_SHARE,
                poll_every: POLL_EVERY,
            }
        } else {
            Self {
                backend: Backend::Native,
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

#[cfg(any(test, target_os = "macos"))]
pub(crate) fn rescan(path: &Path) -> Event {
    Event::new(EventKind::Other)
        .set_flag(notify::event::Flag::Rescan)
        .add_path(path.to_owned())
}

/// A rescan without paths covers the whole subscription. FSEvents reports
/// canonical paths, while the viewer and settings may use a link.
pub(crate) fn rescans(event: &Event, path: &Path) -> bool {
    event.need_rescan()
        && (event.paths.is_empty()
            || event.paths.iter().any(|root| {
                path.starts_with(root)
                    || real(path).starts_with(root)
                    || path
                        .parent()
                        .is_some_and(|parent| real(parent).starts_with(root))
            }))
}

/// The files the viewer shows, as the window gave them and resolved, since
/// a watcher reports a file by its real path and the window may know it
/// through a symlink.
#[derive(Default)]
struct Shown {
    given: Mutex<Vec<PathBuf>>,
    known: Mutex<HashSet<PathBuf>>,
    /// The directories outside the tree watched for them, now or earlier
    /// under the same watcher, as given and resolved: a change in one of
    /// those is not the tree moving.
    outside: Mutex<HashSet<PathBuf>>,
    /// The state last announced, so delayed duplicate events do
    /// not make the viewer read the same file again.
    states: Mutex<HashMap<PathBuf, Option<FileState>>>,
}

#[derive(Clone, Debug, PartialEq)]
enum FileState {
    Missing,
    Present {
        len: u64,
        modified: std::time::SystemTime,
        #[cfg(unix)]
        identity: (u64, u64, i64, i64),
    },
}

impl FileState {
    fn of(path: &Path) -> Option<Self> {
        let meta = match std::fs::metadata(path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Some(Self::Missing);
            }
            Err(_) => return None,
        };
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Some(Self::Present {
            len: meta.len(),
            modified: meta.modified().ok()?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        })
    }
}

impl Shown {
    fn set(&self, files: &[PathBuf]) {
        let mut known = HashSet::new();
        for file in files {
            known.insert(file.clone());
            known.insert(real(file));
        }
        *self.known.lock().expect("shown lock") = known;
        let mut given = self.given.lock().expect("shown lock");
        let mut states = self.states.lock().expect("shown lock");
        states.retain(|file, _| files.contains(file));
        for file in files {
            // The caller supplies paths, not the state it read. The first
            // event must reload even if the change preceded registration.
            states.entry(file.clone()).or_insert(None);
        }
        *given = files.to_vec();
    }

    /// Checks at delivery time: a path removed from the viewer during a
    /// burst no longer needs a reload. Unreadable state remains news.
    fn changed(&self, paths: &[PathBuf]) -> Vec<PathBuf> {
        let mut states = self.states.lock().expect("shown lock");
        paths
            .iter()
            .filter(|path| {
                let Some(before) = states.get_mut(*path) else {
                    return false;
                };
                let now = FileState::of(path);
                let changed = now.is_none() || *before != now;
                *before = now;
                changed
            })
            .cloned()
            .collect()
    }

    fn set_outside(&self, dirs: HashSet<PathBuf>) {
        *self.outside.lock().expect("shown lock") = dirs;
    }

    /// Whether every path of an event is, or is in, one of the `outside`
    /// directories.
    fn only_outside(&self, event: &notify::Result<Event>) -> bool {
        let Ok(event) = event else { return false };
        let outside = self.outside.lock().expect("shown lock");
        if outside.is_empty() || event.paths.is_empty() {
            return false;
        }
        event.paths.iter().all(|path| {
            outside.contains(path)
                || path
                    .parent()
                    .is_some_and(|dir| outside.contains(dir) || outside.contains(&real(dir)))
        })
    }

    /// The paths of an event that are shown files, as the window gave
    /// them. Rescans check the covered files and errors check all files.
    /// Opening a file to read it does not count as a change.
    fn hits(&self, event: &notify::Result<Event>) -> Vec<PathBuf> {
        let Ok(event) = event else {
            return self.given.lock().expect("shown lock").clone();
        };
        if event.need_rescan() {
            return self
                .given
                .lock()
                .expect("shown lock")
                .iter()
                .filter(|file| rescans(event, file))
                .cloned()
                .collect();
        }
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
/// `core.excludesFile` names, or git's default under the config home,
/// whether or not it exists yet.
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
    Some(path)
}

/// Whether a notification on a file's directory calls for reading the
/// file again. A directory event may coalesce changes to its contents.
/// Access alone is not news: reading the file must not wake its own reader.
pub(crate) fn concerns(event: &notify::Result<Event>, path: &Path) -> bool {
    let Ok(event) = event else { return true };
    if event.need_rescan() {
        return rescans(event, path);
    }
    if accessed(event) {
        return false;
    }
    event.paths.iter().any(|touched| {
        touched.file_name() == path.file_name()
            || path
                .parent()
                .is_some_and(|parent| real(touched) == real(parent))
    })
}

fn real(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The inode of the folder at `path`, where the system has them.
fn inode(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::symlink_metadata(path).ok().map(|meta| meta.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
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
    // Dropping the old registry drops its watchers and with them the last
    // senders, which ends the thread that was debouncing them; the flag
    // stops it sooner when it is mid-burst.
    if let Some(active) = current.take() {
        active.stop.stop();
    }

    let (sender, receiver) = channel::<notify::Result<Event>>();
    let mut watcher = tree_watcher(tuning.backend, sender.clone())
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

    let mut registry = Registry::new(root.clone(), watcher, sender, tuning);
    registry.set_global(global.clone());
    if tuning.mode == Mode::PerFolder {
        registry.folders.insert(root.clone());
    }
    let shown = watchers.shown.given.lock().expect("shown lock").clone();
    registry.attach_shown(&watchers.shown, &shown);
    let stop = Arc::new(Stop::default());
    registry.stop = Arc::clone(&stop);
    let registry = Arc::new(Mutex::new(registry));

    std::thread::spawn({
        let stop = Arc::clone(&stop);
        let root = root.clone();
        let shown = Arc::clone(&watchers.shown);
        // Weak, so the registry and its watchers go with the `Active` that
        // owns them, and the channel closes behind them.
        let registry = Arc::downgrade(&registry);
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
    let current = watchers.current.lock().expect("watchers lock");
    watchers.shown.set(files);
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
        registry.extra = Some(extra.clone());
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
    watcher: TreeWatcher,
    /// The tree's folders watched one by one, when it is watched per folder.
    folders: HashSet<PathBuf>,
    /// The most folders watched one by one; past it they are polled.
    budget: usize,
    /// The folders past the budget, what polls them, and how often.
    polled: HashSet<PathBuf>,
    poller: Option<PollWatcher>,
    poll_every: Duration,
    polling_at: Duration,
    /// The pace last written to the log.
    told: Option<Duration>,
    sender: Sender<notify::Result<Event>>,
    /// The directories watched for the shown files.
    dirs: HashSet<PathBuf>,
    /// Every directory outside the tree this watcher has watched for a
    /// shown file, as given and resolved.
    outside: HashSet<PathBuf>,
    /// The hook's file, once it is watched.
    extra: Option<PathBuf>,
    /// The global excludes file, as configured and resolved, and the
    /// directory it is in, watched so the file is seen when it is made.
    global: Option<(PathBuf, PathBuf)>,
    global_dir: Option<PathBuf>,
    /// Whether the global excludes file itself is watched.
    global_watched: bool,
    /// The inode of each folder watched one by one, when it was watched.
    inodes: HashMap<PathBuf, u64>,
    /// Set when the tree is no longer watched, which ends a walk under way.
    stop: Arc<Stop>,
    /// Set when the watches may no longer match the tree: the system lost
    /// events, or a folder appeared that was not seen being made.
    stale: bool,
}

impl Registry {
    fn new(
        root: PathBuf,
        watcher: TreeWatcher,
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
            polling_at: tuning.poll_every,
            told: None,
            sender,
            dirs: HashSet::new(),
            outside: HashSet::new(),
            extra: None,
            global: None,
            global_dir: None,
            global_watched: false,
            inodes: HashMap::new(),
            stop: Arc::new(Stop::default()),
            stale: false,
        }
    }

    /// Watches the global excludes file at `file`, and its directory, in
    /// place of the one watched before.
    fn set_global(&mut self, file: Option<PathBuf>) {
        // An FSEvents directory stream follows replacements by path.
        // A symlink can point outside that directory.
        let needs_file = |path: &Path, directory: &Option<PathBuf>| {
            path.is_file()
                && (!cfg!(target_os = "macos") || directory.is_none() || path.is_symlink())
        };
        let same = self.global.as_ref().map(|(given, _)| given) == file.as_ref()
            && file.as_deref().is_none_or(|file| {
                self.global_watched == needs_file(file, &self.global_dir)
                    && self.global_dir.is_some() == file.parent().is_some_and(Path::is_dir)
            });
        if same {
            return;
        }
        self.global_watched = false;
        if let Some((given, _)) = self.global.take() {
            let _ = self.watcher.unwatch(&given);
        }
        if let Some(dir) = self.global_dir.take() {
            if dir != self.root && !self.dirs.contains(&dir) && !self.folders.contains(&dir) {
                let _ = self.watcher.unwatch(&dir);
            }
        }
        let Some(file) = file else { return };
        if let Some(dir) = file.parent().filter(|dir| dir.is_dir()) {
            // Rewatching the root non-recursively would replace its tree watch.
            if dir == self.root
                || self.dirs.contains(dir)
                || self.folders.contains(dir)
                || self.watcher.watch(dir, RecursiveMode::NonRecursive).is_ok()
            {
                self.global_dir = Some(dir.to_path_buf());
            }
        }
        // The file itself too, since a link to it is followed to where it
        // is changed, which may be another directory.
        if needs_file(&file, &self.global_dir) {
            self.global_watched = self
                .watcher
                .watch(&file, RecursiveMode::NonRecursive)
                .is_ok();
        }
        self.global = Some((file.clone(), real(&file)));
    }

    #[cfg(any(test, not(target_os = "macos")))]
    fn is_global(&self, path: &Path) -> bool {
        self.global
            .as_ref()
            .is_some_and(|(given, resolved)| path == given || path == resolved)
    }

    fn add(&mut self, dir: &Path) {
        if self.folders.contains(dir) {
            return;
        }
        // A folder polled is watched instead once there is room again.
        if self.polled.contains(dir) {
            if self.folders.len() >= self.budget {
                return;
            }
            self.unpoll(dir);
        }
        if self.folders.len() < self.budget {
            if self.dirs.contains(dir) {
                self.folders.insert(dir.to_path_buf());
                return;
            }
            match self.watcher.watch(dir, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    self.folders.insert(dir.to_path_buf());
                    if let Some(inode) = inode(dir) {
                        self.inodes.insert(dir.to_path_buf(), inode);
                    }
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
            match self.poller_at(self.polling_at) {
                Some(poller) => self.poller = Some(poller),
                None => return,
            }
        }
        if let Some(poller) = self.poller.as_mut() {
            if poller.watch(dir, RecursiveMode::NonRecursive).is_ok() {
                self.polled.insert(dir.to_path_buf());
            }
        }
    }

    fn poller_at(&self, every: Duration) -> Option<PollWatcher> {
        let sender = self.sender.clone();
        let config = Config::default().with_poll_interval(every);
        PollWatcher::new(move |event| drop(sender.send(event)), config)
            .map_err(|error| {
                eprintln!("watch: could not poll {}: {error}", self.root.display());
            })
            .ok()
    }

    fn unpoll(&mut self, dir: &Path) {
        if self.polled.remove(dir) {
            if let Some(poller) = self.poller.as_mut() {
                let _ = poller.unwatch(dir);
            }
        }
    }

    /// Sets how often the polled folders are looked at by how many there
    /// are, and says so when it changes.
    fn pace(&mut self) {
        let every = poll_pace(self.polled.len(), self.poll_every);
        if self.polled.is_empty() {
            if self.poller.take().is_some() {
                eprintln!("watch: no folder of {} is polled now", self.root.display());
            }
            self.polling_at = self.poll_every;
            self.told = None;
            return;
        }
        if every != self.polling_at || self.poller.is_none() {
            // A new poller takes what it first sees as its baseline, so a
            // change since the last poll goes untold by it. The folder
            // event that changed the count refreshes the pane anyway.
            self.poller = None;
            let Some(mut poller) = self.poller_at(every) else {
                return;
            };
            self.polled
                .retain(|dir| poller.watch(dir, RecursiveMode::NonRecursive).is_ok());
            self.poller = Some(poller);
            self.polling_at = every;
        }
        if self.told == Some(every) {
            return;
        }
        self.told = Some(every);
        eprintln!(
            "watch: {} folders of {} past the {} watched one by one are looked at every {:?}",
            self.polled.len(),
            self.root.display(),
            self.budget,
            every
        );
    }

    /// Whether the folder at `dir` is watched as the folder now there,
    /// and not one that stood there before.
    fn watches(&self, dir: &Path) -> bool {
        self.folders.contains(dir)
            && inode(dir).is_some_and(|now| self.inodes.get(dir) == Some(&now))
    }

    fn forget(&mut self, dir: &Path) {
        self.inodes.remove(dir);
        if self.folders.remove(dir) && !self.dirs.contains(dir) {
            let _ = self.watcher.unwatch(dir);
        }
        self.unpoll(dir);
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
        // Told before the watches change, so that no event of a new watch
        // is judged without it.
        self.tell_outside(shown, &root, &wanted);
        for gone in self.dirs.difference(&wanted) {
            if !self.folders.contains(gone) && self.global_dir.as_ref() != Some(gone) {
                let _ = self.watcher.unwatch(gone);
            }
        }
        for new in wanted.difference(&self.dirs) {
            // The viewer retains its claim on a shared directory when
            // the global excludes file moves elsewhere.
            if !self.folders.contains(new) && self.global_dir.as_ref() != Some(new) {
                let _ = self.watcher.watch(new, RecursiveMode::NonRecursive);
            }
        }
        self.dirs = wanted;
    }

    /// Tells `shown` which directories outside the tree are not the tree
    /// moving: those of the `wanted` ones, and those watched earlier. An
    /// event of an ended watch may still wait to be read, so a directory
    /// stays among them after it is let go, unless the tree's own watches
    /// need what happens in it.
    fn tell_outside(&mut self, shown: &Shown, root: &Path, wanted: &HashSet<PathBuf>) {
        let now: HashSet<PathBuf> = wanted
            .iter()
            .filter(|dir| self.global_dir.as_ref() != Some(*dir))
            .flat_map(|dir| [dir.clone(), real(dir)])
            .filter(|dir| !real(dir).starts_with(root))
            .collect();
        self.outside.extend(now.iter().cloned());
        let own: HashSet<PathBuf> = outside_git_dirs(&self.root)
            .iter()
            .map(PathBuf::as_path)
            .chain(self.global_dir.as_deref())
            .chain(self.extra.as_deref().and_then(Path::parent))
            .map(real)
            .collect();
        shown.set_outside(
            self.outside
                .iter()
                .filter(|dir| now.contains(*dir) || !own.contains(&real(dir)))
                .cloned()
                .collect(),
        );
    }
}

/// How often `polled` folders are looked at, at `every` for the first
/// share of them.
fn poll_pace(polled: usize, every: Duration) -> Duration {
    let shares = polled.div_ceil(POLLED_AT_PACE).max(1);
    every
        .saturating_mul(u32::try_from(shares).unwrap_or(u32::MAX))
        .min(POLL_MOST.max(every))
}

fn lock(registry: &Mutex<Registry>) -> std::sync::MutexGuard<'_, Registry> {
    registry.lock().expect("registry lock")
}

/// Brings the folders watched in line with the tree: every folder whose
/// changes can show, breadth first so a tree past the budget has its upper
/// folders watched and its deepest polled. The tree is walked without
/// holding the registry, which is taken for each folder alone, so a shown
/// file or another tree is not kept waiting for the walk.
fn sync(registry: &Mutex<Registry>, ignored: &Ignored) {
    let root = {
        let mut registry = lock(registry);
        registry.stale = false;
        registry.set_global(ignored.global());
        if registry.mode != Mode::PerFolder {
            return;
        }
        registry.root.clone()
    };
    let mut wanted = HashSet::new();
    walk(ignored, &root, |dir| {
        let mut registry = lock(registry);
        if registry.stop.stopped() {
            return false;
        }
        registry.add(dir);
        wanted.insert(dir.to_path_buf());
        true
    });
    let mut registry = lock(registry);
    if registry.stop.stopped() {
        return;
    }
    let gone: Vec<PathBuf> = registry
        .folders
        .iter()
        .chain(registry.polled.iter())
        .filter(|dir| !wanted.contains(*dir))
        .cloned()
        .collect();
    for dir in gone {
        registry.forget(&dir);
    }
    registry.pace();
}

/// Follows the folders an event made, moved or removed, so the watches
/// keep matching the tree as it changes. A new folder is walked without
/// holding the registry, as `sync` walks.
fn follow(registry: &Mutex<Registry>, event: &notify::Result<Event>, ignored: &Ignored) {
    let Ok(event) = event else {
        lock(registry).stale = true;
        return;
    };
    let mut walks = Vec::new();
    {
        let mut registry = lock(registry);
        if event.need_rescan() {
            registry.stale = true;
        }
        // FSEvents follows paths across replacement.
        #[cfg(not(target_os = "macos"))]
        for path in &event.paths {
            if !event.need_rescan()
                && !accessed(event)
                && registry.is_global(path)
                && path.is_file()
            {
                // A watch on a file follows the file it was put on, which a
                // save by rename replaces.
                let _ = registry.watcher.unwatch(path);
                let _ = registry.watcher.watch(path, RecursiveMode::NonRecursive);
            }
        }
        if registry.mode != Mode::PerFolder {
            return;
        }
        // A rename inotify saw both ends of comes as From, To and then
        // Both; the first two have already followed it.
        let both = matches!(
            event.kind,
            EventKind::Modify(ModifyKind::Name(RenameMode::Both))
        );
        let made = !both
            && matches!(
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
        let git = registry.root.join(".git");
        for path in &event.paths {
            if gone && !path.exists() {
                // A folder removed whole may be told of deepest first, so
                // the outermost watched folder gone with it is let go.
                let mut top = None;
                for dir in path.ancestors() {
                    if !dir.starts_with(&registry.root) || dir == registry.root || dir.exists() {
                        break;
                    }
                    if registry.folders.contains(dir) || registry.polled.contains(dir) {
                        top = Some(dir.to_path_buf());
                    }
                }
                if let Some(top) = top {
                    let under: Vec<PathBuf> = registry
                        .folders
                        .iter()
                        .chain(registry.polled.iter())
                        .filter(|dir| dir.starts_with(&top))
                        .cloned()
                        .collect();
                    for dir in under {
                        registry.forget(&dir);
                    }
                }
            }
            if !made || !std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
                continue;
            }
            // The repository's `info`, made after the watch began, holds
            // the exclude list.
            if *path == git.join("info") {
                registry.add(path);
                continue;
            }
            // A folder made where one was watched before is another folder,
            // and is watched again.
            if path.starts_with(&registry.root)
                && *path != registry.root
                && !inside_git(path.strip_prefix(&registry.root).unwrap_or(path))
                && !ignored.dir_covered(path)
            {
                walks.push(path.clone());
            }
        }
    }
    for start in walks {
        walk(ignored, &start, |dir| {
            let mut registry = lock(registry);
            if registry.stop.stopped() {
                return false;
            }
            // A folder a walk just watched is kept; one that stood here
            // before is another folder, and is watched again.
            if !registry.watches(dir) {
                registry.forget(dir);
                registry.add(dir);
            }
            true
        });
    }
    lock(registry).pace();
}

/// Calls `watch` on each folder from `start` down worth a watch of its
/// own, breadth first, before the folder is read: a folder made in it while
/// the walk goes on is then either read here or reported by the watch. The
/// walk ends when `watch` says to stop.
/// None is inside a folder whose changes cannot show in the status. A
/// repository nested in the tree is watched itself, not inside, so its
/// `.git` going is seen; of the tree's own `.git` only itself and `info`,
/// where the files that matter are.
fn walk(ignored: &Ignored, start: &Path, mut watch: impl FnMut(&Path) -> bool) {
    let git = ignored.root.join(".git");
    let mut queue = VecDeque::from([start.to_path_buf()]);
    while let Some(dir) = queue.pop_front() {
        if !dir.is_dir() {
            continue;
        }
        if !watch(&dir) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let path = entry.path();
            if entry.file_name() == ".git" {
                if path == git {
                    let info = path.join("info");
                    if !watch(&path) || (info.is_dir() && !watch(&info)) {
                        return;
                    }
                }
                continue;
            }
            if !ignored.dir_covered(&path) {
                queue.push_back(path);
            } else if path.join(".git").exists() && !watch(&path) {
                return;
            }
        }
    }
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
    registry: Weak<Mutex<Registry>>,
    ignored: Ignored,
) {
    let emit_changed = || {
        sink.emit(
            GIT_CHANGED,
            serde_json::Value::String(root.to_string_lossy().to_string()),
        );
    };
    // False once the registry is gone, which is the tree no longer watched.
    let resync = || {
        let Some(registry) = registry.upgrade() else {
            return false;
        };
        ignored.set_global(global_excludes(&root));
        sync(&registry, &ignored);
        // Take the snapshot under the same lock as attachment. A concurrent
        // viewer update must never be replaced by an older list from the walk.
        let mut registry = lock(&registry);
        let files = shown.given.lock().expect("shown lock").clone();
        registry.attach_shown(&shown, &files);
        true
    };
    if !resync() {
        return;
    }
    // Folder by folder, the tree is watched only now, and what changed in
    // it while it was being walked was not seen.
    let per_folder = registry
        .upgrade()
        .is_some_and(|registry| lock(&registry).mode == Mode::PerFolder);
    if per_folder && !stop.stopped() {
        emit_changed();
    }
    let mut flooded = false;
    loop {
        // Block until something happens, then wait for the burst to finish.
        let Ok(first) = receiver.recv() else { return };
        if stop.stopped() {
            return;
        }

        let tree = |event: &notify::Result<Event>| ignored.refreshes(event, &shown);
        let every = |event: &notify::Result<Event>| {
            ignored.heed(event);
            if let Some(registry) = registry.upgrade() {
                follow(&registry, event, &ignored);
            }
            ignored.news(event) && !ignored.stray(event) && !shown.only_outside(event)
        };
        let Some(burst) = gather(&first, &receiver, flooded, tree, every, &shown) else {
            return;
        };
        flooded = burst.flooded;

        if stop.stopped() {
            return;
        }
        let stale = registry
            .upgrade()
            .is_some_and(|registry| lock(&registry).stale);
        if (ignored.moved.take() || stale) && !resync() {
            return;
        }
        if burst.worth_it {
            emit_changed();
        }
        let hits = shown.changed(&burst.hits);
        if !hits.is_empty() {
            sink.emit(
                SHOWN_CHANGED,
                serde_json::Value::Array(
                    hits.iter()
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
/// without asking git again. A change to a `.gitignore` outside a covered
/// folder, to the repository's `info/exclude` or config, or to the global
/// excludes file forgets them, as does a repository made or removed in the
/// tree. A folder made, moved or removed is forgotten with every folder
/// under it, since whatever is there next is another folder.
struct Ignored {
    root: PathBuf,
    repo: Option<Repository>,
    /// The global excludes file, as configured and resolved, when there is
    /// one.
    global: RefCell<Option<(PathBuf, PathBuf)>>,
    /// The repository's own exclude list, as git names it and resolved.
    exclude: Option<(PathBuf, PathBuf)>,
    /// Folders by their place under the root, and whether they are covered.
    /// Ordered, so the folders under one are found together.
    folders: RefCell<BTreeMap<PathBuf, bool>>,
    /// Set when what is covered may have changed since it was last taken.
    moved: Cell<bool>,
    /// The project's index file, as git names it and resolved.
    index_file: Option<(PathBuf, PathBuf)>,
    /// The project's index, with the stamp of the file it was read from,
    /// read again only once the file moves.
    index: RefCell<Option<(Option<IndexStamp>, git2::Index)>>,
}

/// What the index file is known by between two reads: its time, size and,
/// where the system has them, inode.
type IndexStamp = (std::time::SystemTime, u64, Option<u64>);

impl Ignored {
    fn for_root(root: &Path, global: Option<PathBuf>) -> Self {
        let ignored = Self::with(root, Repository::open(root).ok());
        ignored.set_global(global);
        ignored
    }

    fn with(root: &Path, repo: Option<Repository>) -> Self {
        let named = |file: PathBuf| {
            let resolved = real(&file);
            (file, resolved)
        };
        let exclude = repo
            .as_ref()
            .map(|repo| named(repo.commondir().join("info").join("exclude")));
        let index_file = repo.as_ref().map(|repo| named(repo.path().join("index")));
        Self {
            root: root.to_path_buf(),
            repo,
            global: RefCell::new(None),
            exclude,
            folders: RefCell::new(BTreeMap::new()),
            moved: Cell::new(false),
            index_file,
            index: RefCell::new(None),
        }
    }

    /// Takes `file` as the global excludes file; one other than before
    /// forgets the folders.
    fn set_global(&self, file: Option<PathBuf>) {
        let mut global = self.global.borrow_mut();
        if global.as_ref().map(|(given, _)| given) == file.as_ref() {
            return;
        }
        if global.is_some() {
            self.folders.borrow_mut().clear();
        }
        *global = file.map(|file| {
            let resolved = real(&file);
            (file, resolved)
        });
    }

    fn global(&self) -> Option<PathBuf> {
        self.global
            .borrow()
            .as_ref()
            .map(|(given, _)| given.clone())
    }

    /// Forgets the folders when the event touches a file of ignore rules
    /// that can apply here, or a repository's directory, either of which
    /// can change which folders are covered; and forgets a folder made,
    /// moved or removed, with the folders under it.
    fn heed(&self, event: &notify::Result<Event>) {
        let Ok(event) = event else { return };
        if event.need_rescan() {
            self.folders.borrow_mut().clear();
            self.moved.set(true);
            return;
        }
        if matches!(
            event.kind,
            EventKind::Create(_)
                | EventKind::Remove(_)
                | EventKind::Modify(ModifyKind::Name(_))
                | EventKind::Any
        ) {
            for path in &event.paths {
                if let Ok(relative) = path.strip_prefix(&self.root) {
                    self.forget_under(relative);
                }
            }
        }
        if event
            .paths
            .iter()
            .any(|path| self.rules(path) && !self.in_covered(path))
        {
            self.folders.borrow_mut().clear();
            self.moved.set(true);
        } else if event.paths.iter().any(|path| named(&self.index_file, path)) {
            self.uncover_tracked();
        }
    }

    /// Forgets each covered folder the index now holds files under, a file
    /// added with `git add -f` say, so it is asked about and watched again.
    /// Only the outermost covered folders are asked: the folders under one
    /// hold nothing it does not.
    fn uncover_tracked(&self) {
        let Some(repo) = self.repo.as_ref() else {
            return;
        };
        let mut tracked = Vec::new();
        let mut outer: Option<PathBuf> = None;
        for (folder, &covered) in self.folders.borrow().iter() {
            if !covered || outer.as_ref().is_some_and(|top| folder.starts_with(top)) {
                continue;
            }
            outer = Some(folder.clone());
            if folder
                .to_str()
                .is_some_and(|name| self.tracked_under(repo, name))
            {
                tracked.push(folder.clone());
            }
        }
        if tracked.is_empty() {
            return;
        }
        for folder in &tracked {
            self.forget_under(folder);
        }
        self.moved.set(true);
    }

    fn refreshes(&self, event: &notify::Result<Event>, shown: &Shown) -> bool {
        if event.as_ref().is_ok_and(Event::need_rescan) {
            return !shown.only_outside(event);
        }
        interesting(event)
            && !self.stray(event)
            && !self.covers(event)
            && !shown.only_outside(event)
    }

    /// Whether the event touches only files in the global excludes file's
    /// directory other than that file, outside the tree. That directory is
    /// watched only to see the file made, and is often the home directory,
    /// which a shell writes to on every command.
    fn stray(&self, event: &notify::Result<Event>) -> bool {
        let Ok(event) = event else { return false };
        let global = self.global.borrow();
        let Some((given, resolved)) = global.as_ref() else {
            return false;
        };
        !event.paths.is_empty()
            && event.paths.iter().all(|path| {
                path != given
                    && path != resolved
                    && !path.starts_with(&self.root)
                    && (path.parent() == given.parent() || path.parent() == resolved.parent())
            })
    }

    fn rules(&self, path: &Path) -> bool {
        let named = |pair: &Option<(PathBuf, PathBuf)>| named(pair, path);
        path.file_name()
            .is_some_and(|name| name == ".gitignore" || name == ".git")
            || (inside_git(path)
                && (path.ends_with("info/exclude") || path.ends_with(".git/config")))
            || named(&self.exclude)
            || named(&self.global.borrow())
    }

    /// Whether a file of rules is in a folder already covered, where it
    /// changes nothing the status shows. A repository's directory counts by
    /// the folder that holds the repository.
    fn in_covered(&self, path: &Path) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return false;
        };
        if relative.starts_with(".git") {
            return false;
        }
        let mut folder = relative.parent();
        if path.file_name().is_some_and(|name| name == ".git") {
            folder = folder.and_then(Path::parent);
        }
        folder
            .filter(|folder| !folder.as_os_str().is_empty())
            .is_some_and(|folder| self.dir_covered(&self.root.join(folder)))
    }

    /// Forgets what is known of the folder `relative` and every folder
    /// under it.
    fn forget_under(&self, relative: &Path) {
        let mut folders = self.folders.borrow_mut();
        if !folders.contains_key(relative) {
            return;
        }
        let under: Vec<PathBuf> = folders
            .range::<Path, _>((
                std::ops::Bound::Included(relative),
                std::ops::Bound::Unbounded,
            ))
            .map(|(folder, _)| folder)
            .take_while(|folder| folder.starts_with(relative))
            .cloned()
            .collect();
        for folder in under {
            folders.remove(&folder);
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
    /// status, not this one's. A file the project tracks is never covered,
    /// whatever rule matches it.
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
        repo.status_should_ignore(relative).unwrap_or(false) && !self.tracked(repo, relative)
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
    /// the project tracks files in is the exception to both: git still
    /// reports those, whatever rule matches the folder or repository has
    /// landed in it since.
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
            || (repo.status_should_ignore(relative).unwrap_or(false)
                && relative
                    .to_str()
                    .is_some_and(|name| !self.tracked_under(repo, name)))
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
                !self.tracked_under(repo, name) && repo.find_submodule(name).is_err()
            })
    }
}

/// Whether `path` is the file `pair` names, as given or resolved.
fn named(pair: &Option<(PathBuf, PathBuf)>, path: &Path) -> bool {
    pair.as_ref()
        .is_some_and(|(given, resolved)| path == given || path == resolved)
}

impl Ignored {
    /// `ask` of the project's index as it stands on disk now. The index is
    /// read again only when its file's stamp moved, or moved too lately to
    /// tell from a write to come. None when it cannot be read.
    fn with_index<T>(&self, repo: &Repository, ask: impl FnOnce(&git2::Index) -> T) -> Option<T> {
        let file = repo.path().join("index");
        // No file yet is an empty index, known by having no stamp.
        let stamp: Option<IndexStamp> = std::fs::metadata(&file)
            .ok()
            .and_then(|meta| Some((meta.modified().ok()?, meta.len(), inode(&file))));
        let young = stamp.is_some_and(|(modified, _, _)| {
            std::time::SystemTime::now()
                .duration_since(modified)
                .map_or(true, |age| age < Duration::from_secs(3))
        });
        let mut held = self.index.borrow_mut();
        if young || held.as_ref().is_none_or(|(was, _)| *was != stamp) {
            let mut index = repo.index().ok()?;
            index.read(false).ok()?;
            *held = Some((stamp, index));
        }
        held.as_ref().map(|(_, index)| ask(index))
    }

    /// Whether the index holds any file under the folder `name`. Unsure
    /// means it does.
    fn tracked_under(&self, repo: &Repository, name: &str) -> bool {
        let prefix = format!("{}/", name.replace('\\', "/"));
        self.with_index(repo, |index| index.find_prefix(prefix.as_str()).is_ok())
            .unwrap_or(true)
    }

    /// Whether the index holds the file at `relative`. Unsure means it
    /// does.
    fn tracked(&self, repo: &Repository, relative: &Path) -> bool {
        self.with_index(repo, |index| index.get_path(relative, 0).is_some())
            .unwrap_or(true)
    }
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

/// Native streams may coalesce or lose individual writes. Keep producing
/// distinct edits until the consumer reports one, leaving room between
/// edits for the tree debounce to settle.
#[cfg(test)]
pub(crate) fn write_until(
    backend: Backend,
    what: &str,
    mut write: impl FnMut(usize),
    mut seen: impl FnMut() -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(120);
    for n in 0.. {
        assert!(Instant::now() < deadline, "never observed {what}");
        write(n);
        let next = match backend {
            Backend::Native => Instant::now() + Duration::from_millis(500),
            Backend::Polling => deadline,
        };
        loop {
            if seen() {
                return;
            }
            if Instant::now() >= next || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn file_readers_heed_directory_and_lost_events_but_not_access() {
        let dir = Scratch::new("file-reader-events");
        let path = dir.join("settings.json");
        assert!(concerns(&event(&[dir.to_path_buf()]), &path));
        assert!(concerns(&event(std::slice::from_ref(&path)), &path));
        assert!(!concerns(&event(&[dir.join("other")]), &path));
        let access = kind_event(
            EventKind::Access(notify::event::AccessKind::Read),
            std::slice::from_ref(&path),
        );
        assert!(!concerns(&access, &path));
        let rescan = Ok(Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan));
        assert!(concerns(&rescan, &path));
        assert!(concerns(&Err(notify::Error::generic("lost events")), &path));
    }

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
        let watcher = tree_watcher(Backend::Polling, sender.clone()).unwrap();
        let tuning = Tuning {
            backend: Backend::Polling,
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

        let each = Mutex::new(registry(&dir, Mode::PerFolder, usize::MAX));
        sync(&each, &Ignored::for_root(&dir, None));
        let mut each = each.into_inner().unwrap();
        each.attach_shown(&shown, &files);
        assert_eq!(
            each.dirs,
            HashSet::from([elsewhere.to_path_buf(), dir.join("target")])
        );
        // Only the directory outside the tree is not the tree moving.
        assert!(shown.only_outside(&event(&[elsewhere.join("c.md")])));
        assert!(!shown.only_outside(&event(&[dir.join("target/b.md")])));
    }

    #[test]
    fn a_missing_root_fails_the_watch_call() {
        let root = Scratch::absent("missing-watch-root");
        let watchers = Watchers::default();
        let error = watch(
            Arc::new(Recorder::default()),
            &watchers,
            root.to_path_buf(),
            None,
        )
        .unwrap_err();
        assert!(error.contains(&root.display().to_string()), "{error}");
        assert!(watchers.current.lock().unwrap().is_none());
    }

    #[test]
    fn global_excludes_in_the_root_preserve_the_recursive_watch() {
        let root = Scratch::new("recursive-excludes");
        let nested = root.join("nested");
        std::fs::create_dir(&nested).unwrap();
        let (sender, receiver) = channel();
        let mut watcher = tree_watcher(Backend::Polling, sender.clone()).unwrap();
        watcher.watch(&root, RecursiveMode::Recursive).unwrap();
        let mut registry = Registry::new(
            root.to_path_buf(),
            watcher,
            sender,
            Tuning {
                mode: Mode::Whole,
                ..per_folder(usize::MAX)
            },
        );
        registry.set_global(Some(root.join("ignore")));
        registry.set_global(None);
        let file = nested.join("edit");
        std::fs::write(&file, "edited").unwrap();
        until(
            "received a nested edit after moving global excludes",
            || {
                receiver
                    .try_iter()
                    .flatten()
                    .any(|event| event.paths.contains(&file))
            },
        );
    }

    #[test]
    fn a_shown_directory_stays_watched_when_global_excludes_moves() {
        let root = Scratch::new("shared-watch-tree");
        let home = Scratch::new("shared-watch-home");
        let other = Scratch::new("shared-watch-other");
        let draft = home.join("draft");
        let (sender, receiver) = channel();
        let watcher = tree_watcher(Backend::Polling, sender.clone()).unwrap();
        let mut registry = Registry::new(
            root.to_path_buf(),
            watcher,
            sender,
            Tuning {
                mode: Mode::Whole,
                ..per_folder(usize::MAX)
            },
        );
        let shown = Shown::default();
        shown.set(std::slice::from_ref(&draft));
        registry.set_global(Some(home.join("ignore")));
        registry.attach_shown(&shown, std::slice::from_ref(&draft));
        registry.set_global(Some(other.join("ignore")));
        std::fs::write(&draft, "edited").unwrap();
        until(
            "received the draft edit without reattaching the viewer",
            || {
                receiver
                    .try_iter()
                    .any(|event| shown.hits(&event).contains(&draft))
            },
        );
        registry.attach_shown(&shown, &[]);
        assert!(registry.watcher.unwatch(&home).is_err());
    }

    // An event of an ended watch may be read after the watch ends.
    #[test]
    fn a_directory_let_go_is_still_not_the_tree_moving() {
        let dir = repo_with_ignore("let-go");
        let dir = real(&dir);
        let elsewhere = Scratch::new("watch-let-go-elsewhere");
        let draft = elsewhere.join("draft.md");
        let late = event(std::slice::from_ref(&draft));
        let shown = Shown::default();
        let mut whole = registry(&dir, Mode::Whole, usize::MAX);
        whole.attach_shown(&shown, std::slice::from_ref(&draft));
        whole.attach_shown(&shown, &[]);
        assert!(whole.dirs.is_empty());
        assert!(shown.only_outside(&late));
        assert!(shown.only_outside(&event(&[elsewhere.to_path_buf()])));
        assert!(!shown.only_outside(&event(&[dir.join("a.txt")])));

        // Another watcher starts over.
        registry(&dir, Mode::Whole, usize::MAX).attach_shown(&shown, &[]);
        assert!(!shown.only_outside(&late));
    }

    // What happens in a directory the tree's watches need is the tree's,
    // once no file in it is shown.
    #[test]
    fn a_directory_the_tree_needs_is_the_trees_once_let_go() {
        let (_dir, tree) = repo_with_worktree("let-go-own");
        let tree = real(&tree);
        let admin = real(&admin_dir(&tree).unwrap());
        let shown = Shown::default();
        let mut whole = registry(&tree, Mode::Whole, usize::MAX);
        whole.attach_shown(&shown, &[admin.join("HEAD")]);
        whole.attach_shown(&shown, &[]);
        assert!(!shown.only_outside(&event(&[admin.join("index")])));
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
        let deadline = Instant::now() + Duration::from_secs(120);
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

    #[test]
    fn lost_or_coalesced_events_check_every_shown_file() {
        let dir = Scratch::new("shown-rescan");
        let file = dir.join("file");
        std::fs::write(&file, "one").unwrap();
        let shown = Shown::default();
        let paths = vec![file.clone()];
        shown.set(&paths);
        assert_eq!(shown.changed(&paths), paths);
        let lost = Ok(Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan));
        assert_eq!(shown.hits(&lost), paths);
        assert!(shown.changed(&shown.hits(&lost)).is_empty());
        std::fs::write(&file, "changed").unwrap();
        assert_eq!(shown.changed(&shown.hits(&lost)), paths);
        std::fs::remove_file(&file).unwrap();
        let failed = Err(notify::Error::generic("lost events"));
        assert_eq!(shown.changed(&shown.hits(&failed)), paths);
    }

    #[test]
    fn shown_notifications_follow_disk_state_and_the_current_viewer() {
        let dir = Scratch::new("shown-state");
        let file = dir.join("file");
        std::fs::write(&file, "one").unwrap();
        let shown = Shown::default();
        shown.set(std::slice::from_ref(&file));
        let hits = vec![file.clone()];
        // Registration knows no state from the viewer's read, so its
        // first event is conservative. Repeated notifications are not.
        assert_eq!(shown.changed(&hits), hits);
        assert!(shown.changed(&hits).is_empty());
        std::fs::write(&file, "longer").unwrap();
        // Updating the viewer with the same paths preserves pending news.
        shown.set(std::slice::from_ref(&file));
        assert_eq!(shown.changed(&hits), hits);
        assert!(shown.changed(&hits).is_empty());
        let replacement = dir.join("replacement");
        std::fs::write(&replacement, "replacement").unwrap();
        std::fs::rename(replacement, &file).unwrap();
        assert_eq!(shown.changed(&hits), hits);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(shown.changed(&hits), hits);
        assert!(shown.changed(&hits).is_empty());
        std::fs::write(&file, "again").unwrap();
        assert_eq!(shown.changed(&hits), hits);
        std::fs::write(&file, "last save").unwrap();
        shown.set(&[]);
        // A hit gathered before the viewer closed is discarded at delivery.
        assert!(shown.changed(&hits).is_empty());
    }

    /// Events supplied by the test share one FIFO channel. Polling watches
    /// keep their real attachment behavior but their callbacks are discarded.
    fn controlled_watch(
        root: &Path,
        recorder: &Arc<Recorder>,
    ) -> (
        Watchers,
        Sender<notify::Result<Event>>,
        std::thread::JoinHandle<()>,
    ) {
        let (sender, receiver) = channel();
        let registry = Arc::new(Mutex::new(registry(root, Mode::Whole, usize::MAX)));
        let stop = Arc::new(Stop::default());
        let watchers = Watchers::default();
        *watchers.current.lock().unwrap() = Some(Active {
            root: root.to_path_buf(),
            extra: None,
            registry: Arc::clone(&registry),
            stop: Arc::clone(&stop),
        });
        let sink = Arc::clone(recorder) as Arc<dyn Sink>;
        let shown = Arc::clone(&watchers.shown);
        let weak = Arc::downgrade(&registry);
        let root = root.to_path_buf();
        let thread = std::thread::spawn(move || {
            let ignored = Ignored::for_root(&root, global_excludes(&root));
            debounce(sink, receiver, root, stop, shown, weak, ignored);
        });
        (watchers, sender, thread)
    }

    /// An acknowledgement in the controlled event channel. Unlike an OS
    /// file event, it follows every event the test sent before it.
    fn mark(
        watchers: &Watchers,
        recorder: &Recorder,
        shown: &mut Vec<PathBuf>,
        dir: &Path,
        sender: &Sender<notify::Result<Event>>,
    ) {
        let mark = dir.join(format!("mark-{}", uuid::Uuid::new_v4().simple()));
        shown.push(mark.clone());
        watch_shown(watchers, shown);
        std::fs::write(&mark, "made").unwrap();
        sender.send(event(std::slice::from_ref(&mark))).unwrap();
        until_told(recorder, &mark);
    }

    fn write_until_told(recorder: &Recorder, path: &Path, write: impl FnMut(usize)) {
        write_until(
            Backend::Native,
            &format!("shown change for {}", path.display()),
            write,
            || told(recorder).iter().any(|hit| hit == path),
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_shown_file_outside_the_tree() {
        let root = Scratch::new("native-shown-tree");
        let outside = Scratch::new("native-shown-outside");
        let draft = real(&outside).join("draft.md");
        let recorder = Arc::new(Recorder::default());
        let watchers = Watchers::default();
        watch(recorder.clone(), &watchers, real(&root), None).unwrap();
        watch_shown(&watchers, std::slice::from_ref(&draft));
        // The initial rescan covers the draft even before it exists.
        until_told(&recorder, &draft);
        recorder.events.lock().unwrap().clear();
        write_until_told(&recorder, &draft, |n| {
            std::fs::write(&draft, n.to_string()).unwrap()
        });
        unwatch(&watchers);
    }

    // A document presented from outside the tree, or a file the tree
    // watcher would ignore, is still news when it changes.
    #[test]
    fn a_change_to_a_shown_file_is_emitted_wherever_it_is() {
        let dir = repo_with_ignore("shown-change");
        let elsewhere = Scratch::new("watch-shown-change-elsewhere");
        let elsewhere = real(&elsewhere);
        let outside = elsewhere.join("draft.md");
        std::fs::write(&outside, "one\n").unwrap();
        let target = real(&dir).join("target");
        std::fs::create_dir_all(&target).unwrap();
        let ignored = target.join("shot.png");
        std::fs::write(&ignored, "x").unwrap();

        let recorder = Arc::new(Recorder::default());
        let (watchers, sender, thread) = controlled_watch(&real(&dir), &recorder);
        let mut shown = vec![outside.clone(), ignored.clone()];
        watch_shown(&watchers, &shown);
        // Establish the state with notifications that can arrive after setup.
        sender
            .send(event(&[outside.clone(), ignored.clone()]))
            .unwrap();
        mark(&watchers, &recorder, &mut shown, &elsewhere, &sender);
        mark(&watchers, &recorder, &mut shown, &target, &sender);
        recorder.events.lock().unwrap().clear();

        std::fs::write(&outside, "two\n").unwrap();
        sender.send(event(std::slice::from_ref(&outside))).unwrap();
        until_told(&recorder, &outside);
        // All supplied events have been processed when the mark is told.
        mark(&watchers, &recorder, &mut shown, &elsewhere, &sender);
        assert_eq!(told_unmarked(&recorder), [outside.as_path()]);
        let seen = recorder.events.lock().unwrap().clone();
        assert!(
            !seen.iter().any(|(name, _)| name == GIT_CHANGED),
            "a file outside the tree is not the tree moving, but the sink saw {seen:?}"
        );

        recorder.events.lock().unwrap().clear();
        std::fs::write(&ignored, "y").unwrap();
        sender.send(event(std::slice::from_ref(&ignored))).unwrap();
        // A duplicate from an earlier burst is harmless.
        sender.send(event(std::slice::from_ref(&outside))).unwrap();
        until_told(&recorder, &ignored);
        mark(&watchers, &recorder, &mut shown, &target, &sender);
        assert_eq!(told_unmarked(&recorder), [ignored.as_path()]);

        // Shown no more: even a late notification is nobody's news.
        shown.retain(|file| file != &outside);
        watch_shown(&watchers, &shown);
        recorder.events.lock().unwrap().clear();
        std::fs::write(&outside, "three\n").unwrap();
        sender.send(event(std::slice::from_ref(&outside))).unwrap();
        mark(&watchers, &recorder, &mut shown, &elsewhere, &sender);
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

        // And the system's watcher holds no watch on it, so asking it to end
        // one fails. Windows' watcher accepts any such request.
        #[cfg(not(windows))]
        {
            let current = watchers.current.lock().unwrap();
            let mut registry = current.as_ref().unwrap().registry.lock().unwrap();
            assert!(
                registry.watcher.unwatch(&elsewhere).is_err(),
                "the draft's directory is still watched"
            );
        }
        unwatch(&watchers);
        drop(sender);
        thread.join().unwrap();
    }

    #[test]
    fn native_changes_to_shown_files_arrive_inside_and_outside_the_tree() {
        let dir = repo_with_ignore("native-shown");
        let elsewhere = Scratch::new("native-shown-elsewhere");
        let outside = real(&elsewhere).join("draft.md");
        let target = real(&dir).join("target");
        std::fs::create_dir_all(&target).unwrap();
        let ignored = target.join("shot.png");
        let recorder = Arc::new(Recorder::default());
        let watchers = Watchers::default();
        watch(
            Arc::clone(&recorder) as Arc<dyn Sink>,
            &watchers,
            real(&dir),
            None,
        )
        .unwrap();
        watch_shown(&watchers, &[outside.clone(), ignored.clone()]);
        recorder.events.lock().unwrap().clear();
        write_until_told(&recorder, &outside, |n| {
            std::fs::write(&outside, format!("draft-{n}")).unwrap()
        });
        recorder.events.lock().unwrap().clear();
        write_until_told(&recorder, &ignored, |n| {
            std::fs::write(&ignored, format!("image-{n}")).unwrap()
        });
        // Replacing a file through a rename is how editors save it.
        let replacement = real(&elsewhere).join("replacement");
        recorder.events.lock().unwrap().clear();
        write_until_told(&recorder, &outside, |n| {
            std::fs::write(&replacement, format!("replacement-{n}")).unwrap();
            std::fs::rename(&replacement, &outside).unwrap();
        });
        recorder.events.lock().unwrap().clear();
        write_until_told(&recorder, &outside, |n| {
            if n > 0 {
                std::fs::write(&outside, format!("temporary-{n}")).unwrap();
            }
            std::fs::remove_file(&outside).unwrap();
        });
        unwatch(&watchers);
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !done() {
            assert!(Instant::now() < deadline, "never {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn per_folder(budget: usize) -> Tuning {
        Tuning {
            backend: Backend::Polling,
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
        let registry = Mutex::new(registry(&dir, Mode::PerFolder, usize::MAX));
        sync(&registry, &Ignored::for_root(&dir, None));
        let registry = registry.into_inner().unwrap();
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
            // The nested repository itself, so its .git going is seen.
            ".claude/worktrees/feature",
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

    // A folder made in the tree is watched, deep ones with it, and one made
    // in an ignored folder is not; a folder removed is let go, whichever of
    // its folders is told of. The events are handed in, so this holds on
    // every system.
    #[test]
    fn following_events_keeps_the_folders_watched_in_step() {
        let dir = repo_with_ignore("follow-events");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let ignored = Ignored::for_root(&dir, None);
        let registry = Mutex::new(registry(&dir, Mode::PerFolder, usize::MAX));
        sync(&registry, &ignored);
        let watched = |folder: &str| lock(&registry).folders.contains(&dir.join(folder));
        let tell = |kind: EventKind, folder: &str| {
            follow(&registry, &kind_event(kind, &[dir.join(folder)]), &ignored)
        };
        let made = EventKind::Create(notify::event::CreateKind::Folder);
        let removed = EventKind::Remove(notify::event::RemoveKind::Folder);

        std::fs::create_dir_all(dir.join("target/release")).unwrap();
        std::fs::create_dir_all(dir.join("src/new/deep")).unwrap();
        tell(made, "target");
        tell(made, "src/new");
        assert!(watched("src/new") && watched("src/new/deep"));
        assert!(!watched("target") && !watched("target/release"));

        std::fs::remove_dir_all(dir.join("src/new")).unwrap();
        tell(removed, "src/new/deep");
        assert!(!watched("src/new") && !watched("src/new/deep"));
        assert!(watched("src"));

        std::fs::create_dir_all(dir.join("src/new")).unwrap();
        tell(made, "src/new");
        assert!(watched("src/new"));
    }

    // The system's own events, followed. Only Linux watches per folder, and
    // inotify keeps every other watch's events when one is added or removed.
    // FSEvents restarts its stream then and drops what happens meanwhile.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn a_tree_watched_per_folder_follows_its_folders() {
        let dir = repo_with_ignore("per-folder-follows");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn Sink> = Arc::clone(&recorder) as Arc<dyn Sink>;
        let watchers = Watchers::default();
        watch_with(
            sink,
            &watchers,
            dir.clone(),
            None,
            Tuning {
                backend: Backend::Native,
                ..per_folder(usize::MAX)
            },
        )
        .unwrap();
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
        let registry = Mutex::new(registry(&dir, Mode::PerFolder, usize::MAX));
        sync(&registry, &ignored);
        assert!(!lock(&registry).folders.contains(&dir.join("build")));
        assert_eq!(
            ignored.folders.borrow().get(Path::new("build")),
            Some(&true)
        );

        std::fs::write(dir.join(".git/info/exclude"), "").unwrap();
        ignored.heed(&event(&[dir.join(".git/info/exclude")]));
        assert!(ignored.moved.take());
        assert!(ignored.folders.borrow().is_empty());
        sync(&registry, &ignored);
        assert!(lock(&registry).folders.contains(&dir.join("build/out")));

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
    // The events wait in the channel and each takes a while to look at, so
    // the stream never pauses however the test's threads are scheduled.
    #[test]
    fn a_stream_that_never_settles_is_cut_off() {
        const LOOK: Duration = Duration::from_millis(10);
        let (sender, receiver) = channel::<notify::Result<Event>>();
        // More than both paces' `most` can look at, and fewer a calm burst
        // looks at than make a flood.
        assert!(CALM.most.as_millis() / LOOK.as_millis() < FLOOD as u128);
        let enough = ((CALM.most + FLOODED.most).as_millis() / LOOK.as_millis()) as usize * 2;
        for n in 0..enough {
            sender.send(noise(n)).unwrap();
        }
        let slowly = |_: &notify::Result<Event>| {
            std::thread::sleep(LOOK);
            true
        };
        let calm = gather(
            &noise(0),
            &receiver,
            false,
            |_| true,
            slowly,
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
            slowly,
            &Shown::default(),
        )
        .unwrap();
        let took = started.elapsed();
        assert!(took >= FLOODED.most, "{took:?}");
        assert!(flooded.flooded && flooded.worth_it);
        assert!(receiver.try_recv().is_ok(), "the stream ran dry");
        drop(sender);
    }

    #[test]
    fn a_rescan_reaches_shown_files_under_the_reported_directory() {
        let home = Scratch::new("rescan");
        let inside = home.join("src/nested/file");
        let outside = home.join("src2/other");
        let shown = Shown::default();
        shown.set(&[inside.clone(), outside.clone()]);
        assert_eq!(
            shown.hits(&Ok(rescan(&home.join("src")))),
            std::slice::from_ref(&inside)
        );
        let all = Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
        assert_eq!(shown.hits(&Ok(all)), [inside, outside]);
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

    fn kind_event(kind: EventKind, paths: &[PathBuf]) -> notify::Result<Event> {
        let mut event = Event::new(kind);
        for path in paths {
            event = event.add_path(path.clone());
        }
        Ok(event)
    }

    // Closing a tree lets go of its watches and ends its thread, even when
    // the tree never changes again.
    #[test]
    fn unwatching_ends_the_thread_and_its_watches() {
        let dir = repo_with_ignore("unwatch-ends");
        let dir = real(&dir);
        for mode in [Mode::Whole, Mode::PerFolder] {
            let recorder = Arc::new(Recorder::default());
            let sink: Arc<dyn Sink> = Arc::clone(&recorder) as Arc<dyn Sink>;
            let watchers = Watchers::default();
            let tuning = Tuning {
                mode,
                ..per_folder(usize::MAX)
            };
            watch_with(sink, &watchers, dir.clone(), None, tuning).unwrap();
            let registry =
                Arc::downgrade(&watchers.current.lock().unwrap().as_ref().unwrap().registry);
            unwatch(&watchers);
            until("let go of the registry", || registry.upgrade().is_none());
            until("ended the thread", || Arc::strong_count(&recorder) == 1);
        }
    }

    // Folder by folder, the tree is watched only once it has been walked,
    // so the pane is refreshed then.
    #[test]
    fn a_tree_watched_per_folder_refreshes_once_it_is_walked() {
        let dir = repo_with_ignore("first-sync");
        let dir = real(&dir);
        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn Sink> = Arc::clone(&recorder) as Arc<dyn Sink>;
        let watchers = Watchers::default();
        watch_with(sink, &watchers, dir.clone(), None, per_folder(usize::MAX)).unwrap();
        until("refreshed once walked", || refreshed(&recorder));
        unwatch(&watchers);
    }

    // A folder is watched before it is read, so one made in it while the
    // walk goes on is either read or told of by the watch.
    #[test]
    fn a_folder_is_watched_before_it_is_read() {
        let dir = repo_with_ignore("walk-order");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let ignored = Ignored::for_root(&dir, None);
        let mut seen = Vec::new();
        walk(&ignored, &dir.join("src"), |folder| {
            if folder == dir.join("src") {
                std::fs::create_dir(dir.join("src/late")).unwrap();
            }
            seen.push(folder.to_path_buf());
            true
        });
        assert_eq!(seen, [dir.join("src"), dir.join("src/late")]);
    }

    // A folder renamed is watched under its new name, its folders with
    // it, and let go of under the old. Windows refuses to rename a folder
    // while a folder inside it is open, and it watches a tree whole, so the
    // folder-by-folder watch this exercises never runs there.
    #[cfg(not(windows))]
    #[test]
    fn a_renamed_folder_is_watched_where_it_went() {
        let dir = repo_with_ignore("per-folder-rename");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("src/old/deep")).unwrap();
        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn Sink> = Arc::clone(&recorder) as Arc<dyn Sink>;
        let watchers = Watchers::default();
        watch_with(sink, &watchers, dir.clone(), None, per_folder(usize::MAX)).unwrap();
        until("watched the folder", || {
            refreshed(&recorder) && folders_of(&watchers).contains(&dir.join("src/old/deep"))
        });
        std::fs::rename(dir.join("src/old"), dir.join("src/new")).unwrap();
        until("followed the rename", || {
            let watched = folders_of(&watchers);
            watched.contains(&dir.join("src/new/deep"))
                && !watched.contains(&dir.join("src/old"))
                && !watched.contains(&dir.join("src/old/deep"))
        });
        // The rename itself can still be in the debounce queue. Only the
        // new file's own event proves the watch followed the folder.
        let file = dir.join("src/new/deep/a.txt");
        watch_shown(&watchers, std::slice::from_ref(&file));
        recorder.events.lock().unwrap().clear();
        std::fs::write(&file, "a").unwrap();
        until_told(&recorder, &file);
        assert!(refreshed(&recorder));
        unwatch(&watchers);
    }

    // A file the project tracks inside an ignored folder still shows in
    // the status, so the folders holding it are neither covered nor left
    // unwatched.
    #[test]
    fn a_tracked_file_in_an_ignored_folder_is_not_covered() {
        let dir = repo_with_ignore("ignored-tracked");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("target/keep")).unwrap();
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        std::fs::write(dir.join("target/keep/settings.json"), "{}").unwrap();
        let repo = Repository::open(&dir).unwrap();
        let mut index = repo.index().unwrap();
        index
            .add_path(Path::new("target/keep/settings.json"))
            .unwrap();
        index.write().unwrap();
        let ignored = Ignored::for_root(&dir, None);
        assert!(!ignored.covers(&event(&[dir.join("target/keep/settings.json")])));
        assert!(!ignored.dir_covered(&dir.join("target")));
        assert!(!ignored.dir_covered(&dir.join("target/keep")));
        assert!(ignored.dir_covered(&dir.join("target/debug")));
        assert!(ignored.covers(&event(&[dir.join("target/debug/app")])));

        let registry = Mutex::new(registry(&dir, Mode::PerFolder, usize::MAX));
        sync(&registry, &ignored);
        let registry = registry.into_inner().unwrap();
        assert!(registry.folders.contains(&dir.join("target/keep")));
        assert!(!registry.folders.contains(&dir.join("target/debug")));
    }

    // A nested repository moved or removed, and a plain folder made in its
    // place, is a plain folder, the folders under it with it.
    #[test]
    fn a_nested_repository_replaced_by_a_plain_folder_is_not_covered() {
        let dir = repo_with_ignore("nested-replaced");
        let dir = real(&dir);
        let clone = dir.join("clone");
        for gone in [
            EventKind::Modify(ModifyKind::Name(RenameMode::From)),
            EventKind::Remove(notify::event::RemoveKind::Folder),
            // Told only of the folder made, after it was made again.
            EventKind::Create(notify::event::CreateKind::Folder),
        ] {
            std::fs::create_dir_all(clone.join("src")).unwrap();
            Repository::init(&clone).unwrap();
            let ignored = Ignored::for_root(&dir, None);
            assert!(ignored.dir_covered(&clone));
            assert!(ignored.dir_covered(&clone.join("src")));

            std::fs::remove_dir_all(&clone).unwrap();
            std::fs::create_dir_all(clone.join("src")).unwrap();
            ignored.heed(&kind_event(gone, std::slice::from_ref(&clone)));
            assert!(!ignored.dir_covered(&clone), "{gone:?}");
            assert!(!ignored.dir_covered(&clone.join("src")), "{gone:?}");
            assert!(!ignored.covers(&event(&[clone.join("src/a.txt")])));
            std::fs::remove_dir_all(&clone).unwrap();
        }
    }

    // The .gitignore files a package manager writes inside an ignored
    // folder change nothing the status shows.
    #[test]
    fn a_gitignore_inside_a_covered_folder_forgets_nothing() {
        let dir = repo_with_ignore("ignore-in-ignored");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("target/pkg")).unwrap();
        let clone = dir.join("clone");
        Repository::init(&clone).unwrap();
        let ignored = Ignored::for_root(&dir, None);
        assert!(ignored.dir_covered(&dir.join("target/pkg")));
        assert!(ignored.dir_covered(&clone));
        ignored.heed(&event(&[dir.join("target/pkg/.gitignore")]));
        ignored.heed(&event(&[clone.join(".gitignore")]));
        assert!(!ignored.moved.take());
        assert!(!ignored.folders.borrow().is_empty());

        // A nested repository's own .git going does count.
        ignored.heed(&event(&[clone.join(".git")]));
        assert!(ignored.moved.take());
        ignored.heed(&event(&[dir.join("src/.gitignore")]));
        assert!(ignored.moved.take());
    }

    // The global excludes file is known by its real path too, which is
    // how macOS reports a file reached through a link.
    #[cfg(unix)]
    #[test]
    fn a_linked_global_excludes_file_is_known_where_it_really_is() {
        let dir = repo_with_ignore("global-link");
        let dir = real(&dir);
        let dotfiles = Scratch::new("watch-dotfiles");
        let target = real(&dotfiles).join("ignore");
        std::fs::write(&target, "").unwrap();
        let link = dir.join("link-ignore");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let ignored = Ignored::for_root(&dir, Some(link.clone()));
        ignored.dir_covered(&dir.join("target"));
        ignored.heed(&event(std::slice::from_ref(&target)));
        assert!(ignored.moved.take());

        let mut registry = registry(&dir, Mode::Whole, usize::MAX);
        registry.set_global(Some(link.clone()));
        assert!(registry.is_global(&target) && registry.is_global(&link));
    }

    // A repository whose directory is not named .git still has its
    // exclude list heeded.
    #[test]
    fn an_exclude_list_outside_a_dot_git_is_heeded() {
        let scratch = Scratch::new("watch-separate");
        let dir = real(&scratch);
        let tree = dir.join("tree");
        std::process::Command::new("git")
            .args(["init", "-q", "--separate-git-dir"])
            .arg(dir.join("project.git"))
            .arg(&tree)
            .output()
            .expect("git should be installed");
        let ignored = Ignored::for_root(&tree, None);
        ignored.heed(&event(&[dir.join("project.git/info/exclude")]));
        assert!(ignored.moved.take());
    }

    // The repository's info, made after the watch began, is watched for
    // the exclude list it will hold.
    #[test]
    fn an_info_folder_made_later_is_watched() {
        let dir = repo_with_ignore("info-later");
        let dir = real(&dir);
        let _ = std::fs::remove_dir_all(dir.join(".git/info"));
        let ignored = Ignored::for_root(&dir, None);
        let registry = Mutex::new(registry(&dir, Mode::PerFolder, usize::MAX));
        sync(&registry, &ignored);
        assert!(!lock(&registry).folders.contains(&dir.join(".git/info")));
        std::fs::create_dir(dir.join(".git/info")).unwrap();
        follow(
            &registry,
            &kind_event(
                EventKind::Create(notify::event::CreateKind::Folder),
                &[dir.join(".git/info")],
            ),
            &ignored,
        );
        assert!(lock(&registry).folders.contains(&dir.join(".git/info")));
    }

    // A global excludes file made after the watch began is seen, and what
    // it ignores is no longer watched.
    #[test]
    fn a_global_excludes_file_made_later_is_heeded() {
        let dir = repo_with_ignore("global-later");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let rules = Scratch::new("watch-global-later");
        let global = real(&rules).join("ignore");
        Repository::open(&dir)
            .unwrap()
            .config()
            .unwrap()
            .set_str("core.excludesFile", &global.to_string_lossy())
            .unwrap();
        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn Sink> = Arc::clone(&recorder) as Arc<dyn Sink>;
        let watchers = Watchers::default();
        watch_with(sink, &watchers, dir.clone(), None, per_folder(usize::MAX)).unwrap();
        until("watched src", || {
            refreshed(&recorder) && folders_of(&watchers).contains(&dir.join("src"))
        });
        std::fs::write(&global, "src/\n").unwrap();
        until("let go of the folder now ignored", || {
            !folders_of(&watchers).contains(&dir.join("src"))
        });
        unwatch(&watchers);
    }

    // The more folders are polled, the less often each is looked at.
    #[test]
    fn many_polled_folders_are_looked_at_less_often() {
        let every = Duration::from_secs(3);
        assert_eq!(poll_pace(1, every), every);
        assert_eq!(poll_pace(POLLED_AT_PACE, every), every);
        assert_eq!(poll_pace(POLLED_AT_PACE + 1, every), every * 2);
        assert_eq!(poll_pace(1_000_000, every), POLL_MOST);
    }

    // A polled folder is watched instead once there is room again.
    #[test]
    fn polled_folders_are_watched_once_there_is_room() {
        let dir = repo_with_ignore("promote");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        let ignored = Ignored::for_root(&dir, None);
        let registry = Mutex::new(registry(&dir, Mode::PerFolder, 2));
        sync(&registry, &ignored);
        assert!(!lock(&registry).polled.is_empty());
        lock(&registry).budget = usize::MAX;
        sync(&registry, &ignored);
        let registry = registry.into_inner().unwrap();
        assert!(registry.polled.is_empty());
        assert!(registry.poller.is_none());
        assert!(registry.folders.contains(&dir.join("a/b")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_global_excludes_saved_by_rename() {
        let root = repo_with_ignore("global-rename");
        let home = Scratch::new("global-rename-home");
        let global = real(&home).join("ignore");
        std::fs::write(&global, "").unwrap();
        Repository::open(&root)
            .unwrap()
            .config()
            .unwrap()
            .set_str("core.excludesFile", &global.to_string_lossy())
            .unwrap();
        let recorder = Arc::new(Recorder::default());
        let watchers = Watchers::default();
        watch_shown(&watchers, std::slice::from_ref(&global));
        watch(recorder.clone(), &watchers, real(&root), None).unwrap();
        until_told(&recorder, &global);
        recorder.events.lock().unwrap().clear();
        let staged = home.join("staged");
        write_until_told(&recorder, &global, |n| {
            std::fs::write(&staged, format!("target-{n}/\n")).unwrap();
            std::fs::rename(&staged, &global).unwrap();
        });
        assert!(refreshed(&recorder));
        unwatch(&watchers);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_whole_tree_follows_a_renamed_folder() {
        let root = repo_with_ignore("whole-rename");
        let dir = real(&root);
        std::fs::create_dir(dir.join("old")).unwrap();
        let recorder = Arc::new(Recorder::default());
        let watchers = Watchers::default();
        watch_shown(&watchers, &[dir.join("old")]);
        watch(recorder.clone(), &watchers, dir.clone(), None).unwrap();
        until_told(&recorder, &dir.join("old"));
        recorder.events.lock().unwrap().clear();
        watch_shown(&watchers, &[dir.join("new")]);
        let old = dir.join("old");
        let new = dir.join("new");
        write_until_told(&recorder, &new, |n| {
            if n > 0 {
                std::fs::rename(&new, &old).unwrap();
            }
            std::fs::write(old.join("revision"), n.to_string()).unwrap();
            std::fs::rename(&old, &new).unwrap();
        });
        assert!(refreshed(&recorder));
        let file = dir.join("new/added");
        watch_shown(&watchers, std::slice::from_ref(&file));
        write_until_told(&recorder, &file, |n| {
            std::fs::write(&file, n.to_string()).unwrap()
        });
        unwatch(&watchers);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_tree_stream_survives_restarting_another_watch() {
        let root = Scratch::new("stream-root");
        let other = Scratch::new("stream-other");
        let (send, receive) = channel();
        let mut watcher = tree_watcher(Backend::Native, send).unwrap();
        watcher.watch(&root, RecursiveMode::Recursive).unwrap();
        watcher.watch(&other, RecursiveMode::NonRecursive).unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        let wait_ready = |paths: &[PathBuf]| {
            let mut pending = paths.to_vec();
            while !pending.is_empty() {
                let event = receive
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or_else(|_| panic!("no startup rescan for {pending:?}"))
                    .unwrap();
                if event.need_rescan() {
                    pending.retain(|p| !event.paths.contains(p));
                }
            }
        };
        wait_ready(&[root.to_path_buf(), other.to_path_buf()]);
        let pending = real(&root).join("pending");
        let next = real(&other).join("next");
        let mut wanted = HashSet::from([pending.clone(), next.clone()]);
        let restarted = Cell::new(false);
        write_until(
            Backend::Native,
            "edits on both streams across a restart",
            |n| {
                std::fs::write(&pending, n.to_string()).unwrap();
                if n == 0 {
                    watcher.unwatch(&other).unwrap();
                    watcher.watch(&other, RecursiveMode::NonRecursive).unwrap();
                }
                // Only write to the second location once its replacement
                // stream has reported readiness.
                if restarted.get() {
                    std::fs::write(&next, n.to_string()).unwrap();
                }
            },
            || {
                for event in receive.try_iter() {
                    let event = event.unwrap();
                    if event.need_rescan() && event.paths.contains(&other.to_path_buf()) {
                        restarted.set(true);
                        continue;
                    }
                    wanted.retain(|path| !event.paths.contains(path) && !rescans(&event, path));
                }
                restarted.get() && wanted.is_empty()
            },
        );
    }

    // The global excludes file's directory is watched for that file alone:
    // the other writes there, a shell's history in the home directory say,
    // never refresh the pane.
    #[test]
    fn other_files_beside_the_global_excludes_file_are_nothing() {
        let dir = repo_with_ignore("global-home");
        let dir = real(&dir);
        let home = Scratch::new("watch-global-home");
        let home = real(&home);
        let global = home.join(".gitignore_global");
        std::fs::write(&global, "").unwrap();
        let history = home.join(".zsh_history");
        std::fs::write(&history, "").unwrap();
        let ignored = Ignored::for_root(&dir, Some(global.clone()));
        assert!(ignored.stray(&event(&[home.join(".zsh_history")])));
        assert!(!ignored.stray(&event(std::slice::from_ref(&global))));
        assert!(!ignored.stray(&event(&[dir.join("a.txt")])));
        assert!(!ignored.stray(&event(&[home.join(".zsh_history"), dir.join("a.txt")])));

        Repository::open(&dir)
            .unwrap()
            .config()
            .unwrap()
            .set_str("core.excludesFile", &global.to_string_lossy())
            .unwrap();
        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn Sink> = Arc::clone(&recorder) as Arc<dyn Sink>;
        let watchers = Watchers::default();
        let whole = Tuning {
            mode: Mode::Whole,
            ..per_folder(usize::MAX)
        };
        watch_with(sink, &watchers, dir.clone(), None, whole).unwrap();
        // A tree event passes the initial resync before we observe the
        // home watch. Mark history as shown without attaching another
        // watch or classifying the directory as outside the tree.
        std::fs::write(dir.join("ready"), "ready").unwrap();
        until("initial tree event", || refreshed(&recorder));
        recorder.events.lock().unwrap().clear();
        watchers.shown.set(std::slice::from_ref(&history));
        std::fs::write(&history, "pwd\n").unwrap();
        until_told(&recorder, &history);
        // The git notification for a burst precedes its shown paths.
        assert!(!refreshed(&recorder));
        watchers.shown.set(&[]);
        std::fs::write(&global, "target/\n").unwrap();
        until("refreshed for the global excludes file", || {
            refreshed(&recorder)
        });
        unwatch(&watchers);
        recorder.events.lock().unwrap().clear();

        let (controlled, sender, thread) = controlled_watch(&dir, &recorder);
        let mut shown = Vec::new();
        for n in 0..5 {
            let history = home.join(".zsh_history");
            std::fs::write(&history, format!("{n}\n")).unwrap();
            sender.send(event(&[history])).unwrap();
        }
        let ack = Scratch::new("watch-global-ack");
        mark(&controlled, &recorder, &mut shown, &real(&ack), &sender);
        assert!(
            !refreshed(&recorder),
            "saw {:?}",
            recorder.events.lock().unwrap()
        );
        std::fs::write(&global, "target/\n").unwrap();
        sender.send(event(std::slice::from_ref(&global))).unwrap();
        until("refreshed for the global excludes file", || {
            refreshed(&recorder)
        });
        unwatch(&controlled);
        drop(sender);
        thread.join().unwrap();
        recorder.events.lock().unwrap().clear();
    }

    // A file added to the index under a folder already known as covered,
    // with `git add -f` say, has the folder asked about again.
    #[test]
    fn a_folder_the_index_now_tracks_files_in_is_covered_no_more() {
        let dir = repo_with_ignore("force-added");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("target/keep")).unwrap();
        std::fs::write(dir.join("target/keep/a.txt"), "a").unwrap();
        let ignored = Ignored::for_root(&dir, None);
        assert!(ignored.dir_covered(&dir.join("target/keep")));
        ignored.heed(&event(&[dir.join(".git/index")]));
        assert!(!ignored.moved.take());

        let repo = Repository::open(&dir).unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new("target/keep/a.txt")).unwrap();
        index.write().unwrap();
        ignored.heed(&event(&[dir.join(".git/index")]));
        assert!(ignored.moved.take());
        assert!(!ignored.dir_covered(&dir.join("target")));
        assert!(!ignored.covers(&event(&[dir.join("target/keep/a.txt")])));
    }

    // A tree no longer watched ends a walk under way.
    #[test]
    fn a_walk_ends_once_the_tree_is_no_longer_watched() {
        let dir = repo_with_ignore("walk-stops");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        let ignored = Ignored::for_root(&dir, None);
        let registry = Mutex::new(registry(&dir, Mode::PerFolder, usize::MAX));
        lock(&registry).stop.stop();
        sync(&registry, &ignored);
        assert_eq!(lock(&registry).folders, HashSet::from([dir.clone()]));
    }

    // A folder watched is known as the folder now there; one made again
    // in its place is not.
    #[cfg(unix)]
    #[test]
    fn a_folder_made_again_is_not_the_one_watched() {
        let dir = repo_with_ignore("same-folder");
        let dir = real(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let mut registry = registry(&dir, Mode::PerFolder, usize::MAX);
        registry.add(&dir.join("src"));
        assert!(registry.watches(&dir.join("src")));
        std::fs::create_dir_all(dir.join("other")).unwrap();
        std::fs::remove_dir(dir.join("src")).unwrap();
        std::fs::rename(dir.join("other"), dir.join("src")).unwrap();
        assert!(!registry.watches(&dir.join("src")));
    }

    // The index is read again once its file changes, and only then.
    #[test]
    fn the_index_is_read_again_once_it_changes() {
        let dir = repo_with_ignore("index-held");
        let dir = real(&dir);
        let ignored = Ignored::for_root(&dir, None);
        let repo = ignored.repo.as_ref().unwrap();
        assert!(!ignored.tracked(repo, Path::new("a.txt")));
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        let other = Repository::open(&dir).unwrap();
        let mut index = other.index().unwrap();
        index.add_path(Path::new("a.txt")).unwrap();
        index.write().unwrap();
        assert!(ignored.tracked(repo, Path::new("a.txt")));
    }
}
