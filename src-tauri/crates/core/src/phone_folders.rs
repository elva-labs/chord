//! A place authorizes one level of names. The same checks apply to a
//! name supplied directly and to an entry discovered in a listing.
use super::{child, digest, error, identity, Book, Core, Identity, Job, JobFolder, State, LIMIT};
use crate::adapter::Harness;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, Weak},
    time::{Duration, Instant, SystemTime},
};

const MAX_FOLDERS: usize = 2000;
pub(super) const WAIT: Duration = Duration::from_secs(5);

#[path = "phone_mounts.rs"]
mod mounts;
use mounts::Mounts;

pub(in crate::api::phone) struct Private {
    roots: Vec<PathBuf>,
    mounts: Mounts,
}

impl Private {
    pub(in crate::api::phone) fn new(home: &Path) -> Self {
        let paths = [crate::home::dir(home), crate::chats::path(home)];
        Self {
            roots: paths
                .into_iter()
                .map(|p| crate::trust::resolved(&p))
                .collect(),
            mounts: Mounts::current(),
        }
    }

    pub(in crate::api::phone) fn contains(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| path.starts_with(root))
    }

    fn read_project(
        &self,
        home: &Path,
        folder: &Path,
        expected: Option<Identity>,
        choices: bool,
    ) -> Answer {
        if !folder.is_dir() || !dunce::canonicalize(folder).is_ok_and(|p| !self.contains(&p)) {
            return Err(error("gone"));
        }
        let stamp = identity(folder);
        if expected.is_some() && stamp != expected {
            return Err(error("gone"));
        }
        let details = if choices {
            let offered = stamp.is_some() && folder.parent().is_some_and(|p| self.place(p, home));
            json!({"place":offered,"repository":super::repository(folder)})
        } else {
            Value::Null
        };
        Ok((details, stamp))
    }

    pub(super) fn place(&self, path: &Path, home: &Path) -> bool {
        path.parent().is_some()
            && (path == home || !home.starts_with(path))
            && !self.contains(path)
            && !self.mounts.container(path, home)
            && identity(path).is_some()
            && (path == home
                || path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| !n.starts_with('.') && visible(path)))
    }
}

#[cfg(any(test, target_os = "linux"))]
fn xdg_folders(home: &Path, config: &str) -> HashSet<PathBuf> {
    let mut dirs = HashMap::from([
        ("DESKTOP", home.join("Desktop")),
        ("DOCUMENTS", home.join("Documents")),
        ("DOWNLOAD", home.join("Downloads")),
        ("MUSIC", home.join("Music")),
        ("PICTURES", home.join("Pictures")),
        ("PUBLICSHARE", home.join("Public")),
        ("TEMPLATES", home.join("Templates")),
        ("VIDEOS", home.join("Videos")),
    ]);
    // user-dirs.dirs is shell syntax. Only read literal paths.
    for line in config.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let Some(dir) = key
            .trim()
            .strip_prefix("XDG_")
            .and_then(|k| k.strip_suffix("_DIR"))
            .and_then(|k| dirs.get_mut(k))
        else {
            continue;
        };
        let Some(value) = value
            .trim()
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
        else {
            continue;
        };
        if let Some(relative) = value.strip_prefix("$HOME/") {
            *dir = home.join(relative);
        } else if Path::new(value).is_absolute() {
            *dir = PathBuf::from(value);
        }
    }
    dirs.into_values()
        .filter(|p| p.parent() == Some(home))
        .collect()
}

#[cfg(target_os = "linux")]
fn system_folders(home: &Path) -> HashSet<PathBuf> {
    let config = crate::env::environment()
        .vars
        .get("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    xdg_folders(home, &text)
}

#[cfg(not(target_os = "linux"))]
fn system_folders(home: &Path) -> HashSet<PathBuf> {
    #[cfg(windows)]
    let names = [
        "Desktop",
        "Documents",
        "Downloads",
        "Music",
        "Pictures",
        "Public",
        "Videos",
        "AppData",
        "Contacts",
        "Favorites",
        "Links",
        "OneDrive",
        "Saved Games",
        "Searches",
        "3D Objects",
    ];
    #[cfg(not(windows))]
    let names = [
        "Library",
        "Applications",
        "Desktop",
        "Documents",
        "Downloads",
        "Movies",
        "Music",
        "Pictures",
        "Public",
    ];
    names.into_iter().map(|name| home.join(name)).collect()
}

#[cfg(windows)]
fn visible(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
    };
    path.symlink_metadata().is_ok_and(|m| {
        m.file_attributes()
            & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_SYSTEM)
            == 0
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn visible(_: &Path) -> bool {
    true
}

#[cfg(target_os = "macos")]
fn visible(path: &Path) -> bool {
    use std::{ffi::c_void, os::unix::ffi::OsStrExt, ptr};
    type Ref = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: Ref,
            bytes: *const u8,
            len: isize,
            dir: u8,
        ) -> Ref;
        fn CFURLCopyResourcePropertyForKey(
            url: Ref,
            key: Ref,
            value: *mut Ref,
            error: *mut Ref,
        ) -> u8;
        fn CFRelease(value: Ref);
        static kCFBooleanFalse: Ref;
        static kCFURLIsHiddenKey: Ref;
        static kCFURLIsPackageKey: Ref;
    }
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: CF copies the live path. Both properties are CFBooleans.
    // The URL and each copied property are released once after use.
    unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(
            ptr::null(),
            bytes.as_ptr(),
            bytes.len() as isize,
            1,
        );
        if url.is_null() {
            return false;
        }
        let show = [kCFURLIsHiddenKey, kCFURLIsPackageKey]
            .into_iter()
            .all(|key| {
                let mut value = ptr::null();
                if CFURLCopyResourcePropertyForKey(url, key, &mut value, ptr::null_mut()) == 0
                    || value.is_null()
                {
                    return false;
                }
                let clear = value == kCFBooleanFalse;
                CFRelease(value);
                clear
            });
        CFRelease(url);
        show
    }
}

fn refusal(e: io::Error) -> Value {
    error(match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => "gone",
        _ => "noAccess",
    })
}

struct Place<'a> {
    core: &'a Core,
    path: PathBuf,
    home: PathBuf,
    private: Private,
    projects: HashSet<PathBuf>,
    pending: HashMap<PathBuf, Identity>,
    nested: HashMap<PathBuf, Vec<PathBuf>>,
    system: HashSet<PathBuf>,
}

impl<'a> Place<'a> {
    fn new(core: &'a Core, path: &str) -> Result<Self, Value> {
        let home =
            dunce::canonicalize(core.home().ok_or_else(|| error("failed"))?).map_err(refusal)?;
        let private = Private::new(&home);
        // Read pending adoptions first so a window taking one over cannot
        // leave a gap between the two reports.
        let pending: HashMap<_, _> = core
            .opened(false)
            .unwrap_or_default()
            .into_iter()
            .map(|(p, stamp)| (PathBuf::from(p), stamp))
            .collect();
        let projects: HashSet<_> = core
            .reported_folders()
            .map_err(|_| error("failed"))?
            .into_iter()
            .collect();
        let mut nested = HashMap::new();
        let mut offered = home.to_str() == Some(path);
        for project in projects
            .iter()
            .chain(pending.keys().filter(|p| !projects.contains(*p)))
        {
            if let Some(parent) = project.parent() {
                offered |= parent.to_str() == Some(path);
                if parent.parent().and_then(Path::to_str) == Some(path) {
                    nested
                        .entry(parent.to_owned())
                        .or_insert_with(Vec::new)
                        .push(project.clone());
                }
            }
        }
        if !offered {
            return Err(error("invalidPlace"));
        }
        Ok(Self {
            core,
            path: path.into(),
            system: system_folders(&home),
            home,
            private,
            projects,
            pending,
            nested,
        })
    }

    fn system(&self, path: &Path) -> bool {
        self.system.contains(path)
            || (cfg!(any(windows, target_os = "macos"))
                && self
                    .system
                    .iter()
                    .any(|p| p.as_os_str().eq_ignore_ascii_case(path.as_os_str())))
    }

    fn count(&self, path: &Path) -> Option<usize> {
        let projects = self.nested.get(path)?;
        // Looking inside a protected system folder can ask for permission.
        let protected = self.system(path);
        let count = projects
            .iter()
            .filter(|p| {
                !self.private.contains(p)
                    && (protected || (self.project(p) && identity(p).is_some()))
            })
            .count();
        (count > 0).then_some(count)
    }

    fn project(&self, path: &Path) -> bool {
        self.projects.contains(path)
            || self
                .pending
                .get(path)
                .is_some_and(|id| identity(path).as_ref() == Some(id))
    }

    fn check(&self) -> Result<Identity, Value> {
        if self.system(&self.path) {
            self.path.symlink_metadata().map_err(refusal)?;
        }
        if !self.private.place(&self.path, &self.home) {
            return Err(error("invalidPlace"));
        }
        if self.path != self.home {
            let paths = self
                .projects
                .iter()
                .chain(self.pending.keys().filter(|p| !self.projects.contains(*p)))
                .filter(|p| p.parent() == Some(&self.path) && !self.private.contains(p))
                .map(|path| {
                    let expected = if self.projects.contains(path) {
                        None
                    } else {
                        self.pending.get(path).cloned()
                    };
                    (path.clone(), expected)
                })
                .collect();
            let found = self
                .core
                .project_reads(paths, ProjectQuery::First)
                .map_err(|_| error("failed"))?;
            if found.rows.is_empty() {
                if found.cut {
                    return Err(error("noAnswer"));
                }
                self.path.read_dir().map_err(refusal)?;
                return Err(error("invalidPlace"));
            }
        }
        identity(&self.path).ok_or_else(|| error("gone"))
    }

    fn entry(&self, name: &str) -> Result<(PathBuf, Identity), Value> {
        let path = child(self.path.to_str().unwrap(), name).ok_or_else(|| error("invalidName"))?;
        if self.private.contains(&path)
            || self
                .private
                .roots
                .iter()
                .any(|root| root.starts_with(&path))
            || self.home.starts_with(&path)
            || self.private.mounts.container(&path, &self.home)
            || (self.private.mounts.is_mount(&path) && !self.nested.contains_key(&path))
            || (self.system(&path) && self.count(&path).is_none())
        {
            return Err(error("gone"));
        }
        let meta = path.symlink_metadata().map_err(refusal)?;
        if !meta.is_dir() || !visible(&path) {
            return Err(error("gone"));
        }
        let stamp = identity(&path).ok_or_else(|| error("gone"))?;
        Ok((path, stamp))
    }

    fn pick(&self, name: &str) -> Result<(PathBuf, Identity), Value> {
        let parent = self.check()?;
        let (path, stamp) = self.entry(name)?;
        if self.private.mounts.is_mount(&path) || self.count(&path).is_some() {
            return Err(error("invalidPlace"));
        }
        // Case folding, Unicode normalization and short aliases must not
        // turn a guessed spelling into a different entry.
        for item in self.path.read_dir().map_err(refusal)? {
            if item.map_err(refusal)?.file_name() == name {
                path.read_dir().map_err(refusal)?;
                if identity(&self.path) == Some(parent) && identity(&path).as_ref() == Some(&stamp)
                {
                    return Ok((path, stamp));
                }
                break;
            }
        }
        Err(error("gone"))
    }

    fn list(&self, limit: usize) -> Result<Value, Value> {
        match self.rows(limit) {
            Err(e) if e["kind"] == "invalidPlace" && self.system(&self.path) => {
                Ok(json!({"folders":[], "cut":false}))
            }
            result => result,
        }
    }

    fn rows(&self, limit: usize) -> Result<Value, Value> {
        let parent = self.check()?;
        let mut rows = BinaryHeap::new();
        let mut cut = false;
        for entry in self.path.read_dir().map_err(refusal)? {
            let Ok(name) = entry.map_err(refusal)?.file_name().into_string() else {
                continue;
            };
            let Ok((path, _)) = self.entry(&name) else {
                continue;
            };
            let count = self.count(&path);
            if count.is_none() && self.private.mounts.is_mount(&path) {
                continue;
            }
            let mut modified = None;
            let (rank, kind) = if count.is_some() {
                (1, "place")
            } else if self.project(&path) {
                (2, "project")
            } else if let Some(marker) = path
                .join(".git")
                .symlink_metadata()
                .ok()
                .filter(|m| m.is_dir() || m.is_file())
            {
                // A worktree's marker is a file that stays put across commits.
                modified = if marker.is_dir() {
                    marker.modified().ok()
                } else {
                    path.metadata().and_then(|m| m.modified()).ok()
                };
                (0, "git")
            } else {
                (1, "folder")
            };
            rows.push((
                rank,
                Reverse(modified.unwrap_or(SystemTime::UNIX_EPOCH)),
                name.to_lowercase(),
                name,
                kind,
                count,
            ));
            if rows.len() > limit {
                rows.pop();
                cut = true;
            }
        }
        if identity(&self.path) != Some(parent) {
            return Err(error("gone"));
        }
        let folders: Vec<_> = rows
            .into_sorted_vec()
            .into_iter()
            .map(|(_, _, _, name, kind, count)| {
                let mut row = json!({"name":name, "kind":kind});
                if let Some(count) = count {
                    row["count"] = json!(count);
                }
                row
            })
            .collect();
        Ok(json!({"folders":folders,"cut":cut}))
    }
}

const READS_PER_PLACE: usize = 2;
const READS_PER_EXTERNAL_DISK: usize = 4;
const MAX_READS: usize = 64;
#[derive(Clone, Hash, Eq, PartialEq)]
pub(super) enum Probe {
    Folder(Option<String>),
    Target(Option<String>, bool),
    Project(Option<Identity>, bool),
    Install(String),
    Start(String),
}

type Key = (String, Probe);
type Answer = Result<(Value, Option<Identity>), Value>;

#[derive(Default)]
struct Read {
    disk: Option<PathBuf>,
    result: Mutex<Option<Answer>>,
    ready: Condvar,
}

#[cfg(test)]
type BeforeRead = std::sync::OnceLock<Arc<dyn Fn(&Path) + Send + Sync>>;

#[derive(Default)]
pub(in crate::api::phone) struct Listings {
    active: Mutex<HashMap<Key, Weak<Read>>>,
    progress: Arc<(Mutex<u64>, Condvar)>,
    #[cfg(test)]
    before: BeforeRead,
}

impl Listings {
    fn get(
        &self,
        key: Key,
        disk: Option<PathBuf>,
        wait: Duration,
        inspect: impl FnOnce() -> Answer + Send + 'static,
    ) -> Answer {
        let deadline = Instant::now() + wait;
        let mut inspect = Some(inspect);
        loop {
            let generation = *self.progress.0.lock().unwrap();
            match self.begin(key.clone(), disk.clone(), &mut inspect) {
                Ok(read) => return read.wait(deadline.saturating_duration_since(Instant::now())),
                Err(why) if inspect.is_none() || matches!(key.1, Probe::Folder(_)) => {
                    return Err(why)
                }
                Err(why) if !self.wait_for_slot(generation, deadline) => return Err(why),
                Err(_) => (),
            }
        }
    }

    fn wait_for_slot(&self, generation: u64, deadline: Instant) -> bool {
        let (_guard, timeout) = self
            .progress
            .1
            .wait_timeout_while(
                self.progress.0.lock().unwrap(),
                deadline.saturating_duration_since(Instant::now()),
                |n| *n == generation,
            )
            .unwrap();
        !timeout.timed_out() && Instant::now() < deadline
    }

    fn begin(
        &self,
        key: Key,
        disk: Option<PathBuf>,
        inspect: &mut Option<impl FnOnce() -> Answer + Send + 'static>,
    ) -> Result<Arc<Read>, Value> {
        let mut active = self.active.lock().unwrap();
        active.retain(|_, weak| {
            weak.upgrade()
                .is_some_and(|r| r.result.lock().unwrap().is_none())
        });
        let read = if let Some(read) = active.get(&key).and_then(Weak::upgrade) {
            drop(active);
            read
        } else {
            // A project may itself be a mount or link. Its two list
            // formats share one slot, independent of its parent place.
            let project = matches!(key.1, Probe::Project(..));
            let limit = if project { 1 } else { READS_PER_PLACE };
            let busy = active
                .keys()
                .filter(|(p, probe)| p == &key.0 && matches!(probe, Probe::Project(..)) == project)
                .count();
            if active.len() >= MAX_READS
                || busy >= limit
                || (disk.is_some()
                    && active
                        .values()
                        .filter_map(Weak::upgrade)
                        .filter(|read| read.disk == disk)
                        .count()
                        >= READS_PER_EXTERNAL_DISK)
            {
                return Err(error("noAnswer"));
            }
            let read = Arc::new(Read {
                disk,
                ..Read::default()
            });
            #[cfg(test)]
            let before = self.before.get().map(|hook| (hook.clone(), key.0.clone()));
            active.insert(key, Arc::downgrade(&read));
            drop(active);
            let inspect = inspect.take().unwrap();
            let worker = read.clone();
            let progress = self.progress.clone();
            std::thread::Builder::new()
                .spawn(move || {
                    #[cfg(test)]
                    if let Some((hook, path)) = before {
                        hook(Path::new(&path));
                    }
                    let value = inspect();
                    *worker.result.lock().unwrap() = Some(value);
                    worker.ready.notify_all();
                    *progress.0.lock().unwrap() += 1;
                    progress.1.notify_all();
                })
                .map_err(|_| error("noAnswer"))?;
            read
        };
        Ok(read)
    }
}

impl Read {
    fn wait(&self, wait: Duration) -> Answer {
        let (result, _) = self
            .ready
            .wait_timeout_while(self.result.lock().unwrap(), wait, |r| r.is_none())
            .unwrap();
        result.clone().unwrap_or_else(|| Err(error("noAnswer")))
    }
}

fn stamp(path: &Path, id: &Identity) -> String {
    digest(&json!([path, id]).to_string())
}

fn found(folder: &Path, agent: &dyn Harness) -> Result<Vec<String>, Value> {
    let mut names = Vec::new();
    if let Some(installer) = agent.installer() {
        names.extend_from_slice(installer.own_folders());
        names.extend_from_slice(installer.instruction_files());
    }
    names.sort_unstable();
    names.dedup();
    let mut has = Vec::new();
    for name in names {
        match folder.join(name).symlink_metadata() {
            Ok(_) => has.push(name.to_owned()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(refusal(e)),
        }
    }
    Ok(has)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Open {
    id: String,
    path: String,
    name: String,
    agent: String,
    text: String,
    trust: bool,
    stamp: String,
    seen: Vec<String>,
}

impl Open {
    fn replay(&self, book: &Book, owner: &str, core: &Core) -> Option<Value> {
        let job = book.jobs.iter().find(|j| j.id == self.id)?;
        if job.device != owner {
            return Some(error("unknownJob"));
        }
        let matches = matches!(&job.folder, Some(JobFolder::Existing {identity, seen, trust})
            if stamp(&job.project(), identity) == self.stamp && seen == &self.seen && *trust == self.trust);
        Some(
            if matches
                && job.state != State::Removed
                && job.path == self.path
                && job.name == self.name
                && job.agent.as_ref() == Some(&self.agent)
                && (job.text.as_ref() == Some(&self.text)
                    || job.digest.as_ref() == Some(&digest(&self.text)))
            {
                job.view(core)
            } else {
                error("conflict")
            },
        )
    }
}

impl Job {
    pub(super) fn prepare_start(&self, core: &Core, path: &Path) -> Result<(), &'static str> {
        if let Some(JobFolder::Existing { identity, .. }) = &self.folder {
            let place = Place::new(core, &self.path).map_err(|_| "gone")?;
            let (_, current) = place.pick(&self.name).map_err(|_| "gone")?;
            if &current != identity {
                return Err("gone");
            }
            if !core.phone_allowed(&self.device) {
                return Err("refused");
            }
        } else if !self.matches_folder(path) {
            return Err("invalidPlace");
        }
        Ok(())
    }

    pub(in crate::api::phone) fn existing(&self) -> bool {
        matches!(self.folder, Some(JobFolder::Existing { .. }))
    }

    pub(in crate::api::phone) fn review(
        &mut self,
        core: &Core,
        agent: &dyn Harness,
        needs_trust: bool,
    ) -> Result<bool, String> {
        let Some(JobFolder::Existing {
            identity,
            seen,
            trust,
        }) = &self.folder
        else {
            return Ok(false);
        };
        let place = Place::new(core, &self.path).map_err(|_| "gone")?;
        let (path, current) = place.pick(&self.name).map_err(|_| "gone")?;
        if &current != identity {
            return Err("gone".into());
        }
        let names = found(&path, agent).map_err(|_| "gone")?;
        if !self.matches_folder(&path) {
            return Err("gone".into());
        }
        if !core.phone_allowed(&self.device) {
            return Err("refused".into());
        }
        if (!trust && (needs_trust || agent.describe().trust_scope.is_none())) || &names != seen {
            self.has = Some(names);
            return Err("trustRequired".into());
        }
        Ok(!place.project(&path))
    }

    pub(in crate::api::phone) fn publish(&self, core: &Core) -> Result<(), String> {
        if let Some(JobFolder::Existing { identity, .. }) = &self.folder {
            core.record_open(&self.project(), identity)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ProjectQuery {
    List,
    Choices,
    First,
}

#[derive(Default)]
pub(in crate::api::phone) struct Projects {
    pub(in crate::api::phone) rows: Vec<(PathBuf, Value)>,
    pub(in crate::api::phone) cut: bool,
}

impl Core {
    /// Snapshot reports before touching a project. A pending adoption
    /// counts only while the project still has the recorded identity.
    pub(in crate::api::phone) fn available_projects(
        &self,
        only: Option<&str>,
        choices: bool,
    ) -> Result<Projects, String> {
        let pending = self.opened(false).unwrap_or_default();
        let mut paths: Vec<_> = self
            .reported_folders()?
            .into_iter()
            .map(|p| (p, None))
            .collect();
        for (path, stamp) in pending {
            let path = PathBuf::from(path);
            if !paths.iter().any(|(p, _)| p == &path) {
                paths.push((path, Some(stamp)));
            }
        }
        if let Some(only) = only {
            paths.retain(|(p, _)| p.to_str() == Some(only));
        }
        self.project_reads(
            paths,
            if choices {
                ProjectQuery::Choices
            } else {
                ProjectQuery::List
            },
        )
    }

    /// Project reads share one deadline, including Git discovery. A place
    /// needs only one live project, so it can return as soon as any of
    /// its projects answers with a valid identity.
    pub(super) fn project_reads(
        &self,
        paths: Vec<(PathBuf, Option<Identity>)>,
        query: ProjectQuery,
    ) -> Result<Projects, String> {
        if paths.is_empty() {
            return Ok(Projects::default());
        }
        let deadline = Instant::now() + WAIT;
        let home =
            dunce::canonicalize(self.home().ok_or("Missing home")?).map_err(|e| e.to_string())?;
        let private = Arc::new(Private::new(&home));
        let listings = &self.phone_starts.listings;
        let mut pending: Vec<_> = (0..paths.len()).collect();
        let mut reads: Vec<Option<Arc<Read>>> = vec![None; paths.len()];
        let mut answers = vec![None; paths.len()];
        let choices = query == ProjectQuery::Choices;
        loop {
            let generation = *listings.progress.0.lock().unwrap();
            let mut found = false;
            pending.retain(|&i| {
                if found {
                    return false;
                }
                let (folder, expected) = &paths[i];
                if reads[i].is_none() && Instant::now() < deadline {
                    let key = (
                        folder.to_string_lossy().into_owned(),
                        Probe::Project(expected.clone(), choices),
                    );
                    let disk = private.mounts.external(folder, &home).map(Path::to_owned);
                    let private = private.clone();
                    let home = home.clone();
                    let folder = folder.clone();
                    let expected = expected.clone();
                    let inspect = move || private.read_project(&home, &folder, expected, choices);
                    reads[i] = listings.begin(key, disk, &mut Some(inspect)).ok();
                }
                let Some(read) = &reads[i] else { return true };
                let result = read.result.lock().unwrap();
                let Some(answer) = result.as_ref() else {
                    return true;
                };
                if let Ok((details, stamp)) = answer {
                    if query != ProjectQuery::First || stamp.is_some() {
                        answers[i] = Some((folder.clone(), details.clone()));
                        found = query == ProjectQuery::First;
                    }
                }
                false
            });
            if found || pending.is_empty() || Instant::now() >= deadline {
                break;
            }
            listings.wait_for_slot(generation, deadline);
        }
        Ok(Projects {
            rows: answers.into_iter().flatten().collect(),
            cut: !pending.is_empty(),
        })
    }

    pub(super) fn probe(
        &self,
        path: &str,
        probe: Probe,
        wait: Duration,
        inspect: impl FnOnce(&Core) -> Answer + Send + 'static,
    ) -> Answer {
        let core = self
            .phone_starts
            .host
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| error("failed"))?;
        let disk = Mounts::current()
            .external(Path::new(path), core.home().ok_or_else(|| error("failed"))?)
            .map(Path::to_owned);
        self.phone_starts
            .listings
            .get((path.to_owned(), probe), disk, wait, move || inspect(&core))
    }

    fn read_place(&self, owner: &str, path: String, name: Option<String>) -> Answer {
        let answer = self.probe(
            &path.clone(),
            Probe::Folder(name.clone()),
            WAIT,
            move |core| match name {
                None => Place::new(core, &path)?
                    .list(MAX_FOLDERS)
                    .map(|rows| (rows, None)),
                Some(name) => core
                    .inspect(&path, &name)
                    .map(|(choice, id)| (choice, Some(id))),
            },
        );
        if !self.phone_allowed(owner) {
            return Err(error("refused"));
        }
        answer
    }

    /// Only the holder of a saved job's lease can request installation.
    /// Check the place again after reservation and before creating anything.
    pub(super) fn install(&self, job: &Job, parent: Identity, deadline: Instant) -> Answer {
        let make = job.url.is_none();
        let device = job.device.clone();
        let folder = job.path.clone();
        let child = job.name.clone();
        let wait = deadline.saturating_duration_since(Instant::now());
        self.probe(
            &job.path,
            Probe::Install(job.start.clone()),
            wait,
            move |core| {
                if Place::new(core, &folder)?.check()? != parent {
                    return Err(error("invalidPlace"));
                }
                if !core.phone_allowed(&device) {
                    return Err(error("refused"));
                }
                if Instant::now() >= deadline {
                    return Err(error("noAnswer"));
                }
                if !make {
                    return match Path::new(&folder).join(&child).symlink_metadata() {
                        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((Value::Null, None)),
                        _ => Err(error("taken")),
                    };
                }
                match core.create_project(&folder, &child) {
                    Ok(result) if !result.taken => super::installed_folder(Path::new(&result.path))
                        .map(|stamp| (Value::Null, Some(stamp)))
                        .ok_or_else(|| error("invalidPlace")),
                    Ok(_) => Err(error("taken")),
                    Err(_) => Err(error("failed")),
                }
            },
        )
    }

    pub(super) fn target(&self, path: &str, name: Option<&str>, prepare: bool) -> Answer {
        let dest = name
            .map(|n| child(path, n).ok_or_else(|| error("invalidName")))
            .transpose()?;
        let key = Probe::Target(name.map(str::to_owned), prepare);
        let parent = path.to_owned();
        self.probe(path, key, WAIT, move |core| {
            let place = Place::new(core, &parent)?;
            let stamp = place.check().map_err(|e| {
                if e["kind"] == "noAnswer" {
                    e
                } else {
                    error("invalidPlace")
                }
            })?;
            let Some(dest) = dest else {
                return Ok((Value::Null, Some(stamp)));
            };
            let answer = match dest.symlink_metadata() {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    if prepare {
                        core.project_choices(vec![dest])
                            .map_err(|_| error("failed"))?
                            .remove(0)
                    } else {
                        json!({"state":"free"})
                    }
                }
                Ok(m)
                    if !prepare
                        && m.is_dir()
                        && place.project(&dest)
                        && !place.private.contains(&dest)
                        && identity(&dest).is_some() =>
                {
                    json!({"state":"project","project":dest})
                }
                _ => return Err(error("taken")),
            };
            if identity(&place.path).as_ref() != Some(&stamp) {
                return Err(error("invalidPlace"));
            }
            Ok((answer, Some(stamp)))
        })
    }

    pub(super) fn list_place(&self, owner: &str, path: String) -> Result<Value, String> {
        Ok(self
            .read_place(owner, path, None)
            .map(|(rows, _)| rows)
            .unwrap_or_else(|e| e))
    }

    pub(super) fn inspect_folder(
        &self,
        owner: &str,
        path: &str,
        name: &str,
    ) -> Result<(Value, Identity), Value> {
        let (choice, id) = self.read_place(owner, path.into(), Some(name.into()))?;
        Ok((
            choice,
            id.expect("a folder inspection supplies its identity"),
        ))
    }

    fn inspect(&self, path: &str, name: &str) -> Result<(Value, Identity), Value> {
        let (folder, id) = Place::new(self, path)?.pick(name)?;
        let failed = |_| error("failed");
        let mut result = self
            .project_choices(vec![folder.clone()])
            .map_err(failed)?
            .remove(0);
        let settings = self.phone_defaults().map_err(failed)?;
        let (_, dirs) = self
            .phone_account(&settings, result["value"].as_str().unwrap())
            .map_err(failed)?;
        let registry = self.registry.snapshot();
        let mut trusted = Vec::new();
        let mut has = json!({});
        let mut scope = json!({});
        for option in result["agents"].as_array().unwrap() {
            let agent = option["value"].as_str().unwrap();
            let harness = registry
                .adapter_for(agent)
                .ok_or_else(|| error("agentUnavailable"))?;
            has[agent] = json!(found(&folder, harness)?);
            if let Some(sentence) = harness.describe().trust_scope {
                scope[agent] = json!(sentence);
                if self
                    .integrated_trust_status(agent, &folder, dirs.of(agent))
                    .map_err(failed)?["trusted"]
                    == true
                {
                    trusted.push(agent.to_owned());
                }
            }
        }
        if identity(&folder).as_ref() != Some(&id) {
            return Err(error("gone"));
        }
        result["state"] = json!("folder");
        result["stamp"] = json!(stamp(&folder, &id));
        result["has"] = has;
        result["trusted"] = json!(trusted);
        result["scope"] = scope;
        Ok((result, id))
    }

    pub(super) fn open_folder(&self, owner: String, open: Open) -> Result<Value, String> {
        if uuid::Uuid::parse_str(&open.id).is_err()
            || open.text.trim().is_empty()
            || open.text.len() > 65536
        {
            return Ok(error("conflict"));
        }
        if let Some(reply) = open.replay(&Book::read(self, false)?, &owner, self) {
            return Ok(reply);
        }
        let (offered, identity) = match self.inspect_folder(&owner, &open.path, &open.name) {
            Ok(choice) => choice,
            Err(answer) => return Ok(answer),
        };
        if offered["stamp"] != open.stamp {
            return Ok(error("gone"));
        }
        let has = &offered["has"][&open.agent];
        if has.is_null() {
            return Ok(error("agentUnavailable"));
        }
        if *has != json!(open.seen)
            || (!open.trust
                && !offered["trusted"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a == &open.agent))
        {
            return Ok(json!({"state":"error","kind":"trustRequired","has":has}));
        }

        let mut book = Book::open(self)?;
        if !self.phone_allowed(&owner) {
            return Ok(error("refused"));
        }
        if let Some(reply) = open.replay(&book, &owner, self) {
            return Ok(reply);
        }
        if book
            .jobs
            .iter()
            .filter(|j| j.device == owner && j.state != State::Removed)
            .count()
            >= LIMIT
        {
            return Ok(error("tooMany"));
        }
        let i = book.jobs.len();
        let mut job = Job::new(owner, open.id, open.path, open.name, &offered);
        job.folder = Some(JobFolder::Existing {
            identity,
            seen: open.seen,
            trust: open.trust,
        });
        job.state = State::Ready;
        job.agent = Some(open.agent);
        job.text = Some(open.text);
        book.jobs.push(job);
        book.finish(self, i)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{call, host};
    use super::*;
    use crate::{adapter, integrated, scratch::Scratch};
    use std::fs;

    fn list(core: &Core, path: &Path) -> Value {
        call(core, 1, json!({"op":"folders","path":path}))
    }

    fn pick(core: &Core, name: &str) -> Value {
        call(
            core,
            1,
            json!({"op":"folder","path":core.home(),"name":name}),
        )
    }

    #[test]
    fn only_listed_places_and_visible_siblings_can_be_picked() {
        let home = Scratch::new("phone-siblings");
        let core = host(&home);
        let root = core.home().unwrap();
        let private = crate::home::dir(root).join("internal");
        for name in [
            "work/project",
            "work/sub/child",
            "Documents",
            "Desktop",
            "Downloads",
            ".hidden",
            "other",
            "repo/.git",
        ] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        fs::create_dir_all(&private).unwrap();
        fs::write(root.join("file"), "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(root.join("other"), root.join("link")).unwrap();
            symlink(root.parent().unwrap(), root.join("outside")).unwrap();
        }
        #[cfg(target_os = "macos")]
        fs::create_dir(root.join("Example.app")).unwrap();
        core.plugin_projects(
            [
                root.to_owned(),
                root.join("work").join("project"),
                private.clone(),
            ]
            .map(|p| p.to_str().unwrap().to_owned())
            .to_vec(),
        )
        .unwrap();
        let choices = call(&core, 1, json!({"op":"choices"}));
        assert_eq!(choices["places"].as_array().unwrap().len(), 2, "{choices}");
        assert_eq!(
            list(&core, root),
            json!({"folders":[
            {"name":"repo","kind":"git"},{"name":"other","kind":"folder"},
            {"name":"work","kind":"place","count":1}],"cut":false})
        );
        assert_eq!(
            list(&core, &root.join("work"))["folders"],
            json!([
            {"name":"sub","kind":"folder"},{"name":"project","kind":"project"}])
        );
        for path in [
            root.parent().unwrap(),
            root.ancestors().last().unwrap(),
            &root.join("work").join("sub"),
            private.parent().unwrap(),
            &root.join("work").join(".."),
        ] {
            assert_eq!(list(&core, path)["kind"], "invalidPlace");
        }
        for name in [
            "work",
            "Documents",
            "Desktop",
            "Downloads",
            "file",
            ".hidden",
            "link",
            "outside",
            "OTHER",
            "a:b",
            "work/project",
            "a\\b",
            "..",
            "nonexistent",
        ] {
            assert_eq!(pick(&core, name)["state"], "error", "{name}");
        }
        assert_eq!(pick(&core, "other")["state"], "folder");
        assert!(core.phone_opened_projects().unwrap().is_empty());
        core.plugin_projects(vec![]).unwrap();
        assert_eq!(list(&core, &root.join("work"))["kind"], "invalidPlace");
        core.phone_host_closed();
        assert_eq!(list(&core, root)["kind"], "refused");
        assert_eq!(pick(&core, "other")["kind"], "refused");
    }

    #[test]
    fn settings_are_top_level_names_for_the_selected_harness() {
        let home = Scratch::new("phone-settings");
        for name in [".claude", ".mcp.json", "CLAUDE.md", "GEMINI.md"] {
            fs::write(home.join(name), "private").unwrap();
        }
        assert_eq!(
            found(&home, &adapter::ClaudeCode).unwrap(),
            [".claude", ".mcp.json", "CLAUDE.md"]
        );
        assert_eq!(
            found(&home, &crate::antigravity::Antigravity).unwrap(),
            ["GEMINI.md"]
        );
    }

    #[test]
    fn listing_keeps_the_first_sorted_names_and_no_times() {
        let home = Scratch::new("phone-limit");
        let core = host(&home);
        let root = core.home().unwrap();
        for n in 0..3 {
            fs::create_dir(root.join(format!("dir{n:04}"))).unwrap();
        }
        fs::create_dir_all(root.join("z").join(".git")).unwrap();
        let answer = Place::new(&core, root.to_str().unwrap())
            .unwrap()
            .list(3)
            .unwrap();
        assert_eq!(answer["cut"], true);
        assert_eq!(answer["folders"].as_array().unwrap().len(), 3);
        assert_eq!(answer["folders"][0], json!({"name":"z","kind":"git"}));
        assert_eq!(answer["folders"][2]["name"], "dir0001");
    }

    #[test]
    fn a_timed_out_read_is_shared_and_pending_reads_are_bounded() {
        let listings = Listings::default();
        let mut gates = Vec::new();
        for n in 0..READS_PER_PLACE {
            let key = ("one".into(), Probe::Folder(Some(n.to_string())));
            let (send, recv) = std::sync::mpsc::channel();
            let answer = listings.get(key.clone(), None, Duration::ZERO, move || {
                recv.recv().unwrap();
                Ok((json!(1), None))
            });
            gates.push(send);
            assert_eq!(answer.err(), Some(error("noAnswer")));
            assert_eq!(
                listings
                    .get(key, None, Duration::ZERO, || unreachable!())
                    .err(),
                Some(error("noAnswer"))
            );
            if n == 0 {
                let other = listings.get(
                    ("two".into(), Probe::Folder(None)),
                    None,
                    Duration::from_secs(30),
                    || Ok((json!(2), None)),
                );
                assert_eq!(other.unwrap().0, json!(2));
            }
        }
        let full = listings.get(
            ("one".into(), Probe::Folder(None)),
            None,
            Duration::from_secs(30),
            || Ok((json!(3), None)),
        );
        for gate in gates {
            gate.send(()).unwrap();
        }
        assert_eq!(full.err(), Some(error("noAnswer")));
        assert_eq!(
            refusal(io::ErrorKind::PermissionDenied.into()),
            error("noAccess")
        );
    }

    #[test]
    fn places_on_a_stalled_disk_leave_room_for_other_disks() {
        let listings = Listings::default();
        let disk = Some(PathBuf::from("stalled"));
        let mut gates = Vec::new();
        for n in 0..READS_PER_EXTERNAL_DISK {
            let (send, recv) = std::sync::mpsc::channel();
            let answer = listings.get(
                (n.to_string(), Probe::Folder(None)),
                disk.clone(),
                Duration::ZERO,
                move || {
                    recv.recv().unwrap();
                    Ok((json!(1), None))
                },
            );
            assert_eq!(answer.err(), Some(error("noAnswer")));
            gates.push(send);
        }
        let read = |disk| {
            listings.get(
                ("another".into(), Probe::Folder(None)),
                disk,
                Duration::from_secs(30),
                || Ok((json!(2), None)),
            )
        };
        assert_eq!(read(disk).err(), Some(error("noAnswer")));
        assert_eq!(read(Some("healthy".into())).unwrap().0, json!(2));
        for gate in gates {
            gate.send(()).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn refused_system_folders_report_no_access_and_missing_ones_report_gone() {
        use std::os::unix::fs::PermissionsExt;
        let home = Scratch::new("phone-no-access");
        let core = host(&home);
        let root = core.home().unwrap();
        let docs = root.join("Documents");
        let places = [docs.clone(), docs.join("plans"), root.join("dev")];
        let mut projects = Vec::new();
        for place in &places {
            let project = place.join("project");
            fs::create_dir_all(&project).unwrap();
            projects.push(project.to_str().unwrap().into());
        }
        core.plugin_projects(projects).unwrap();
        for place in &places {
            assert!(list(&core, place)["folders"].is_array());
            let original = fs::metadata(place).unwrap().permissions();
            for mode in [0o000, 0o111, 0o311] {
                fs::set_permissions(place, fs::Permissions::from_mode(mode)).unwrap();
                let denied = place.read_dir().is_err();
                let answer = list(&core, place);
                fs::set_permissions(place, original.clone()).unwrap();
                // A privileged test process can read past ordinary permission bits.
                if denied {
                    assert_eq!(answer, error("noAccess"), "{place:?} {mode:o}");
                }
            }
        }
        fs::rename(&docs, root.join("moved")).unwrap();
        assert_eq!(list(&core, &docs), error("gone"));
    }

    #[test]
    fn deleted_projects_only_leave_rows_where_checking_would_ask_for_permission() {
        let home = Scratch::new("phone-stale");
        let core = host(&home);
        let root = core.home().unwrap();
        let old = root.join("old");
        let docs = root.join("Documents");
        fs::create_dir_all(old.join("other")).unwrap();
        fs::create_dir(&docs).unwrap();
        core.plugin_projects(
            [old.join("gone"), docs.join("gone")]
                .map(|p| p.to_str().unwrap().into())
                .to_vec(),
        )
        .unwrap();
        assert_eq!(
            list(&core, root)["folders"],
            json!([
                {"name":"Documents","kind":"place","count":1},
                {"name":"old","kind":"folder"}
            ])
        );
        assert_eq!(pick(&core, "old")["state"], "folder");
        assert_eq!(list(&core, &docs), json!({"folders":[], "cut":false}));
        assert_eq!(pick(&core, "Documents")["kind"], "invalidPlace");
    }

    #[test]
    fn xdg_uses_configured_home_folders_and_preserves_case() {
        let home = Scratch::new("phone-xdg");
        let dirs = xdg_folders(&home, &format!(
            "XDG_DOWNLOAD_DIR=\"$HOME/Hämtningar\"\nXDG_PICTURES_DIR=\"{}\"\nXDG_MUSIC_DIR=\"$HOME/\"\n",
            home.join("Bilder").display()));
        for name in ["Hämtningar", "Bilder", "Templates", "Desktop"] {
            assert!(dirs.contains(&home.join(name)), "{name}");
        }
        for name in ["Downloads", "Music", "templates", "links", "library"] {
            assert!(
                !dirs
                    .iter()
                    .any(|d| d.as_os_str() == home.join(name).as_os_str()),
                "{name}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn git_activity_decides_which_repositories_fit() {
        let home = Scratch::new("phone-git-order");
        let core = host(&home);
        let root = core.home().unwrap();
        let set_time = |path: &Path, time| {
            fs::File::open(path)
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(time))
                .unwrap()
        };
        for (name, folder, marker) in [("active", 1, 5), ("idle", 4, 2), ("linked", 3, 1)] {
            let dir = root.join(name);
            let git = dir.join(".git");
            fs::create_dir(&dir).unwrap();
            if name == "linked" {
                fs::write(&git, "gitdir: elsewhere").unwrap();
            } else {
                fs::create_dir(&git).unwrap();
            }
            set_time(&dir, folder);
            set_time(&git, marker);
        }
        let rows = Place::new(&core, root.to_str().unwrap())
            .unwrap()
            .list(2)
            .unwrap();
        assert_eq!(
            rows,
            json!({"folders":[{"name":"active","kind":"git"},{"name":"linked","kind":"git"}],"cut":true})
        );
    }

    #[test]
    fn home_and_project_places_exclude_roots_and_every_ancestor_of_home() {
        let base = Scratch::new("phone-places");
        let root = dunce::canonicalize(&base).unwrap();
        let home = root.join("team").join("me");
        let other = root.join("data");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir(&other).unwrap();
        let private = Private::new(&home);
        for path in home.ancestors().skip(1) {
            assert!(!private.place(path, &home));
        }
        assert!(private.place(&home, &home));
        assert!(private.place(&other, &home));
        let drive = home.ancestors().last().unwrap();
        assert!(!private.place(drive, drive));
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "mounts a temporary APFS disk image"]
    fn mounted_home_and_project_volume_are_places() {
        use std::process::Command;
        struct Mount(PathBuf);
        impl Drop for Mount {
            fn drop(&mut self) {
                assert!(Command::new("hdiutil")
                    .args(["detach", "-quiet"])
                    .arg(&self.0)
                    .status()
                    .unwrap()
                    .success());
            }
        }
        let base = Scratch::new("phone-mounted");
        let root = dunce::canonicalize(&base).unwrap();
        let image = root.join("home.dmg");
        let volume = root.join("home");
        fs::create_dir(&volume).unwrap();
        assert!(Command::new("hdiutil")
            .args(["create", "-quiet", "-size", "10m", "-fs", "APFS", "-volname", "home"])
            .arg(&image)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("hdiutil")
            .args(["attach", "-quiet", "-nobrowse", "-mountpoint"])
            .arg(&volume)
            .arg(&image)
            .status()
            .unwrap()
            .success());
        let _mount = Mount(volume.clone());
        let mounts = Mounts::current();
        assert_eq!(mounts.external(&volume, &root), Some(volume.as_path()));
        assert!(mounts.container(Path::new("/Volumes"), &root));
        let core = host(&volume);
        fs::create_dir(volume.join("notes")).unwrap();
        assert_eq!(
            call(&core, 1, json!({"op":"choices"}))["places"][0]["path"],
            json!(volume)
        );
        assert!(list(&core, &volume)["folders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == "notes"));
        assert_eq!(
            call(
                &core,
                1,
                json!({"op":"make","id":uuid::Uuid::new_v4().to_string(),"path":volume,"name":"new"})
            )["state"],
            "ready"
        );
        let other = host(&base);
        assert_eq!(pick(&other, "home")["kind"], "gone");
        other
            .plugin_projects(vec![volume.join("notes").to_str().unwrap().into()])
            .unwrap();
        assert!(list(&other, &volume)["folders"].is_array());
        assert_eq!(pick(&other, "home")["kind"], "invalidPlace");
    }

    #[test]
    fn unchanged_window_report_adopts_a_recreated_project() {
        let home = Scratch::new("phone-adopt");
        let root = dunce::canonicalize(&home).unwrap();
        let core = Arc::new(Core::with_store(
            crate::hub::Hub::new(Default::default()),
            Some(root.clone()),
            adapter::Registry::for_test(vec![]),
            false,
        ));
        core.serve_phone_projects();
        core.sessions_held_here(vec![]);
        let held = || {
            vec![crate::sessions_held::HeldProject {
                path: root.join("notes").to_str().unwrap().into(),
                name: "notes".into(),
                identity: None,
                inactive: false,
            }]
        };
        core.projects_held_here(held());
        let made = call(
            &core,
            1,
            json!({"op":"make","id":uuid::Uuid::new_v4().to_string(),"path":root,"name":"notes"}),
        );
        assert_eq!(made["state"], "ready", "{made}");
        assert_eq!(core.phone_opened_projects().unwrap().len(), 1);
        core.projects_held_here(held());
        assert!(core.phone_opened_projects().unwrap().is_empty());
        core.projects_held_here(vec![]);
        assert!(core.phone_folders().unwrap().is_empty());
    }

    fn request(core: &Core, agent: &str) -> Value {
        let choice = pick(core, "notes");
        assert_eq!(choice["state"], "folder", "{choice}");
        assert_eq!(choice["trusted"], json!([]));
        json!({"op":"open","id":uuid::Uuid::new_v4().to_string(),"path":core.home(),
            "name":"notes","text":"Hello","agent":agent,"stamp":choice["stamp"],
            "trust":false,"seen":choice["has"][agent]})
    }

    #[cfg(unix)]
    #[test]
    fn an_agent_without_a_trust_record_needs_consent_and_opens_once() {
        let home = Scratch::new("phone-opens");
        let root = dunce::canonicalize(&home).unwrap();
        let core = Arc::new(Core::with_store(
            crate::hub::Hub::new(Default::default()),
            Some(root.clone()),
            crate::api::tests::phone_test_registry(),
            false,
        ));
        core.serve_phone_projects();
        core.sessions_held_here(vec![]);
        let folder = root.join("notes");
        fs::create_dir(&folder).unwrap();
        let mut open = request(&core, "reforking");
        assert_eq!(
            call(&core, 1, open.clone()),
            json!({"kind":"trustRequired","state":"error","has":[]})
        );
        assert!(core.phone_folders().unwrap().is_empty());
        open["trust"] = json!(true);
        let job = call(&core, 1, open.clone());
        assert_eq!(job["state"], "started", "{job}");
        assert_eq!(job["text"], Value::Null);
        assert!(job["token"].is_string());
        assert_eq!(call(&core, 1, open.clone()), job);
        assert_eq!(call(&host(&home), 1, open.clone()), job);
        assert_eq!(call(&core, 2, open.clone())["kind"], "unknownJob");
        open["text"] = json!("Changed");
        assert_eq!(call(&core, 1, open.clone())["kind"], "conflict");
        assert_eq!(
            call(
                &core,
                1,
                json!({"op":"make","id":open["id"],"path":root,"name":"notes"})
            )["kind"],
            "conflict"
        );
        assert_eq!(
            fs::read_to_string(folder.join("launched"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        assert_eq!(core.phone_folders().unwrap(), std::slice::from_ref(&folder));
        core.plugin_projects(vec![folder.to_str().unwrap().into()])
            .unwrap();
        assert_eq!(core.phone_folders().unwrap(), std::slice::from_ref(&folder));
        core.projects_held_here(vec![crate::sessions_held::HeldProject {
            path: folder.to_str().unwrap().into(),
            name: "notes".into(),
            identity: None,
            inactive: false,
        }]);
        assert!(core.phone_opened_projects().unwrap().is_empty());
        assert_eq!(core.phone_folders().unwrap(), [folder]);
        let run = core
            .sessions_held()
            .into_iter()
            .find(|r| r.token == job["token"])
            .unwrap();
        integrated::stop_for_takeover(&core.integrated, run.run.as_deref().unwrap()).unwrap();
    }

    type Hook = std::sync::OnceLock<Box<dyn Fn(&Path) + Send + Sync>>;

    #[derive(Default)]
    struct Local {
        reading: Hook,
        writing: Hook,
    }
    impl Harness for Local {
        fn describe(&self) -> &adapter::Description {
            &crate::codex_harness::CODEX_HARNESS
        }
        fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
            Some("local".into())
        }
        fn launch(&self, _: &adapter::LaunchCtx, _: &str) -> Result<adapter::Surface, String> {
            unreachable!()
        }
        fn resume(&self, _: &adapter::LaunchCtx, _: &str) -> Result<adapter::Surface, String> {
            unreachable!()
        }
        fn integrated(&self) -> Option<&dyn integrated::Protocol> {
            Some(self)
        }
        fn installer(&self) -> Option<&dyn crate::installer::Installer> {
            adapter::Codex.installer()
        }
    }

    impl integrated::Protocol for Local {
        fn name(&self) -> &'static str {
            "local"
        }
        fn command(&self, _: &integrated::Launch) -> Result<integrated::Prepared, String> {
            Err("Cannot start".into())
        }
        fn driver(&self, _: &integrated::Launch) -> Box<dyn integrated::Driver> {
            unreachable!()
        }
        fn trusted(
            &self,
            home: &Path,
            _: Option<&Path>,
            _: &HashMap<String, String>,
            folder: &Path,
        ) -> bool {
            if let Some(hook) = self.reading.get() {
                hook(folder);
            }
            crate::codex_install::codex_trusts(&home.join("local.toml"), folder)
        }
        fn trust_exact(
            &self,
            home: &Path,
            _: Option<&Path>,
            _: &HashMap<String, String>,
            folder: &Path,
            check: &mut dyn FnMut() -> Result<(), String>,
        ) -> Result<(), String> {
            if let Some(hook) = self.writing.get() {
                hook(folder);
            }
            crate::codex_install::record_exact(&home.join("local.toml"), folder, check)
        }
        fn trust_target(
            &self,
            home: &Path,
            _: Option<&Path>,
            _: &HashMap<String, String>,
            folder: &Path,
        ) -> PathBuf {
            crate::codex_install::codex_trust_target(home, &home.join("local.toml"), folder)
        }
        fn trust(
            &self,
            home: &Path,
            _: Option<&Path>,
            _: &HashMap<String, String>,
            folder: &Path,
        ) -> Result<(), String> {
            crate::codex_install::codex_trust(&home.join("local.toml"), folder)
        }
    }

    fn local(home: &Path) -> (Arc<Core>, Arc<Local>, Value) {
        let root = dunce::canonicalize(home).unwrap();
        let local = Arc::new(Local::default());
        let core = Arc::new(Core::with_store(
            crate::hub::Hub::new(Default::default()),
            Some(root.clone()),
            adapter::Registry::for_test(vec![local.clone()]),
            true,
        ));
        core.serve_phone_projects();
        fs::create_dir(root.join("notes")).unwrap();
        let mut open = request(&core, "codex");
        open["trust"] = json!(true);
        (core, local, open)
    }

    #[cfg(unix)]
    #[test]
    fn swapping_a_folder_while_trust_waits_cannot_trust_the_replacement() {
        let home = Scratch::new("phone-swap");
        let outside = Scratch::new("phone-outside");
        let (core, agent, open) = local(&home);
        let (tx, rx) = std::sync::mpsc::channel();
        let (resume, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let _ = agent.writing.set(Box::new(move |_| {
            tx.send(()).unwrap();
            wait.lock().unwrap().recv().unwrap();
        }));
        let other = core.clone();
        let worker = std::thread::spawn(move || call(&other, 1, open));
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        let lock = crate::hook::lock_state();
        resume.send(()).unwrap();
        fs::rename(home.join("notes"), home.join("was")).unwrap();
        std::os::unix::fs::symlink(&*outside, home.join("notes")).unwrap();
        drop(lock);
        let job = worker.join().unwrap();
        assert_eq!(job["kind"], "gone", "{job}");
        assert!(!home.join("local.toml").exists());
        assert!(core.phone_opened_projects().unwrap().is_empty());
    }

    #[test]
    fn settings_or_unpairing_during_launch_prevent_trust_and_publication() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for unpair in [false, true] {
            let home = Scratch::new("phone-between");
            let (core, agent, open) = local(&home);
            let host = Arc::downgrade(&core);
            let reads = AtomicUsize::new(0);
            let _ = agent.reading.set(Box::new(move |path| {
                if reads.fetch_add(1, Ordering::SeqCst) == 1 {
                    if unpair {
                        let id: crate::account_crypto::wire::Id = [1; 16].into();
                        host.upgrade().unwrap().phone_removed(&id.to_string());
                    } else {
                        fs::create_dir(path.join(".codex")).unwrap();
                    }
                }
            }));
            let job = call(&core, 1, open.clone());
            assert_eq!(
                job["kind"],
                if unpair { "refused" } else { "trustRequired" },
                "{job}"
            );
            if !unpair {
                assert_eq!(job["has"], json!([".codex"]));
                assert_eq!(call(&core, 1, open), job);
            }
            assert!(!home.join("local.toml").exists());
            assert!(core.phone_opened_projects().unwrap().is_empty());
        }
    }

    #[test]
    fn completed_clone_keeps_its_folder_while_both_place_slots_are_busy() {
        use super::super::Progress;
        use crate::Sink;
        let home = Scratch::new("phone-clone-busy");
        let core = host(&home);
        let root = core.home().unwrap();
        let lease = tempfile::NamedTempFile::new_in(root).unwrap();
        lease.as_file().try_lock().unwrap();
        let mut job = Job::new(
            "owner".into(),
            "clone".into(),
            root.to_str().unwrap().into(),
            "repo".into(),
            &json!({}),
        );
        job.state = State::Cloning;
        job.worker = Some("git".into());
        job.lease = Some(lease.path().to_owned());
        let project = job.project();
        fs::create_dir(&project).unwrap();
        let sink = Progress {
            core: core.clone(),
            device: job.device.clone(),
            id: job.id.clone(),
            _lease: lease,
        };
        let mut book = Book::open(&core).unwrap();
        book.jobs.push(job);
        book.save().unwrap();
        drop(book);

        let mut gates = vec![];
        for n in 0..READS_PER_PLACE {
            let (send, wait) = std::sync::mpsc::channel::<()>();
            let key = (
                root.to_str().unwrap().into(),
                Probe::Folder(Some(n.to_string())),
            );
            let result = core
                .phone_starts
                .listings
                .get(key, None, Duration::ZERO, move || {
                    let _ = wait.recv();
                    Ok((Value::Null, None))
                });
            assert_eq!(result.err(), Some(error("noAnswer")));
            gates.push(send);
        }
        sink.emit(
            "clone_progress",
            json!({"state":"complete","path":project,"id":"git"}),
        );
        let book = Book::read(&core, false).unwrap();
        drop(gates);
        assert!(
            book.jobs[0].state == State::Ready,
            "{}",
            book.jobs[0].view(&core)
        );
        assert!(book.jobs[0].matches_folder(&project));
        assert_eq!(
            core.phone_opened_projects().unwrap(),
            vec![project.to_str().unwrap()]
        );
    }

    #[test]
    fn dead_siblings_share_one_read_each_across_both_lists() {
        let home = Scratch::new("phone-dead-siblings");
        let core = host(&home);
        let place = core.home().unwrap().join("work");
        let paths = ["0-dead", "1-dead", "a", "b"].map(|name| place.join(name));
        for path in &paths {
            fs::create_dir_all(path).unwrap();
        }
        core.plugin_projects(paths.iter().map(|p| p.to_str().unwrap().into()).collect())
            .unwrap();
        let (resume, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let (entered, blocked) = std::sync::mpsc::channel();
        let _ = core.phone_starts.listings.before.set(Arc::new(move |path| {
            if path.ends_with("0-dead") || path.ends_with("1-dead") {
                entered.send(path.to_owned()).unwrap();
                let _ = wait.lock().unwrap().recv();
            }
        }));
        for round in 0..2 {
            let other = core.clone();
            let choices = std::thread::spawn(move || call(&other, 1, json!({"op":"choices"})));
            if round == 0 {
                for _ in 0..2 {
                    blocked.recv_timeout(Duration::from_secs(30)).unwrap();
                }
            }
            let folders = core.phone_folders().unwrap();
            let listed = choices.join().unwrap();
            assert_eq!(listed["places"][0]["path"], json!(place), "{listed}");
            assert_eq!(listed["places"][0]["count"], 2);
            assert_eq!(listed["cut"], true);
            assert_eq!(folders, paths[2..]);
            assert!(blocked.try_recv().is_err());
        }
        let selected = core.available_projects(paths[2].to_str(), false).unwrap();
        assert_eq!(selected.rows.len(), 1);
        assert!(!selected.cut);
        let made = call(
            &core,
            2,
            json!({"op":"make", "path":place, "name":"fresh", "id":uuid::Uuid::new_v4().to_string()}),
        );
        assert_eq!(made["state"], "ready", "{made}");
        let reads: Vec<_> = core
            .phone_starts
            .listings
            .active
            .lock()
            .unwrap()
            .values()
            .filter_map(Weak::upgrade)
            .collect();
        drop(resume);
        for read in reads {
            assert!(read.wait(Duration::from_secs(30)).is_ok());
        }
    }

    // A blocking lock here would let the caller time out and mask a
    // regression while the worker is still parked on its gate.
    /// A program another test starts holds a copy of every open file until
    /// it runs, so a lock let go can stand a moment longer. One held by the
    /// project read stands for as long as the test keeps that read waiting.
    fn assert_book_unlocked(core: &Core) {
        let path = Book::read(core, false)
            .unwrap()
            .path
            .with_extension("json.lock");
        let file = fs::File::options().write(true).open(path).unwrap();
        let (locked, taken) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            file.lock().unwrap();
            drop(file);
            let _ = locked.send(());
        });
        taken
            .recv_timeout(Duration::from_secs(30))
            .expect("project read holds the job lock");
    }

    #[test]
    fn stalled_creation_and_choices_leave_other_places_and_retirement_available() {
        let home = Scratch::new("phone-places-stall");
        let core = host(&home);
        let root = core.home().unwrap();
        let dead = root.join("offline");
        let good = root.join("work");
        let mut projects = vec![dead.join("old")];
        for i in 0..READS_PER_PLACE + 2 {
            projects.push(good.join(i.to_string()));
        }
        for path in &projects {
            fs::create_dir_all(path).unwrap();
        }
        crate::hook::tests::repository(&projects[1])
            .remote("origin", "https://forge.test/team/repo.git")
            .unwrap();
        core.plugin_projects(
            projects
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
        )
        .unwrap();
        let make = |path: &Path, name: &str| json!({"op":"make", "path":path, "name":name, "id":uuid::Uuid::new_v4().to_string()});
        let ready = call(&core, 2, make(root, "first"));
        assert_eq!(ready["state"], "ready");

        let (entered, blocked) = std::sync::mpsc::channel();
        let (resume, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let stalled = dead.clone();
        let _ = core.phone_starts.listings.before.set(Arc::new(move |path| {
            if path.starts_with(&stalled) {
                entered.send(()).unwrap();
                let _ = wait.lock().unwrap().recv();
            }
        }));
        let run = |request| {
            let other = core.clone();
            std::thread::spawn(move || call(&other, 1, request))
        };
        let making = run(make(&dead, "new"));
        blocked.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_book_unlocked(&core);
        let choices = run(json!({"op":"choices"}));
        blocked.recv_timeout(Duration::from_secs(30)).unwrap();
        let mut clone = make(&dead, "copy");
        clone["op"] = json!("clone");
        clone["url"] = json!("https://forge.test/team/repo");
        let cloning = run(clone);
        core.retire_phone_project(Path::new(ready["project"].as_str().unwrap()));
        assert_eq!(call(&core, 2, make(root, "fresh"))["state"], "ready");
        let listed = choices.join().unwrap();
        assert_eq!(making.join().unwrap(), error("noAnswer"));
        assert_eq!(cloning.join().unwrap(), error("noAnswer"));
        let reads: Vec<_> = core
            .phone_starts
            .listings
            .active
            .lock()
            .unwrap()
            .values()
            .filter_map(Weak::upgrade)
            .collect();
        drop(resume);
        for read in reads {
            assert!(read.wait(Duration::from_secs(30)).is_ok());
        }
        assert_eq!(listed["places"][0]["path"], json!(good), "{listed}");
        assert_eq!(listed["places"][0]["count"], READS_PER_PLACE + 2);
        assert!(listed["places"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["home"] == true));
        assert_eq!(listed["repositories"].as_array().unwrap().len(), 1);
        assert!(!dead.join("new").exists() && !dead.join("copy").exists());
        let book = Book::open(&core).unwrap();
        assert!(book.jobs[0].state == State::Removed);
        assert_eq!(book.jobs.len(), 2);
    }

    #[test]
    fn a_live_make_lease_survives_other_writers_and_rechecks_access() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let home = Scratch::new("phone-make-lease");
        let core = host(&home);
        let (entered, blocked) = std::sync::mpsc::channel();
        let (resume, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let reads = AtomicUsize::new(0);
        let _ = core.phone_starts.listings.before.set(Arc::new(move |_| {
            if reads.fetch_add(1, Ordering::SeqCst) == 1 {
                entered.send(()).unwrap();
                let _ = wait.lock().unwrap().recv();
            }
        }));
        let request = json!({"op":"make","id":uuid::Uuid::new_v4().to_string(),"path":core.home(),"name":"new"});
        let other = core.clone();
        let worker = std::thread::spawn(move || call(&other, 1, request));
        blocked.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_book_unlocked(&core);
        let owner = {
            let book = Book::open(&core).unwrap();
            assert!(book.jobs[0].state == State::Making);
            book.jobs[0].device.clone()
        };
        core.phone_removed(&owner);
        drop(resume);
        assert_eq!(worker.join().unwrap()["kind"], "refused");
        assert!(!home.join("new").exists());
    }

    #[test]
    fn blocked_inspection_times_out_without_saving_or_starting_on_release() {
        let home = Scratch::new("phone-timeout");
        let (core, agent, open) = local(&home);
        let (tx, rx) = std::sync::mpsc::channel();
        let (resume, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let _ = agent.reading.set(Box::new(move |_| {
            tx.send(()).unwrap();
            let _ = wait.lock().unwrap().recv();
        }));
        let other = core.clone();
        let worker = std::thread::spawn(move || pick(&other, "notes"));
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        let read = core
            .phone_starts
            .listings
            .active
            .lock()
            .unwrap()
            .values()
            .find_map(Weak::upgrade)
            .unwrap();
        let answer = call(&core, 1, open);
        let picked = worker.join().unwrap();
        drop(resume);
        let (result, _) = read
            .ready
            .wait_timeout_while(read.result.lock().unwrap(), Duration::from_secs(30), |v| {
                v.is_none()
            })
            .unwrap();
        assert!(result.is_some());
        assert_eq!(picked, error("noAnswer"));
        assert_eq!(answer, error("noAnswer"));
        assert!(rx.try_recv().is_err());
        assert!(Book::read(&core, false).unwrap().jobs.is_empty());
        assert!(!home.join("local.toml").exists());
    }

    #[test]
    fn a_dead_place_cannot_exhaust_another_phones_reads() {
        let home = Scratch::new("phone-dead");
        let (core, agent, _) = local(&home);
        let drive = Scratch::new("phone-drive");
        let place = dunce::canonicalize(&drive).unwrap();
        fs::create_dir(place.join("project")).unwrap();
        core.plugin_projects(vec![place.join("project").to_str().unwrap().into()])
            .unwrap();
        let (entered, blocked) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let dead = place.clone();
        let _ = agent.reading.set(Box::new(move |path| {
            if path.starts_with(&dead) {
                entered.send(()).unwrap();
                let _ = gate.lock().unwrap().recv();
            }
        }));
        let mut workers = Vec::new();
        for n in 0..READS_PER_PLACE {
            let name = n.to_string();
            fs::create_dir(place.join(&name)).unwrap();
            let request = json!({"op":"folder","path":place,"name":name});
            let host = core.clone();
            workers.push(std::thread::spawn(move || call(&host, 1, request)));
            blocked.recv_timeout(Duration::from_secs(30)).unwrap();
        }
        for worker in workers {
            assert_eq!(worker.join().unwrap(), error("noAnswer"));
        }
        let reads: Vec<_> = core
            .phone_starts
            .listings
            .active
            .lock()
            .unwrap()
            .values()
            .filter_map(Weak::upgrade)
            .collect();
        let full = list(&core, &place);
        let healthy = call(&core, 2, json!({"op":"folders","path":core.home()}));
        let choice = call(
            &core,
            2,
            json!({"op":"folder","path":core.home(),"name":"notes"}),
        );
        drop(release);
        for read in reads {
            let (result, _) = read
                .ready
                .wait_timeout_while(read.result.lock().unwrap(), Duration::from_secs(30), |r| {
                    r.is_none()
                })
                .unwrap();
            assert!(result.is_some());
        }
        assert_eq!(full, error("noAnswer"));
        assert!(healthy["folders"].is_array(), "{healthy}");
        assert_eq!(choice["state"], "folder");
    }

    #[test]
    fn saved_opens_release_the_servers_request_slots_before_launch() {
        use crate::{account_crypto::wire::Platform, caller::RelayDevice, served::Served};
        use std::sync::mpsc;

        struct Output(Vec<u8>, mpsc::Sender<Value>);
        impl io::Write for Output {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.0.extend_from_slice(data);
                while let Some(end) = self.0.iter().position(|b| *b == b'\n') {
                    let line: Vec<_> = self.0.drain(..=end).collect();
                    let value: Value = serde_json::from_slice(&line).unwrap();
                    if value["id"] == 1 {
                        let _ = self.1.send(value);
                    }
                }
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let home = Scratch::new("phone-slots");
        let (core, agent, open) = local(&home);
        let hub = crate::hub::Hub::new(Default::default());
        let served = Served::desktop(core.clone(), hub.clone());
        let send = |phone: u8, params: Value| {
            let (tx, rx) = mpsc::channel();
            let request = json!({"id":1,"method":"phone_project","params":params}).to_string();
            let client = served
                .client_of(
                    request.as_bytes(),
                    Box::new(Output(Vec::new(), tx)),
                    None,
                    Some(RelayDevice {
                        id: [phone; 16].into(),
                        platform: Some(Platform::Android),
                    }),
                )
                .unwrap();
            (client, rx)
        };
        let (entered, blocked) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let seen = Mutex::new(HashSet::new());
        let _ = agent.reading.set(Box::new(move |path| {
            if !seen.lock().unwrap().insert(path.to_owned()) {
                entered.send(()).unwrap();
                let _ = gate.lock().unwrap().recv();
            }
        }));
        let mut replies = Vec::new();
        for n in 0..crate::served::REQUESTS_PER_PLACE {
            let mut request = open.clone();
            let name = n.to_string();
            let folder = core.home().unwrap().join(&name);
            fs::create_dir(&folder).unwrap();
            request["name"] = json!(name);
            request["stamp"] = json!(stamp(&folder, &identity(&folder).unwrap()));
            request["id"] = json!(uuid::Uuid::new_v4().to_string());
            replies.push(send(1, request));
            blocked.recv_timeout(Duration::from_secs(30)).unwrap();
        }
        let (client, rx) = send(2, json!({"op":"folders","path":core.home()}));
        let answer = rx.recv_timeout(Duration::from_secs(30));
        drop(release);
        for (client, reply) in replies {
            reply.recv_timeout(Duration::from_secs(30)).unwrap();
            hub.leave(client);
        }
        hub.leave(client);
        let answer = answer.unwrap();
        assert!(answer["result"]["folders"].is_array(), "{answer}");
    }

    #[test]
    fn a_stalled_launch_does_not_hold_up_another_phone() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let home = Scratch::new("phone-stalled");
        let (core, agent, open) = local(&home);
        fs::create_dir(home.join("other")).unwrap();
        let mut other = open.clone();
        other["name"] = json!("other");
        other["id"] = json!(uuid::Uuid::new_v4().to_string());
        other["stamp"] = pick(&core, "other")["stamp"].clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let (resume, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let reads = AtomicUsize::new(0);
        let _ = agent.reading.set(Box::new(move |path| {
            if path.ends_with("notes") && reads.fetch_add(1, Ordering::SeqCst) == 1 {
                tx.send(()).unwrap();
                let _ = wait.lock().unwrap().recv();
            }
        }));
        let first = core.clone();
        let worker = std::thread::spawn(move || call(&first, 1, open));
        rx.recv_timeout(Duration::from_secs(30)).unwrap();
        let (done, answer) = std::sync::mpsc::channel();
        let second = std::thread::spawn(move || done.send(call(&core, 2, other)).unwrap());
        let job = answer.recv_timeout(Duration::from_secs(30));
        drop(resume);
        worker.join().unwrap();
        second.join().unwrap();
        let job = job.unwrap();
        assert_eq!(job["kind"], "startFailed", "{job}");
        assert!(crate::codex_install::codex_trusts(
            &home.join("local.toml"),
            &dunce::canonicalize(home.join("other")).unwrap()
        ));
    }

    #[test]
    fn opening_rechecks_the_stamp_and_shown_names_and_trusts_only_the_worktree() {
        let home = Scratch::new("phone-trust");
        let root = dunce::canonicalize(&home).unwrap();
        let core = Arc::new(Core::with_store(
            crate::hub::Hub::new(Default::default()),
            Some(root.clone()),
            adapter::Registry::for_test(vec![Arc::new(Local::default())]),
            true,
        ));
        core.serve_phone_projects();
        let folder = root.join("notes");
        fs::create_dir(&folder).unwrap();
        let mut old = request(&core, "codex");
        old["trust"] = json!(true);
        fs::rename(&folder, root.join("moved")).unwrap();
        assert_eq!(call(&core, 1, old.clone())["kind"], "gone");
        fs::create_dir(&folder).unwrap();
        assert_eq!(call(&core, 1, old)["kind"], "gone");
        let main = root.join("outside").join("main");
        let git = main.join(".git").join("worktrees").join("notes");
        fs::create_dir_all(&git).unwrap();
        fs::write(folder.join(".git"), format!("gitdir: {}", git.display())).unwrap();
        fs::write(git.join("commondir"), "../..").unwrap();
        fs::write(git.join("gitdir"), folder.join(".git").to_str().unwrap()).unwrap();
        fs::create_dir_all(folder.join(".codex")).unwrap();
        fs::write(folder.join(".codex").join("private"), "hidden").unwrap();
        let mut open = request(&core, "codex");
        assert_eq!(open["seen"], json!([".codex"]));
        assert_eq!(
            core.integrated_trust_status("codex", &folder, None)
                .unwrap()["target"],
            json!(main)
        );
        open["trust"] = json!(true);
        fs::write(folder.join("AGENTS.md"), "private").unwrap();
        let refusal = call(&core, 1, open.clone());
        assert_eq!(
            refusal,
            json!({"state":"error","kind":"trustRequired","has":[".codex","AGENTS.md"]})
        );
        assert!(!root.join("local.toml").exists());
        assert!(core.phone_folders().unwrap().is_empty());
        open["seen"] = refusal["has"].clone();
        let job = call(&core, 1, open.clone());
        assert_eq!(job["kind"], "startFailed", "{job}");
        assert_eq!(job["text"], "Hello");
        assert_eq!(call(&host(&home), 1, open), job);
        assert_eq!(pick(&core, "notes")["trusted"], json!(["codex"]));
        assert!(!crate::codex_install::codex_trusts(
            &root.join("local.toml"),
            &main
        ));
        assert!(host(&home).phone_folders().unwrap().is_empty());
    }
}
