//! What the working tree looks like right now.
//!
//! libgit2 rather than gix: its status and diff are boring and complete, which
//! is exactly what you want underneath a UI. Almost everything here is a plain
//! query against a path, with no state of its own, so the watcher can call it
//! again whenever the tree moves and the pane simply re-renders. The
//! worktrees are the exception: adding one and taking one away change what
//! is on disk, and they run git itself rather than libgit2.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use git2::{AttrCheckFlags, AttrValue, DiffFormat, DiffOptions, Repository, Status, StatusOptions};
use serde::{Deserialize, Serialize};

/// Above this a diff stops being something you read and starts being something
/// that makes the pane crawl. The viewer says so rather than rendering it.
const MAX_DIFF_LINES: usize = 4000;
const MAX_CONTENT_LINES: usize = 8000;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    /// M, A, D, R or C, matching what git itself calls them.
    pub status: String,
    pub add: u32,
    pub del: u32,
    pub binary: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    /// hunk, add, del or ctx.
    pub kind: String,
    pub text: String,
    pub old: Option<u32>,
    pub new: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub lines: Vec<DiffLine>,
    pub binary: bool,
    /// True when the diff was cut short at the line cap.
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileContent {
    pub lines: Vec<String>,
    pub binary: bool,
    pub truncated: bool,
}

pub(crate) fn open(path: &Path) -> Result<Repository, String> {
    let failed = |e: git2::Error| format!("not a git repository: {}", e.message());
    let repo = Repository::discover(path).map_err(failed)?;
    // Comparisons parse SHA-1 object names and read file-backed reflogs.
    if repo.object_format() != git2::ObjectFormat::Sha1 {
        return Err(
            "not a git repository: unsupported extension name extensions.objectformat".into(),
        );
    }
    match repo
        .config()
        .and_then(|config| config.open_level(git2::ConfigLevel::Local))
        .and_then(|local| local.get_string("extensions.refstorage"))
    {
        Ok(storage) if storage.eq_ignore_ascii_case("reftable") => {
            return Err(
                "not a git repository: unsupported extension name extensions.refstorage".into(),
            );
        }
        Err(error) if error.code() != git2::ErrorCode::NotFound => return Err(failed(error)),
        _ => {}
    }
    Ok(repo)
}

/// Letters chosen to match `git status --short`, and the order of the checks
/// matters: a file can be both staged and modified, and the more interesting
/// of the two is what the pane should show.
fn letter(status: Status) -> &'static str {
    if status.is_index_new() || status.is_wt_new() {
        "A"
    } else if status.is_index_deleted() || status.is_wt_deleted() {
        "D"
    } else if status.is_index_renamed() || status.is_wt_renamed() {
        "R"
    } else if status.is_conflicted() {
        "C"
    } else {
        "M"
    }
}

/// Whether a status entry names a directory rather than a file.
///
/// Git does not look inside a directory that holds a repository of its own,
/// a worktree under the project among them, so status reports the whole
/// directory as one path with a trailing slash. Nothing can be done with it:
/// a directory has no diff, and reading it as a file is an error.
fn is_directory(path: &str) -> bool {
    path.ends_with('/')
}

// A background read must never contend with a writer for index.lock.
pub(crate) fn read_status_options() -> StatusOptions {
    let mut options = StatusOptions::new();
    options.update_index(false);
    options
}

pub(crate) fn read_diff_options() -> DiffOptions {
    let mut options = DiffOptions::new();
    options.update_index(false);
    options
}

pub fn status(root: &Path) -> Result<Vec<ChangedFile>, String> {
    status_until(root, &|| false)
}

/// What `status_until` answers when `stop` said to stop.
pub const SUPERSEDED: &str = "superseded by a newer read";

/// The status, as `status` reads it, given up with `SUPERSEDED` once `stop`
/// says so: the untracked files are counted one by one, and a newer read of
/// the same tree makes the rest of the count worthless.
pub fn status_until(
    root: &Path,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<Vec<ChangedFile>, String> {
    Ok(read_until(root, stop, false)?.status)
}

/// A tree's status, and its listing when asked, from one walk of it.
pub struct TreeStatus {
    pub status: Vec<ChangedFile>,
    /// As `list_files` answers, when asked.
    pub files: Option<Vec<String>>,
}

/// The status as `status_until` reads it, and with `all` the listing as
/// `list_files` reads it, the untracked files found once for both.
pub fn read_until(
    root: &Path,
    stop: &(dyn Fn() -> bool + Sync),
    all: bool,
) -> Result<TreeStatus, String> {
    let repo = open(root)?;
    let changed: Vec<(String, Status)> = changed_entries(&repo)?
        .into_iter()
        .filter(|(path, _)| !is_directory(path))
        .collect();
    // A file renamed in the tree is named in the status by where it was,
    // so the listing is read on its own then.
    let renamed = changed.iter().any(|(_, status)| status.is_wt_renamed());
    let files = all
        .then(|| {
            if renamed {
                return list_files(root);
            }
            tracked_paths(&repo).map(|mut paths| {
                paths.extend(
                    changed
                        .iter()
                        .filter(|(_, status)| status.is_wt_new())
                        .map(|(path, _)| path.clone()),
                );
                paths.sort();
                paths.dedup();
                paths
            })
        })
        .transpose()?;
    let status = status_of(&repo, changed, stop)?;
    Ok(TreeStatus { status, files })
}

/// Every entry of the status that is not current, renames found, the files
/// of untracked folders listed one by one. Git is asked first without
/// looking into untracked folders, and their files come from the listings
/// kept of them. A file moved into one is a rename only git can find by
/// walking them, so with a file gone from the tree git walks them whole,
/// once for each set of files gone: the renames it found for them are kept
/// and applied again while the same files stay gone.
///
/// The kept renames can show a file otherwise than git would, never leave
/// one out: a file made later in an untracked folder with a gone file's
/// contents shows as a deletion and a new file where git would pair them,
/// and a kept rename whose new file is since rewritten past resemblance
/// still shows as a rename.
fn changed_entries(repo: &Repository) -> Result<Vec<(String, Status)>, String> {
    let shallow = entries(repo, false)?.0;
    let folders: Vec<&str> = shallow
        .iter()
        .filter(|(path, status)| *status == Status::WT_NEW && is_directory(path))
        .map(|(path, _)| path.as_str())
        .collect();
    if folders.is_empty() {
        return Ok(shallow);
    }
    let mut deleted: Vec<String> = shallow
        .iter()
        .filter(|(_, status)| status.is_wt_deleted())
        .map(|(path, _)| path.clone())
        .collect();
    deleted.sort();
    let workdir = repo.workdir().map(Path::to_path_buf);
    let walk = || -> Result<Vec<(String, Status)>, String> {
        let (all, mut renames) = entries(repo, true)?;
        // Only the renames of files gone, which the status that does not
        // look into untracked folders could not pair itself.
        renames.retain(|(from, _)| deleted.binary_search(from).is_ok());
        if let Some(workdir) = &workdir {
            if !deleted.is_empty() {
                crate::git_untracked::keep_renames(workdir, deleted.clone(), renames);
            }
        }
        Ok(all)
    };
    let renames = if deleted.is_empty() {
        Vec::new()
    } else {
        match workdir
            .as_deref()
            .and_then(|workdir| crate::git_untracked::kept_renames(workdir, &deleted))
        {
            Some(renames) => renames,
            None => return walk(),
        }
    };
    let Some(mut files) = crate::git_untracked::files_under(repo, &folders) else {
        return walk();
    };
    let mut all: Vec<(String, Status)> = shallow;
    for (from, to) in &renames {
        let Some(at) = files.iter().position(|file| file == to) else {
            return walk();
        };
        files.swap_remove(at);
        let Some(entry) = all.iter_mut().find(|(path, _)| path == from) else {
            return walk();
        };
        entry.1 = (entry.1 - Status::WT_DELETED) | Status::WT_RENAMED;
    }
    all.extend(files.into_iter().map(|path| (path, Status::WT_NEW)));
    Ok(all)
}

#[cfg(test)]
thread_local! {
    /// How many times this thread had git walk the untracked folders.
    static WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The entries of the status that are not current, renames found, git
/// looking into untracked folders when `recurse`; and the files renamed in
/// the tree, from where to where.
type Entries = (Vec<(String, Status)>, Vec<(String, String)>);

fn entries(repo: &Repository, recurse: bool) -> Result<Entries, String> {
    #[cfg(test)]
    if recurse {
        WALKS.with(|walks| walks.set(walks.get() + 1));
    }
    let mut options = read_status_options();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(recurse)
        .renames_head_to_index(true)
        .renames_index_to_workdir(true)
        .include_ignored(false);
    let statuses = repo
        .statuses(Some(&mut options))
        .map_err(|e| format!("could not read status: {}", e.message()))?;
    let mut all = Vec::new();
    let mut renames = Vec::new();
    for entry in statuses.iter() {
        if entry.status() == Status::CURRENT {
            continue;
        }
        let Ok(path) = entry.path() else { continue };
        if entry.status().is_wt_renamed() {
            let moved = entry.index_to_workdir().and_then(|delta| {
                let from = delta.old_file().path()?.to_str()?.to_string();
                let to = delta.new_file().path()?.to_str()?.to_string();
                Some((from, to))
            });
            renames.extend(moved);
        }
        all.push((path.to_string(), entry.status()));
    }
    Ok((all, renames))
}

/// The paths the index holds.
fn tracked_paths(repo: &Repository) -> Result<Vec<String>, String> {
    Ok(repo
        .index()
        .map_err(|e| format!("could not read the index: {}", e.message()))?
        .iter()
        .filter_map(|entry| String::from_utf8(entry.path).ok())
        .collect())
}

fn status_of(
    repo: &Repository,
    changed: Vec<(String, Status)>,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<Vec<ChangedFile>, String> {
    let counts = line_counts(
        repo,
        changed
            .iter()
            .filter(|(_, status)| *status != Status::WT_NEW)
            .map(|(path, _)| path.as_str()),
    );

    let untracked: Vec<&str> = changed
        .iter()
        .filter(|(_, status)| *status == Status::WT_NEW)
        .map(|(path, _)| path.as_str())
        .collect();
    let untracked: HashMap<String, (u32, u32, bool)> = untracked
        .iter()
        .map(|path| path.to_string())
        .zip(untracked_counts_all(repo, &untracked, stop).ok_or(SUPERSEDED)?)
        .collect();

    let mut files: Vec<ChangedFile> = changed
        .into_iter()
        .map(|(path, status)| {
            let (add, del, binary) = if status == Status::WT_NEW {
                untracked.get(&path).copied().unwrap_or_default()
            } else {
                counts.get(&path).copied().unwrap_or_default()
            };
            ChangedFile {
                path,
                status: letter(status).to_string(),
                add,
                del,
                binary,
            }
        })
        .collect();

    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// Additions, deletions and binary-ness per path, from one diff over all of
/// them at once. Diffing the tree once per changed file is quadratic in
/// practice, and an agent mid-refactor touches a lot of files.
fn line_counts<'a>(
    repo: &Repository,
    paths: impl Iterator<Item = &'a str>,
) -> HashMap<String, (u32, u32, bool)> {
    let mut options = read_diff_options();
    // include_untracked lists a new file; show_untracked_content is what makes
    // its lines appear. Without the second, a file the agent just created shows
    // up with an empty diff, which is the common case rather than an edge one.
    //
    // The paths are literal, so the walk looks each file up in them as a
    // sorted list and skips folders holding none of them. That keeps one
    // status read linear in the files a project holds, thousands of new ones
    // included.
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .show_untracked_content(true)
        .disable_pathspec_match(true);
    let mut any = false;
    for path in paths {
        any |= options.pathspec(path).is_ok();
    }

    let mut counts = HashMap::new();
    if !any {
        return counts;
    }

    let head = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
    let Ok(diff) = repo.diff_tree_to_workdir_with_index(head.as_ref(), Some(&mut options)) else {
        return counts;
    };

    let _ = diff.print(DiffFormat::Patch, |delta, _, line| {
        let Some(path) = delta.new_file().path().or(delta.old_file().path()) else {
            return true;
        };
        let entry: &mut (u32, u32, bool) = counts
            .entry(path.to_string_lossy().to_string())
            .or_default();
        if delta.flags().is_binary() {
            entry.2 = true;
        }
        match line.origin() {
            '+' => entry.0 += 1,
            '-' => entry.1 += 1,
            _ => {}
        }
        true
    });

    counts
}

/// How far into a file git looks for a NUL byte to call it binary.
const BINARY_PROBE: usize = 8000;

/// The size over which libgit2 calls a file binary without reading it.
const MAX_TEXT: u64 = 512 * 1024 * 1024;

/// Fewer untracked files than this are counted on the calling thread.
const COUNT_ALONE: usize = 64;

/// The counts of `untracked_counts` for each of `paths`, in order, or None
/// once `stop` says so. A folder of thousands of new files is counted across
/// threads, each with its own handle on the repository, since every file is
/// opened and read.
fn untracked_counts_all(
    repo: &Repository,
    paths: &[&str],
    stop: &(dyn Fn() -> bool + Sync),
) -> Option<Vec<(u32, u32, bool)>> {
    let count = |repo: &Repository, part: &[&str]| -> Option<Vec<(u32, u32, bool)>> {
        let rules = AttrRules::new(repo);
        part.iter()
            .map(|path| (!stop()).then(|| untracked_counts(repo, path, &rules)))
            .collect()
    };
    let workdir = repo.workdir().map(Path::to_path_buf);
    let threads = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .min(8);
    let Some(workdir) = workdir.filter(|_| paths.len() > COUNT_ALONE && threads > 1) else {
        return count(repo, paths);
    };
    let share = paths.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let parts: Vec<_> = paths
            .chunks(share)
            .map(|part| {
                let workdir = &workdir;
                scope.spawn(move || match Repository::open(workdir) {
                    Ok(own) => count(&own, part),
                    Err(_) => Some(vec![(0, 0, false); part.len()]),
                })
            })
            .collect();
        let mut all = Vec::with_capacity(paths.len());
        for part in parts {
            all.extend(part.join().expect("counting thread")?);
        }
        Some(all)
    })
}

/// The counts of the untracked files read before, by where the file is,
/// what it was probed for, and its modification time and size when read.
/// A status read runs whenever the tree moves, and a folder of thousands of
/// new files does not change between most of them.
///
/// A file rewritten within one tick of the filesystem's clock, to the same
/// size and a different number of lines, keeps its old count until it
/// changes again. A deleted file's count stays until the cache is full and
/// starts again empty, which on trees past `COUNTED_KEPT` new files happens
/// on every read and counts them all, as with no cache.
type Counted = HashMap<(PathBuf, bool), (std::time::SystemTime, u64, (u32, u32, bool))>;
static COUNTED: std::sync::Mutex<Option<Counted>> = std::sync::Mutex::new(None);

/// The most counts kept; past it the cache starts again empty.
const COUNTED_KEPT: usize = 100_000;

fn counted(full: &Path, probe: bool, meta: &std::fs::Metadata) -> Option<(u32, u32, bool)> {
    let modified = meta.modified().ok()?;
    let kept = COUNTED.lock().ok()?;
    let (when, size, counts) = kept.as_ref()?.get(&(full.to_path_buf(), probe))?;
    (*when == modified && *size == meta.len()).then_some(*counts)
}

fn keep_count(full: &Path, probe: bool, meta: &std::fs::Metadata, counts: (u32, u32, bool)) {
    let Ok(modified) = meta.modified() else {
        return;
    };
    let Ok(mut kept) = COUNTED.lock() else { return };
    let kept = kept.get_or_insert_with(HashMap::new);
    if kept.len() >= COUNTED_KEPT {
        kept.clear();
    }
    kept.insert((full.to_path_buf(), probe), (modified, meta.len(), counts));
}

/// What the `diff` attribute of a path depends on besides the path: the
/// `.gitattributes` of each folder above it, read from the index where the
/// tree has none, the repository's `info/attributes` and the global
/// attributes file. Each folder's stamp is worked out once per count.
struct AttrRules {
    workdir: Option<PathBuf>,
    index: Option<git2::Index>,
    shared: u64,
    folders: std::cell::RefCell<HashMap<PathBuf, u64>>,
}

impl AttrRules {
    fn new(repo: &Repository) -> Self {
        let modified = |path: &Path| {
            std::fs::metadata(path)
                .and_then(|meta| meta.modified())
                .ok()
        };
        let global = repo
            .config()
            .ok()
            .and_then(|config| config.get_path("core.attributesFile").ok())
            .or_else(|| {
                let config = std::env::var_os("XDG_CONFIG_HOME")
                    .filter(|dir| !dir.is_empty())
                    .map(PathBuf::from)
                    .or_else(|| crate::api::home_directory().map(|home| home.join(".config")))?;
                Some(config.join("git").join("attributes"))
            });
        let info = repo.commondir().join("info").join("attributes");
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (
            modified(&info),
            global.as_deref().and_then(modified),
            &global,
        )
            .hash(&mut hasher);
        Self {
            workdir: repo.workdir().map(Path::to_path_buf),
            index: repo.index().ok(),
            shared: hasher.finish(),
            folders: std::cell::RefCell::new(HashMap::new()),
        }
    }

    fn stamp(&self, path: &str) -> u64 {
        self.folder(Path::new(path).parent().unwrap_or(Path::new("")))
    }

    fn folder(&self, folder: &Path) -> u64 {
        if let Some(&known) = self.folders.borrow().get(folder) {
            return known;
        }
        let above = match folder.parent() {
            Some(parent) => self.folder(parent),
            None => self.shared,
        };
        let file = folder.join(".gitattributes");
        let on_disk = self
            .workdir
            .as_ref()
            .and_then(|dir| std::fs::metadata(dir.join(&file)).ok())
            .and_then(|meta| meta.modified().ok());
        let in_index = on_disk
            .is_none()
            .then(|| {
                self.index
                    .as_ref()?
                    .get_path(&file, 0)
                    .map(|entry| entry.id)
            })
            .flatten();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (above, on_disk, in_index).hash(&mut hasher);
        let stamp = hasher.finish();
        self.folders
            .borrow_mut()
            .insert(folder.to_path_buf(), stamp);
        stamp
    }
}

/// What the `diff` attribute said of each untracked file, by its path and
/// the stamp of the rules it was read under: None when it makes the file
/// binary, else whether the file is probed. Asking git is most of the cost
/// of counting a folder of thousands of files that did not change.
type Said = HashMap<PathBuf, (u64, Option<bool>)>;
static SAID: std::sync::Mutex<Option<Said>> = std::sync::Mutex::new(None);

fn said(path: &Path, stamp: u64) -> Option<Option<bool>> {
    let kept = SAID.lock().ok()?;
    let (when, probe) = kept.as_ref()?.get(path)?;
    (*when == stamp).then_some(*probe)
}

fn keep_said(path: &Path, stamp: u64, probe: Option<bool>) {
    let Ok(mut kept) = SAID.lock() else { return };
    let kept = kept.get_or_insert_with(HashMap::new);
    if kept.len() >= COUNTED_KEPT {
        kept.clear();
    }
    kept.insert(path.to_path_buf(), (stamp, probe));
}

/// Lines and binary-ness of a file git does not track, all of which is added
/// lines, counted the way git counts them. Only the start of a binary file is
/// read: a project can hold thousands of untracked screenshots, and status
/// runs whenever the tree moves.
fn untracked_counts(repo: &Repository, path: &str, rules: &AttrRules) -> (u32, u32, bool) {
    let Some(full) = repo.workdir().map(|dir| dir.join(path)) else {
        return (0, 0, false);
    };
    // The `diff` attribute unset makes a file binary and set makes it text,
    // without a look inside. A diff driver named there is probed like no
    // attribute at all: its own `binary` setting is not read.
    let stamp = rules.stamp(path);
    let probe = said(&full, stamp).unwrap_or_else(|| {
        let probe = match repo
            .get_attr(Path::new(path), "diff", AttrCheckFlags::FILE_THEN_INDEX)
            .map(AttrValue::from_string)
        {
            Ok(AttrValue::False) => None,
            Ok(AttrValue::True) => Some(false),
            _ => Some(true),
        };
        keep_said(&full, stamp, probe);
        probe
    });
    let Some(probe) = probe else {
        return (0, 0, true);
    };
    let Ok(meta) = std::fs::symlink_metadata(&full) else {
        return (0, 0, false);
    };
    if meta.file_type().is_symlink() {
        return (1, 0, false);
    }
    if probe && meta.len() > MAX_TEXT {
        return (0, 0, true);
    }
    if let Some(counts) = counted(&full, probe, &meta) {
        return counts;
    }
    let counts = match std::fs::File::open(&full).map(|file| added_lines(file, probe)) {
        Ok(Some(lines)) => (lines, 0, false),
        Ok(None) => (0, 0, true),
        Err(_) => return (0, 0, false),
    };
    keep_count(&full, probe, &meta, counts);
    counts
}

/// The lines in what `reader` holds, or None when `probe` asks and it is
/// binary: a NUL byte in its first `BINARY_PROBE` bytes, after which nothing
/// more is read.
fn added_lines(mut reader: impl Read, probe: bool) -> Option<u32> {
    let mut buffer = vec![0u8; 64 * 1024];
    let mut seen = 0usize;
    let mut lines = 0u32;
    let mut last = b'\n';
    loop {
        let limit = if seen < BINARY_PROBE {
            BINARY_PROBE - seen
        } else {
            buffer.len()
        };
        let read = match reader.read(&mut buffer[..limit]) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let chunk = &buffer[..read];
        if probe && seen < BINARY_PROBE && chunk.contains(&0) {
            return None;
        }
        seen += read;
        lines = lines.saturating_add(chunk.iter().filter(|&&byte| byte == b'\n').count() as u32);
        last = chunk[read - 1];
    }
    if last != b'\n' {
        lines = lines.saturating_add(1);
    }
    Some(lines)
}

/// The file's uncommitted changes, against the last commit. [`range_diff`]
/// shows those in a commit or a range of them.
pub fn diff(root: &Path, file: &str) -> Result<FileDiff, String> {
    let repo = open(root)?;

    let mut options = read_diff_options();
    options
        .pathspec(file)
        .map_err(|e| e.to_string())?
        .disable_pathspec_match(true)
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .show_untracked_content(true)
        .context_lines(3);

    let head = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
    let diff = repo
        .diff_tree_to_workdir_with_index(head.as_ref(), Some(&mut options))
        .map_err(|e| format!("could not diff {file}: {}", e.message()))?;

    Ok(patch_lines(&diff))
}

/// A diff's lines as the viewer shows them, cut at [`MAX_DIFF_LINES`].
fn patch_lines(diff: &git2::Diff) -> FileDiff {
    let mut lines = Vec::new();
    let mut binary = false;
    let mut truncated = false;

    let _ = diff.print(DiffFormat::Patch, |delta, hunk, line| {
        if delta.flags().is_binary() {
            binary = true;
            return true;
        }
        if lines.len() >= MAX_DIFF_LINES {
            truncated = true;
            return false;
        }

        // The file header lines carry no hunk and are noise in a pane that
        // already names the file.
        let kind = match line.origin() {
            '+' => "add",
            '-' => "del",
            ' ' => "ctx",
            'H' => "hunk",
            _ => return true,
        };
        if kind == "hunk" && hunk.is_none() {
            return true;
        }

        lines.push(DiffLine {
            kind: kind.to_string(),
            text: String::from_utf8_lossy(line.content())
                .trim_end_matches('\n')
                .to_string(),
            old: line.old_lineno(),
            new: line.new_lineno(),
        });
        true
    });

    FileDiff {
        lines,
        binary,
        truncated,
    }
}

/// Changes the diff view shows in place of the working tree's: those since
/// the head left a branch, from their merge base to the working tree and
/// index, as `git diff <merge base>` reads them, one commit's own,
/// against its first parent, or against nothing for a commit with none,
/// or those between two commits, as `git diff from..to` reads them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Range {
    Base { branch: String },
    Commit { sha: String },
    Between { from: String, to: String },
}

impl Range {
    /// The range a revision an agent names stands for: `from..to` between
    /// two commits, an end left out being the head, as git reads it, and
    /// anything else one commit.
    pub fn of_rev(rev: &str) -> Result<Range, String> {
        let Some((from, to)) = rev.split_once("..") else {
            return Ok(Range::Commit {
                sha: rev.to_string(),
            });
        };
        if to.starts_with('.') {
            return Err(format!("{rev} is a range of three dots; name it with two"));
        }
        let end = |side: &str| if side.is_empty() { "HEAD" } else { side }.to_string();
        Ok(Range::Between {
            from: end(from),
            to: end(to),
        })
    }
}

/// The commit a branch's changes are counted from: its upstream where that
/// has commits the local branch lacks, as Codex's own review picks it.
fn base_commit<'r>(repo: &'r Repository, branch: &str) -> Result<git2::Commit<'r>, String> {
    let commit = |spec: &str| {
        repo.revparse_single(spec)
            .and_then(|object| object.peel_to_commit())
            .map_err(|_| format!("{spec} is not a commit here"))
    };
    let local = commit(&format!("refs/heads/{branch}")).or_else(|_| commit(branch))?;
    let upstream = repo
        .find_branch(branch, git2::BranchType::Local)
        .and_then(|local| local.upstream())
        .and_then(|upstream| upstream.get().peel_to_commit())
        .ok();
    Ok(match upstream {
        Some(upstream)
            if repo
                .graph_ahead_behind(local.id(), upstream.id())
                .is_ok_and(|(_, behind)| behind > 0) =>
        {
            upstream
        }
        _ => local,
    })
}

/// The trees a range's changes run between: from none where the commit
/// has no parent, and to the working tree and index, as `git diff <sha>`
/// reads them, where the new side is none.
fn range_trees<'r>(
    repo: &'r Repository,
    range: &Range,
) -> Result<(Option<git2::Tree<'r>>, Option<git2::Tree<'r>>), String> {
    let tree = |commit: &git2::Commit<'r>| commit.tree().map_err(|e| e.message().to_string());
    match range {
        Range::Base { branch } => {
            let head = repo
                .head()
                .and_then(|head| head.peel_to_commit())
                .map_err(|_| "there are no commits yet".to_string())?;
            let base = base_commit(repo, branch)?;
            let fork = repo
                .merge_base(base.id(), head.id())
                .map_err(|_| format!("{branch} shares no history with the head"))?;
            let fork = repo
                .find_commit(fork)
                .map_err(|e| e.message().to_string())?;
            Ok((Some(tree(&fork)?), None))
        }
        Range::Between { from, to } => {
            let commit = |spec: &str| {
                repo.revparse_single(spec)
                    .and_then(|object| object.peel_to_commit())
                    .map_err(|_| format!("{spec} is not a commit here"))
            };
            Ok((Some(tree(&commit(from)?)?), Some(tree(&commit(to)?)?)))
        }
        Range::Commit { sha } => {
            let commit = repo
                .revparse_single(sha)
                .and_then(|object| object.peel_to_commit())
                .map_err(|_| format!("{sha} is not a commit here"))?;
            let parent = match commit.parent(0) {
                Ok(parent) => Some(tree(&parent)?),
                Err(_) => None,
            };
            Ok((parent, Some(tree(&commit)?)))
        }
    }
}

/// The diff of a range, with renames found, of `paths` alone where any are
/// named. Untracked files are left out, as `git diff <sha>` leaves them.
fn range_diff_of<'r>(
    repo: &'r Repository,
    range: &Range,
    paths: &[&str],
) -> Result<git2::Diff<'r>, String> {
    let (old, new) = range_trees(repo, range)?;
    let mut options = read_diff_options();
    options.context_lines(3).disable_pathspec_match(true);
    for path in paths {
        options
            .pathspec(inside_worktree(path)?)
            .map_err(|e| e.to_string())?;
    }
    let mut diff = match new {
        Some(new) => repo.diff_tree_to_tree(old.as_ref(), Some(&new), Some(&mut options)),
        None => repo.diff_tree_to_workdir_with_index(old.as_ref(), Some(&mut options)),
    }
    .map_err(|e| format!("could not diff: {}", e.message()))?;
    let mut similar = git2::DiffFindOptions::new();
    similar.renames(true).copies(false);
    diff.find_similar(Some(&mut similar))
        .map_err(|e| format!("could not find renames: {}", e.message()))?;
    Ok(diff)
}

/// The files a range changes, as [`status`] lists the working tree's, by
/// path.
pub fn range_status(root: &Path, range: &Range) -> Result<Vec<ChangedFile>, String> {
    let repo = open(root)?;
    let diff = range_diff_of(&repo, range, &[])?;
    let mut files = Vec::new();
    for (index, delta) in diff.deltas().enumerate() {
        let file = match delta.status() {
            git2::Delta::Deleted => delta.old_file(),
            _ => delta.new_file(),
        };
        let Some(path) = file.path().and_then(Path::to_str).map(str::to_string) else {
            continue;
        };
        let status = match delta.status() {
            git2::Delta::Added => "A",
            git2::Delta::Deleted => "D",
            git2::Delta::Renamed => "R",
            git2::Delta::Copied => "C",
            _ => "M",
        };
        let patch = git2::Patch::from_diff(&diff, index).ok().flatten();
        let binary = patch.is_none() || delta.flags().is_binary();
        let (add, del) = patch
            .filter(|_| !binary)
            .and_then(|patch| patch.line_stats().ok())
            .map_or((0, 0), |(_, add, del)| (add as u32, del as u32));
        files.push(ChangedFile {
            path,
            status: status.to_string(),
            add,
            del,
            binary,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// How a range changes `file`, as [`diff`] shows the working tree's.
pub fn range_diff(root: &Path, range: &Range, file: &str) -> Result<FileDiff, String> {
    let repo = open(root)?;
    inside_worktree(file)?;
    // A renamed file is diffed against the path it had, which only the
    // whole range's diff knows.
    let renamed = range_diff_of(&repo, range, &[])?
        .deltas()
        .find(|delta| {
            delta.status() == git2::Delta::Renamed
                && delta.new_file().path().and_then(Path::to_str) == Some(file)
        })
        .and_then(|delta| {
            delta
                .old_file()
                .path()
                .and_then(Path::to_str)
                .map(str::to_string)
        });
    let paths: Vec<&str> = std::iter::once(file).chain(renamed.as_deref()).collect();
    let diff = range_diff_of(&repo, range, &paths)?;
    Ok(patch_lines(&diff))
}

/// The working tree of the repository `path` lies in: the checkout or the
/// worktree, not the main repository it shares objects with. None when it
/// is in none, or in a bare one.
pub fn repository_of(path: &Path) -> Option<PathBuf> {
    let start = if path.is_file() { path.parent()? } else { path };
    let repo = Repository::discover(start).ok()?;
    Some(repo.workdir()?.components().collect())
}

/// Whether git ignores the file, relative to `root`, as the file listing
/// does: untracked and matched by an ignore rule.
pub fn ignored(root: &Path, file: &str) -> bool {
    let Ok(repo) = open(root) else {
        return false;
    };
    repo.status_file(Path::new(file))
        .map(|status| status.is_ignored())
        .unwrap_or(false)
}

/// The checkouts of the project `cwd` is in, resolved: its main checkout
/// and the worktrees the workbench made for it. Empty outside a
/// repository.
pub fn project_checkouts(cwd: &Path) -> Vec<PathBuf> {
    let Ok(repo) = Repository::discover(cwd) else {
        return Vec::new();
    };
    let Some(main) = Repository::open(repo.commondir())
        .ok()
        .and_then(|main| main.workdir().map(canonical))
    else {
        return Vec::new();
    };
    let mut checkouts = worktree_paths(&main).unwrap_or_default();
    checkouts.insert(0, main);
    checkouts
}

/// A path inside the worktree, and nothing else: the frontend only ever asks
/// for paths git listed, but the core is the one that has to make that true.
pub(crate) fn inside_worktree(file: &str) -> Result<&Path, String> {
    use std::path::Component;

    let path = Path::new(file);
    let escapes = path
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir));
    if file.is_empty() || escapes {
        return Err(format!("{file} is not a path inside the working tree"));
    }
    Ok(path)
}

pub fn content(root: &Path, file: &str) -> Result<FileContent, String> {
    let repo = open(root)?;
    let workdir = repo
        .workdir()
        .ok_or("a bare repository has no working tree")?;
    let path = workdir.join(inside_worktree(file)?);

    let bytes = std::fs::read(&path).map_err(|e| format!("could not read {file}: {e}"))?;

    // The same rule git uses: a NUL byte in the first few kilobytes means this
    // is not text, and rendering it would fill the pane with noise.
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return Ok(FileContent {
            lines: Vec::new(),
            binary: true,
            truncated: false,
        });
    }

    let text = String::from_utf8_lossy(&bytes);
    let all: Vec<&str> = text.lines().collect();
    let truncated = all.len() > MAX_CONTENT_LINES;

    Ok(FileContent {
        lines: all
            .into_iter()
            .take(MAX_CONTENT_LINES)
            .map(str::to_string)
            .collect(),
        binary: false,
        truncated,
    })
}

/// Everything in the working tree that git would track, plus what it does not
/// yet, honouring .gitignore. A second data source, not a filter over status.
pub fn list_files(root: &Path) -> Result<Vec<String>, String> {
    let repo = open(root)?;

    let mut paths = tracked_paths(&repo)?;

    let mut options = read_status_options();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false);

    if let Ok(statuses) = repo.statuses(Some(&mut options)) {
        for entry in statuses.iter() {
            if entry.status().is_wt_new() {
                if let Ok(path) = entry.path() {
                    if !is_directory(path) {
                        paths.push(path.to_string());
                    }
                }
            }
        }
    }

    paths.sort();
    paths.dedup();
    Ok(paths)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrepHit {
    pub path: String,
    /// One-based, as editors count.
    pub line: u32,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrepResult {
    pub hits: Vec<GrepHit>,
    /// True when there were more than the cap and the rest were dropped.
    pub truncated: bool,
}

/// Hits beyond this many are cut: a query like `e` matches most lines of a
/// repository, and a list that long says nothing a shorter one does not.
pub const GREP_CAP: usize = 500;

/// Lines matching a query, through `git grep`: fixed string, case-folded,
/// text files only, tracked and untracked alike, so what is searched is what
/// the tree lists. `paths` narrows it to those files, which is how a search
/// follows the changed-files scope. An empty query is no search.
pub fn grep(root: &Path, query: &str, paths: Option<&[String]>) -> Result<GrepResult, String> {
    if query.trim().is_empty() {
        return Ok(GrepResult {
            hits: Vec::new(),
            truncated: false,
        });
    }
    if let Some(paths) = paths {
        if paths.is_empty() {
            return Ok(GrepResult {
                hits: Vec::new(),
                truncated: false,
            });
        }
    }

    let workdir = workdir(root)?;
    let mut command = command(&workdir);
    command.args([
        "grep",
        "-n",
        "-I",
        "-i",
        "-F",
        "--no-color",
        "--untracked",
        "-e",
        query,
    ]);
    if let Some(paths) = paths {
        // Files by name, so a `[id]` folder is not read as a pattern.
        command.env("GIT_LITERAL_PATHSPECS", "1");
        command.arg("--");
        command.args(paths);
    }
    let output = command
        .output()
        .map_err(|e| format!("could not run git grep: {e}"))?;
    // 1 is git's "nothing matched"; anything above is an error worth reading.
    if !output.status.success() && output.status.code() != Some(1) {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            "git grep failed".to_string()
        } else {
            message
        });
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut hits = Vec::new();
    let mut truncated = false;
    for line in text.lines() {
        if hits.len() >= GREP_CAP {
            truncated = true;
            break;
        }
        // path:line:text, and a path may itself hold no colon that matters:
        // the line number is the first field that parses.
        let Some((path, rest)) = line.split_once(':') else {
            continue;
        };
        let Some((number, matched)) = rest.split_once(':') else {
            continue;
        };
        let Ok(number) = number.parse::<u32>() else {
            continue;
        };
        hits.push(GrepHit {
            path: path.to_string(),
            line: number,
            text: matched.to_string(),
        });
    }
    Ok(GrepResult { hits, truncated })
}

/// The worktree root, which is what the watcher should watch and what paths
/// are relative to.
pub fn workdir(root: &Path) -> Result<PathBuf, String> {
    let repo = open(root)?;
    repo.workdir()
        .map(Path::to_path_buf)
        .ok_or_else(|| "a bare repository has no working tree".to_string())
}

/// Where a project keeps the worktrees the workbench makes for it.
pub const WORKTREES: &str = ".claude/worktrees";

/// The branch a worktree the workbench made in the project was made on,
/// which is its directory's name, or None for a folder that is not one of
/// those worktrees.
pub fn made_branch(project: &Path, cwd: &Path) -> Option<String> {
    let under = dunce::canonicalize(project.join(WORKTREES)).ok()?;
    let cwd = dunce::canonicalize(cwd).ok()?;
    let name = cwd.strip_prefix(&under).ok()?;
    let mut parts = name.components();
    let only = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let name = only.as_os_str().to_str()?;
    plain_worktree_name(name).then(|| name.to_string())
}

/// A worktree's name, which is also a branch's and a directory's: letters,
/// digits, dashes and underscores, and never one of git's own options.
fn plain_worktree_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 60
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Variables that name a repository, a work tree, an index, objects or the
/// refs to look under. A process started by `git rebase --exec`, a hook or
/// `git bisect run` inherits them, and git would follow them away from the
/// directory it is asked to work in. `GIT_CONFIG_PARAMETERS` is here because
/// only `git -c` sets it, and it can carry `core.worktree`. The user's own
/// config variables (`GIT_CONFIG_COUNT` with its keys and values, the global
/// and system files) and identity variables are not: those are settings, not
/// a pointer at a repository.
pub(crate) const REPOSITORY_VARIABLES: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_QUARANTINE_PATH",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// Every git the core starts is built here: run in `dir`, with the variables
/// that name a repository cleared so the repository is the one `dir` is in,
/// and with the ext transport off, since it runs whatever a URL names.
pub(crate) fn command(dir: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("git");
    for name in REPOSITORY_VARIABLES {
        command.env_remove(name);
    }
    command
        .args(["-c", "protocol.ext.allow=never"])
        .current_dir(dir);
    command
}

/// Git as [`command`] builds it, reading every object as its own id names
/// it. What else may say what a commit or a file is, and any session can
/// write, is passed over: the replacements under `refs/replace`, the
/// parents `info/grafts` gives and the commit-graph file.
fn as_named(dir: &Path) -> std::process::Command {
    let mut command = command(dir);
    command.env("GIT_GRAFT_FILE", "/dev/null").args([
        "--no-replace-objects",
        "-c",
        "core.commitGraph=false",
        "-c",
        "advice.graftFileDeprecated=false",
    ]);
    command
}

/// Runs git as a program, with what the caller passes as arguments alone
/// and never as a line for a shell.
pub(crate) fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    printed(command(dir).args(args))
}

/// What a git command printed, or the last line it said why it failed on.
fn printed(command: &mut std::process::Command) -> Result<String, String> {
    let output = command.output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "git is not installed".to_string(),
        _ => format!("could not run git: {e}"),
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(stderr
            .lines()
            .last()
            .unwrap_or("git failed")
            .trim()
            .to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// How the files of the folder stand against its last commit, as
/// `git diff --stat` puts it, with the files git does not track yet named
/// after it, at most [`DIFF_STAT_UNTRACKED`] of them. None where git
/// cannot say, as in a folder with no commit.
pub fn diff_stat(dir: &Path) -> Option<String> {
    let stat = run(
        dir,
        &[
            "-c",
            "diff.autoRefreshIndex=false",
            "diff",
            "--stat",
            "HEAD",
        ],
    )
    .ok()?;
    let untracked = run(dir, &["ls-files", "--others", "--exclude-standard"]).ok()?;
    let untracked: Vec<&str> = untracked.lines().collect();
    let mut said = stat;
    if !untracked.is_empty() {
        if !said.is_empty() {
            said.push('\n');
        }
        said.push_str(&format!("{} untracked:", untracked.len()));
        for name in untracked.iter().take(DIFF_STAT_UNTRACKED) {
            said.push_str(&format!(" {name}"));
        }
        if untracked.len() > DIFF_STAT_UNTRACKED {
            said.push_str(" …");
        }
    }
    Some(said)
}

/// The most untracked files [`diff_stat`] names.
pub const DIFF_STAT_UNTRACKED: usize = 20;

/// The commit the folder's branch is on, none before its first commit.
pub fn head(dir: &Path) -> Option<String> {
    run(dir, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
        .ok()
        .filter(|hash| !hash.is_empty())
}

/// A key with no value is a checkout that existed but could not be read.
pub(crate) type Checkouts = HashMap<PathBuf, Option<Checkout>>;

/// Commit ids of local branches, by shared Git directory.
pub(crate) type BranchTips = HashMap<PathBuf, Vec<String>>;

fn local_tips(repo: &Repository, until: Option<Instant>) -> Vec<String> {
    let mut tips = Vec::new();
    if let Ok(branches) = repo.branches(Some(git2::BranchType::Local)) {
        for branch in branches {
            if until.is_some_and(|end| Instant::now() >= end) {
                break;
            }
            if let Some(id) = branch.ok().and_then(|(branch, _)| branch.get().target()) {
                tips.push(id.to_string());
            }
        }
    }
    tips
}

/// Local branches in the run's repositories and the heads of its
/// folders, including detached heads. Unreadable tips get no waiver.
pub(crate) fn waiver_tips<'a>(
    folders: impl Iterator<Item = &'a Path>,
    repositories: impl Iterator<Item = &'a Path>,
) -> BranchTips {
    let mut tips = BranchTips::new();
    for folder in folders {
        let Ok(repo) = open(folder) else { continue };
        let common = canonical(repo.commondir());
        if common.to_str().is_none() {
            continue;
        }
        let local = tips
            .entry(common)
            .or_insert_with(|| local_tips(&repo, None));
        if let Some(head) = repo.head().ok().and_then(|head| head.target()) {
            local.push(head.to_string());
        }
    }
    // A member's worktree can be gone while its repository remains.
    for common in repositories {
        if !tips.contains_key(common) {
            if let Ok(repo) = Repository::open(common) {
                tips.insert(common.to_path_buf(), local_tips(&repo, None));
            }
        }
    }
    tips
}

/// Inventory first, so that a slow working tree cannot cost the other
/// checkouts their starting commits. Only results received before this
/// returns can go into the run, even if a filesystem call stalls.
pub(crate) fn starting_checkouts<'a>(
    projects: impl Iterator<Item = &'a Path>,
) -> (Checkouts, BranchTips) {
    use std::sync::{mpsc, Arc, Mutex};
    let until = Instant::now() + Duration::from_millis(1700);
    let mut starts = Checkouts::new();
    let mut roots = Vec::new();
    let mut tips = BranchTips::new();
    let mut linked = Vec::new();
    for dir in projects {
        if Instant::now() >= until {
            break;
        }
        let Ok(repo) = open(dir) else { continue };
        if let Some(root) = repo.workdir() {
            roots.push(canonical(root));
        }
        let common = canonical(repo.commondir());
        if common.to_str().is_none() || tips.contains_key(&common) {
            continue;
        }
        tips.insert(common, local_tips(&repo, Some(until)));
        if let Ok(main) = Repository::open(repo.commondir()) {
            roots.extend(main.workdir().map(canonical));
        }
        if let Ok(names) = repo.worktrees() {
            for name in names.iter().flatten() {
                if Instant::now() >= until {
                    break;
                }
                if let Ok(tree) = repo.find_worktree(name) {
                    linked.push(canonical(tree.path()));
                }
            }
        }
    }
    let mut jobs = Vec::new();
    for root in roots.into_iter().chain(linked) {
        if root.to_str().is_none() || starts.contains_key(&root) {
            continue;
        }
        jobs.push(root.clone());
        starts.insert(root, None);
    }
    let workers = jobs.len().min(4);
    let jobs = Arc::new(Mutex::new(jobs.into_iter()));
    let (send, receive) = mpsc::channel();
    for _ in 0..workers {
        let jobs = jobs.clone();
        let send = send.clone();
        std::thread::spawn(move || {
            let mut pending = Vec::new();
            while Instant::now() < until {
                let Some(dir) = jobs.lock().unwrap().next() else {
                    break;
                };
                let limit = Instant::now() + Duration::from_millis(350);
                let Some(start) = Checkout::read(&dir, None) else {
                    continue;
                };
                if send.send((dir.clone(), Some(start.clone()))).is_err() {
                    return;
                }
                if start.index.is_some() && Instant::now() < limit {
                    pending.push((dir, start, limit.saturating_duration_since(Instant::now())));
                }
            }
            for (dir, mut start, budget) in pending {
                if Instant::now() >= until {
                    break;
                }
                let limit = until.min(Instant::now() + budget);
                start.tree = working_files(&dir, limit);
                if Instant::now() < limit
                    && start.tree.is_some()
                    && send.send((dir, Some(start))).is_err()
                {
                    break;
                }
            }
        });
    }
    drop(send);
    while let Ok((dir, start)) =
        receive.recv_timeout(until.saturating_duration_since(Instant::now()))
    {
        starts.insert(dir, start);
    }
    (starts, tips)
}

/// The checkout Chord saw before any session of a run could write.
/// The index matters even when an unstaged edit hides a staged change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Checkout {
    pub head: String,
    pub committed: String,
    branch: String,
    pub index: Option<String>,
    pub tree: Option<String>,
}

impl Checkout {
    pub fn read(dir: &Path, tree: Option<&str>) -> Option<Self> {
        let repo = open(dir).ok()?;
        let root = repo.workdir()?;
        if tree.is_none() && canonical(root) != dir {
            return None;
        }
        let reference = repo.head().ok()?;
        let commit = reference.peel_to_commit().ok()?;
        let index = (|| {
            if tree.is_none() {
                repo.odb().ok()?.add_new_mempack_backend(1000).ok()?;
            }
            repo.index()
                .ok()?
                .write_tree_to(&repo)
                .ok()
                .map(|id| id.to_string())
        })()
        .or_else(|| index_tree(root, &repo));
        Some(Self {
            head: commit.id().to_string(),
            committed: commit.tree_id().to_string(),
            branch: reference.name().ok()?.to_string(),
            index,
            tree: tree.map(str::to_string),
        })
    }

    pub fn had_edits(&self) -> bool {
        self.index
            .iter()
            .chain(&self.tree)
            .any(|tree| tree != &self.committed)
    }

    /// The starting commit can narrow the change only on its own branch,
    /// while still in its history and ahead of the usual base.
    pub fn continues(&self, dir: &Path, before: &Self, base: Option<&str>) -> bool {
        let start = before.head.as_str();
        base != Some(start)
            && self.branch == before.branch
            && (self.head == start || merge_base(dir, &self.head, start).as_deref() == Some(start))
            && base.is_none_or(|id| merge_base(dir, id, start).as_deref() == Some(id))
    }
}

/// Keep untracked contents out of the object store. No project hooks
/// or clean filters run in checkouts that may never join the run.
fn working_files(dir: &Path, until: Instant) -> Option<String> {
    let repo = Repository::open(dir).ok()?;
    repo.odb().ok()?.add_new_mempack_backend(1000).ok()?;
    let mut files = repo.index().ok()?;
    // Skip every path on the first pass. Check the combined size
    // before adding any blobs, then enforce the limit again on read.
    for skip in [true, false] {
        let mut any = false;
        let mut left = 64_u64 * 1024 * 1024;
        let mut budget = |path: &Path, _: &[u8]| {
            if Instant::now() >= until {
                return -1;
            }
            any = true;
            let bytes = match dir.join(path).symlink_metadata() {
                Ok(meta) if meta.is_file() || meta.is_symlink() => meta.len(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
                _ => return -1,
            };
            let Some(rest) = left.checked_sub(bytes) else {
                return -1;
            };
            left = rest;
            i32::from(skip)
        };
        if files
            .add_all(["*"], git2::IndexAddOption::DEFAULT, Some(&mut budget))
            .is_err()
        {
            return None;
        }
        if !any {
            break;
        }
    }
    files.write_tree_to(&repo).ok().map(|id| id.to_string())
}

/// Git understands split and sparse indexes that libgit2 cannot open.
/// Give it private copies of both the index and the writable object store.
fn index_tree(dir: &Path, repo: &Repository) -> Option<String> {
    let scratch = tempfile::tempdir().ok()?;
    let index = scratch.path().join("index");
    copy_index(&repo.path().join("index"), &index).ok()?;
    printed(
        as_named(dir)
            .env("GIT_INDEX_FILE", &index)
            .env("GIT_OBJECT_DIRECTORY", scratch.path())
            .env(
                "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                repo.commondir().join("objects"),
            )
            .env("GIT_NO_LAZY_FETCH", "1")
            .args([
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.splitIndex=false",
                "write-tree",
            ]),
    )
    .ok()
}

/// Whether a commit after `base` up to the folder's HEAD, or any commit
/// to its HEAD where there is no base, predates `at`, excluding commits
/// on the known default branch.
pub fn committed_before(dir: &Path, base: Option<&str>, tip: Option<&str>, at: i64) -> bool {
    let range = base.map_or_else(|| "HEAD".to_string(), |base| format!("{base}..HEAD"));
    let mut log = as_named(dir);
    log.args(["log", "--format=%ct", &range]);
    if let Some(tip) =
        tip.filter(|tip| open(dir).is_ok_and(|repo| repo.revparse_single(tip).is_ok()))
    {
        log.arg(format!("^{tip}"));
    }
    printed(log.arg("--")).is_ok_and(|dates| {
        dates
            .lines()
            .filter_map(|date| date.trim().parse::<i64>().ok())
            .any(|date| date < at)
    })
}

/// The newest commit both commits come from, as the folder's repository
/// has them by their own objects; none when either is not in it or they
/// share no history. Both are given by their full ids.
pub fn merge_base(dir: &Path, one: &str, other: &str) -> Option<String> {
    let repo = open(dir).ok()?;
    let [one, other] = [one, other].map(|commit| git2::Oid::from_str(commit).ok());
    newest_shared(&repo, one?, other?).map(|commit| commit.to_string())
}

/// The hash of the tree the checkout the folder is in holds now: its
/// committed files with every change on top, staged or not, and the files
/// git does not track yet, leaving out what it ignores. The same files give
/// the same hash on any branch and after any rebase. It is made in a copy
/// of the checkout's index, so the index, the branch and the stashes are
/// left as they were and a file the index knows unchanged is not read
/// again; the copy keeps the index's time, so a file git cannot know
/// unchanged from its stat data is read. In the copy, a file marked
/// unchanged is read anyway, and so is one marked to be skipped when it is
/// there; one a sparse checkout left out stays as committed. The objects it writes are git's to clear away.
/// A file monitor or an untracked cache the folder is set up with is not
/// asked.
pub fn tree_hash(dir: &Path) -> Result<String, String> {
    let git_dir = run(dir, &["rev-parse", "--absolute-git-dir"])?;
    let top = PathBuf::from(run(dir, &["rev-parse", "--show-toplevel"])?);
    let index = Path::new(&git_dir).join(format!("chord-index-{}", uuid::Uuid::new_v4()));
    let in_index = |args: &[&str]| -> Result<String, String> {
        let output = as_named(&top)
            .env("GIT_INDEX_FILE", &index)
            .args([
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.untrackedCache=false",
            ])
            .args(args)
            .output()
            .map_err(|e| format!("could not run git: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(stderr
                .lines()
                .last()
                .unwrap_or("git failed")
                .trim()
                .to_string());
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    let made = (|| {
        if copy_index(&Path::new(&git_dir).join("index"), &index).is_err() {
            let _ = std::fs::remove_file(&index);
            if head(dir).is_some() {
                in_index(&["read-tree", "HEAD"])?;
            }
        }
        let listed = in_index(&["ls-files", "-v", "-z"])?;
        let (mut unchanged, mut skipped) = (Vec::new(), Vec::new());
        for entry in listed.split('\0') {
            let Some((tag, path)) = entry.split_at_checked(2) else {
                continue;
            };
            if tag.starts_with(|c: char| c.is_ascii_lowercase()) {
                unchanged.push(path);
            }
            if tag.eq_ignore_ascii_case("s ") && top.join(path).exists() {
                skipped.push(path);
            }
        }
        for (flag, paths) in [
            ("--no-assume-unchanged", unchanged),
            ("--no-skip-worktree", skipped),
        ] {
            if !paths.is_empty() {
                in_index(&[&["update-index", flag, "--"], paths.as_slice()].concat())?;
            }
        }
        in_index(&["add", "--all"])?;
        in_index(&["write-tree"])
    })();
    let _ = std::fs::remove_file(&index);
    let _ = std::fs::remove_file(index.with_extension("lock"));
    made
}

/// Copies an index with its modification time. Git trusts an entry's stat
/// data only when the file was not changed in or after the second the index
/// was written, and reads the rest again; with the original's time the copy
/// trusts the same entries the original does, and a file rewritten at the
/// same size in that second is still read.
fn copy_index(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    let modified = source.metadata()?.modified()?;
    let mut copy = std::fs::File::create_new(to)?;
    std::io::copy(&mut source, &mut copy)?;
    copy.set_modified(modified)
}

/// The tree of the commit the folder's branch is on, none before its first
/// commit.
pub fn head_tree(dir: &Path) -> Option<String> {
    printed(as_named(dir).args(["rev-parse", "--verify", "--quiet", "HEAD^{tree}"]))
        .ok()
        .filter(|hash| !hash.is_empty())
}

/// Whether the folder's repository still holds a tree, such as one
/// [`tree_hash`] wrote, which git may clear away once nothing refers to it.
pub fn has_tree(dir: &Path, tree: &str) -> bool {
    !tree.is_empty()
        && tree.chars().all(|c| c.is_ascii_hexdigit())
        && run(dir, &["cat-file", "-e", &format!("{tree}^{{tree}}")]).is_ok()
}

/// A commit of `tree` on the commit `parent`, written to the repository's
/// objects with nothing referring to it, for `git range-diff` to compare a
/// change by. It is made by Chord with a fixed time and message and is
/// never signed, so the same tree on the same parent is the same commit.
/// The object is git's to clear away.
pub fn loose_commit(dir: &Path, tree: &str, parent: &str) -> Result<String, String> {
    let hex = |hash: &str| !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit());
    if !hex(tree) || !hex(parent) {
        return Err("a tree or a commit is not a hash".into());
    }
    printed(
        command(dir)
            .envs([
                ("GIT_AUTHOR_NAME", "Chord"),
                ("GIT_AUTHOR_EMAIL", "chord@localhost"),
                ("GIT_AUTHOR_DATE", "@0 +0000"),
                ("GIT_COMMITTER_NAME", "Chord"),
                ("GIT_COMMITTER_EMAIL", "chord@localhost"),
                ("GIT_COMMITTER_DATE", "@0 +0000"),
            ])
            .args([
                "commit-tree",
                "--no-gpg-sign",
                "-p",
                parent,
                "-m",
                "The change, as Chord compares it",
                tree,
            ]),
    )
}

/// Where the folder is in its repository, from the top, ending in `/`;
/// empty at the top.
pub fn prefix(dir: &Path) -> Result<String, String> {
    run(dir, &["rev-parse", "--show-prefix"])
}

/// The paths that differ between a commit and a tree, measured from the
/// folder `from` names in the repository, as [`prefix`] gives it: a path
/// outside it begins with `../`, and a renamed file is named by both its
/// names. With no commit, every path of the tree.
pub fn changed_paths(
    dir: &Path,
    from: &str,
    since: Option<&str>,
    tree: &str,
) -> Result<Vec<String>, String> {
    let key = [since, Some(tree)]
        .iter()
        .flatten()
        .all(|id| whole_id(id))
        .then(|| [from, since.unwrap_or_default(), tree].map(str::to_string));
    if let Some(key) = &key {
        let kept = LISTED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(paths) = kept.as_ref().and_then(|kept| kept.get(key)) {
            return Ok(paths.clone());
        }
    }
    let paths = changed_paths_read(dir, from, since, tree)?;
    if let Some(key) = key.filter(|_| paths.len() <= LISTED_KEPT) {
        let mut kept = LISTED.lock().unwrap_or_else(|e| e.into_inner());
        let kept = kept.get_or_insert_with(HashMap::new);
        // Each entry counts as one more, so lists of no path end too.
        let held: usize = kept.values().map(|paths| paths.len() + 1).sum();
        if held + paths.len() >= LISTED_KEPT {
            kept.clear();
        }
        kept.insert(key, paths.clone());
    }
    Ok(paths)
}

/// The paths listed by [`changed_paths`], by the folder they are measured
/// from and the commit and the tree they differ between, each of which
/// names its contents; the commit empty where there is none.
static LISTED: std::sync::Mutex<Option<HashMap<[String; 3], Vec<String>>>> =
    std::sync::Mutex::new(None);

/// How many paths are kept in all before they are all let go.
const LISTED_KEPT: usize = 200_000;

fn changed_paths_read(
    dir: &Path,
    from: &str,
    since: Option<&str>,
    tree: &str,
) -> Result<Vec<String>, String> {
    #[cfg(test)]
    tests::READ.with(|read| read.set(read.get() + 1));
    let listed = match since {
        Some(commit) => printed(as_named(dir).args([
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            "--end-of-options",
            commit,
            tree,
        ]))?,
        None => printed(as_named(dir).args([
            "ls-tree",
            "-r",
            "--name-only",
            "--full-tree",
            "-z",
            "--end-of-options",
            tree,
        ]))?,
    };
    Ok(listed
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(|path| measured(from, path))
        .collect())
}

/// A path from the top of the repository, measured from the folder `from`
/// names in it, as [`prefix`] gives it: a path outside it begins with `../`.
fn measured(from: &str, path: &str) -> String {
    let from: Vec<&str> = from.split('/').filter(|part| !part.is_empty()).collect();
    let parts: Vec<&str> = path.split('/').collect();
    let shared = from
        .iter()
        .zip(&parts)
        .take_while(|(a, b)| a == b)
        .count()
        .min(parts.len() - 1);
    let mut measured = "../".repeat(from.len() - shared);
    measured.push_str(&parts[shared..].join("/"));
    measured
}

/// The binary files that differ between the tree `approved`, counted from
/// the commit `was`, and the tree `now`, counted from the commit `is`, that
/// either change touches, measured from the folder `from` names as
/// [`changed_paths`] measures them. A binary file the bases alone changed
/// is left out. These are what `git range-diff` shows as the same however
/// they changed.
pub fn binary_changes(
    dir: &Path,
    from: &str,
    (was, approved): (&str, &str),
    (is, now): (&str, &str),
) -> Result<Vec<String>, String> {
    let differ = |one: &str, other: &str, how: &str| {
        run(
            dir,
            &[
                "diff",
                how,
                "--no-renames",
                "-z",
                "--end-of-options",
                one,
                other,
            ],
        )
    };
    let touched = format!(
        "{}\0{}",
        differ(was, approved, "--name-only")?,
        differ(is, now, "--name-only")?
    );
    let touched: std::collections::HashSet<&str> = touched.split('\0').collect();
    Ok(differ(approved, now, "--numstat")?
        .split('\0')
        .filter_map(|line| line.strip_prefix("-\t-\t"))
        .filter(|path| touched.contains(path))
        .map(|path| measured(from, path))
        .collect())
}

/// Where the lines of a file as a base has it stand in the file as the
/// start has it.
enum Placed {
    /// The base has the file as the start does.
    Same,
    /// The base's file differs from the start's by these runs of lines,
    /// each the lines of the start's it takes the place of and the lines of
    /// the base's that stand there, as the count of lines before the run
    /// and the count up to its end.
    Through(Vec<[u64; 4]>),
    /// The start has no such file to place the base's lines in.
    Apart,
}

impl Placed {
    /// How the file a change is made to stands against the start's: the
    /// file at `path` with the contents `id` in the base.
    fn of(
        repo: &Repository,
        start: Option<&git2::Tree>,
        path: &[u8],
        id: git2::Oid,
    ) -> Result<Placed, git2::Error> {
        let Some(start) = start else {
            return Ok(Placed::Same);
        };
        let was = std::str::from_utf8(path)
            .ok()
            .and_then(|path| start.get_path(Path::new(path)).ok())
            .filter(|entry| entry.kind() == Some(git2::ObjectType::Blob));
        let Some(was) = was else {
            return Ok(if id.is_zero() {
                Placed::Same
            } else {
                Placed::Apart
            });
        };
        if was.id() == id {
            return Ok(Placed::Same);
        }
        if id.is_zero() {
            return Ok(Placed::Apart);
        }
        let (old, new) = (repo.find_blob(was.id())?, repo.find_blob(id)?);
        let mut options = DiffOptions::new();
        options
            .context_lines(0)
            .interhunk_lines(0)
            .indent_heuristic(false);
        let patch = git2::Patch::from_blobs(&old, None, &new, None, Some(&mut options))?;
        if patch.delta().flags().is_binary() {
            return Ok(Placed::Apart);
        }
        let mut runs = Vec::new();
        for at in 0..patch.num_hunks() {
            let (hunk, _) = patch.hunk(at)?;
            let (before, to) = span(hunk.old_start(), hunk.old_lines());
            let (after, end) = span(hunk.new_start(), hunk.new_lines());
            runs.push([before, to, after, end]);
        }
        Ok(Placed::Through(runs))
    }

    /// Where the base's line `line`, counted from none, stands in the
    /// start's file: by its count there, or for a line the base brought,
    /// by the place in the start's file its run stands at and its count in
    /// that run. The first byte says which.
    fn line(&self, line: u64) -> Vec<u8> {
        let (kind, at, within) = match self {
            Placed::Same => (0u8, line, 0),
            Placed::Apart => (2, line, 0),
            Placed::Through(runs) => {
                let mut found = None;
                let mut shift = 0i128;
                for [_, to, after, end] in runs {
                    if line < *after {
                        break;
                    }
                    if line < *end {
                        found = Some((1, *to, line - after));
                        break;
                    }
                    shift = i128::from(*to) - i128::from(*end);
                }
                found.unwrap_or((0, (i128::from(line) + shift) as u64, 0))
            }
        };
        let mut bytes = vec![kind];
        bytes.extend_from_slice(&at.to_be_bytes());
        bytes.extend_from_slice(&within.to_be_bytes());
        bytes
    }

    /// Where the place after the base's first `lines` lines stands in the
    /// start's file: after as many of its lines. A place among or right
    /// after lines the base brought is the place after the start's lines
    /// they stand for. The first byte says whether the start has the file.
    fn gap(&self, lines: u64) -> Vec<u8> {
        let (kind, at) = match self {
            Placed::Same => (0u8, lines),
            Placed::Apart => (2, lines),
            Placed::Through(runs) => {
                let mut found = None;
                let mut shift = 0i128;
                for [_, to, after, end] in runs {
                    if lines <= *after {
                        break;
                    }
                    if lines <= *end {
                        found = Some(*to);
                        break;
                    }
                    shift = i128::from(*to) - i128::from(*end);
                }
                (0, found.unwrap_or((i128::from(lines) + shift) as u64))
            }
        };
        let mut bytes = vec![kind];
        bytes.extend_from_slice(&at.to_be_bytes());
        bytes
    }
}

/// A run of lines a hunk names by its first line and its count, as the
/// count of lines before it and the count up to its end. A run of no lines
/// is named by the line it follows.
fn span(first: u32, count: u32) -> (u64, u64) {
    let (first, count) = (u64::from(first), u64::from(count));
    match count {
        0 => (first, first),
        _ => (first.saturating_sub(1), first.saturating_sub(1) + count),
    }
}

/// The byte a kind of difference is hashed as, which stays as it is
/// whatever order libgit2 lists the kinds in.
fn status_byte(status: git2::Delta) -> Result<u8, String> {
    Ok(match status {
        git2::Delta::Added => b'A',
        git2::Delta::Deleted => b'D',
        git2::Delta::Modified => b'M',
        git2::Delta::Renamed => b'R',
        git2::Delta::Copied => b'C',
        git2::Delta::Typechange => b'T',
        other => return Err(format!("a difference of an unknown kind: {other:?}")),
    })
}

/// Whether the text is an object's full id, which names its contents.
fn whole_id(text: &str) -> bool {
    text.len() >= 40 && git2::Oid::from_str(text).is_ok()
}

/// The changes hashed, by the commits and the tree they were hashed for, a
/// commit that is none empty. Each of the three names its contents, so a
/// hash kept here stays true.
static HASHED: std::sync::Mutex<Option<HashMap<[String; 3], String>>> = std::sync::Mutex::new(None);

/// How many hashes are kept before they are all let go.
const HASHED_KEPT: usize = 512;

/// The hash of the change from the commit `since` to a tree, for work that
/// began at the commit `start`: for each path that differs, its old and new
/// names, its old and new modes, whether it was added, deleted, renamed or
/// changed, and each run of lines taken out and put in, with no lines
/// around it; for a binary file or a submodule, its old and new contents'
/// ids. A renamed file is found by its contents, and its lines are the ones
/// that differ from its old name. A run is placed in the file as `start`
/// has it: lines taken out by the line of that file they begin at, lines
/// put in by the line of that file they follow, each found through the
/// lines that differ between `start` and `since`. So the same lines taken
/// out of and put into the same places of the same files read as the same
/// change on any commit they are put on, whatever that commit brought
/// around them. Lines put in among lines `since` brought, or right after
/// them, stand after the lines of `start` those stand for, whichever of
/// them they follow. With no `since`, every file of the tree is added;
/// with no `start`, it is `since`. Only the files that differ are read.
pub fn change_hash(
    dir: &Path,
    start: Option<&str>,
    since: Option<&str>,
    tree: &str,
) -> Result<String, String> {
    let key = [
        start.or(since).filter(|_| since.is_some()),
        since,
        Some(tree),
    ];
    let key = key
        .iter()
        .flatten()
        .all(|id| whole_id(id))
        .then(|| key.map(|id| id.unwrap_or_default().to_string()));
    if let Some(key) = &key {
        let kept = HASHED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hash) = kept.as_ref().and_then(|kept| kept.get(key)) {
            return Ok(hash.clone());
        }
    }
    let hash = change_hashed(dir, start, since, tree)?;
    if let Some(key) = key {
        let mut kept = HASHED.lock().unwrap_or_else(|e| e.into_inner());
        let kept = kept.get_or_insert_with(HashMap::new);
        if kept.len() >= HASHED_KEPT {
            kept.clear();
        }
        kept.insert(key, hash.clone());
    }
    Ok(hash)
}

fn change_hashed(
    dir: &Path,
    start: Option<&str>,
    since: Option<&str>,
    tree: &str,
) -> Result<String, String> {
    #[cfg(test)]
    tests::READ.with(|read| read.set(read.get() + 1));
    let repo = open(dir)?;
    let failed = |e: git2::Error| e.message().to_string();
    let new = repo
        .find_tree(git2::Oid::from_str(tree).map_err(failed)?)
        .map_err(failed)?;
    let tree_of = |commit: &str| {
        repo.revparse_single(commit)
            .and_then(|object| object.peel_to_tree())
            .map_err(failed)
    };
    let old = since.map(tree_of).transpose()?;
    let began = match (start, &old) {
        (Some(start), Some(old)) => Some(tree_of(start)?).filter(|began| began.id() != old.id()),
        _ => None,
    };
    let mut options = DiffOptions::new();
    options
        .context_lines(0)
        .interhunk_lines(0)
        .indent_heuristic(false)
        .ignore_submodules(false);
    let mut diff = repo
        .diff_tree_to_tree(old.as_ref(), Some(&new), Some(&mut options))
        .map_err(failed)?;
    let mut similar = git2::DiffFindOptions::new();
    similar.renames(true).copies(false);
    diff.find_similar(Some(&mut similar)).map_err(failed)?;

    let mut records: Vec<(Vec<u8>, Vec<u8>, Vec<u8>)> = Vec::new();
    for at in 0..diff.deltas().len() {
        let patch = git2::Patch::from_diff(&diff, at)
            .map_err(failed)?
            .ok_or("a file that differs has no lines to read")?;
        let delta = patch.delta();
        let name = |file: &git2::DiffFile| file.path_bytes().unwrap_or_default().to_vec();
        let (old_file, new_file) = (delta.old_file(), delta.new_file());
        let mut record = Vec::new();
        let mut field = |bytes: &[u8]| {
            record.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
            record.extend_from_slice(bytes);
        };
        field(&[status_byte(delta.status())?]);
        field(&name(&old_file));
        field(&name(&new_file));
        field(&u32::from(old_file.mode()).to_be_bytes());
        field(&u32::from(new_file.mode()).to_be_bytes());
        let opaque = delta.flags().is_binary()
            || old_file.mode() == git2::FileMode::Commit
            || new_file.mode() == git2::FileMode::Commit;
        if opaque {
            field(old_file.id().as_bytes());
            field(new_file.id().as_bytes());
        } else {
            let placed = Placed::of(&repo, began.as_ref(), &name(&old_file), old_file.id())
                .map_err(failed)?;
            for hunk in 0..patch.num_hunks() {
                let (header, lines) = patch.hunk(hunk).map_err(failed)?;
                let (before, _) = span(header.old_start(), header.old_lines());
                let (mut out, mut put, mut ends) = (Vec::new(), Vec::new(), Vec::new());
                for at in 0..lines {
                    let line = patch.line_in_hunk(hunk, at).map_err(failed)?;
                    let into = match line.origin() {
                        '-' => &mut out,
                        '+' => &mut put,
                        '<' | '>' | '=' => &mut ends,
                        _ => continue,
                    };
                    into.push(line.origin() as u8);
                    into.extend_from_slice(&(line.content().len() as u64).to_be_bytes());
                    into.extend_from_slice(line.content());
                }
                if header.old_lines() > 0 {
                    field(&placed.line(before));
                } else {
                    field(&[]);
                }
                field(&out);
                if header.new_lines() > 0 {
                    field(&placed.gap(before));
                } else {
                    field(&[]);
                }
                field(&put);
                field(&ends);
            }
        }
        records.push((name(&new_file), name(&old_file), record));
    }
    records.sort();
    let mut all = Vec::new();
    for (_, _, record) in records {
        all.extend_from_slice(&(record.len() as u64).to_be_bytes());
        all.extend(record);
    }
    git2::Oid::hash_object(git2::ObjectType::Blob, &all)
        .map(|oid| oid.to_string())
        .map_err(failed)
}

/// Whether a remote's address is a path: a `file://` address, or one
/// that names neither a scheme nor a host, as `host:path` does.
fn is_local_address(url: &str) -> bool {
    if url.starts_with("file://") {
        return true;
    }
    if url.contains("://") {
        return false;
    }
    match url.split_once(':') {
        Some((host, _)) => host.contains('/') || host.len() < 2,
        None => true,
    }
}

/// The remote a folder follows and its address: the one
/// `remote.pushDefault` names, else `origin`, when its address is not a
/// path. The remote a branch tracks is never followed: a branch made from
/// another remote's branch tracks that remote with nothing said, and its
/// default branch is not where the work is pushed.
fn followed_remote(repo: &Repository) -> Option<(String, String)> {
    let name = repo
        .config()
        .ok()?
        .get_string("remote.pushDefault")
        .unwrap_or_else(|_| "origin".to_string());
    let remote = repo.find_remote(&name).ok()?;
    let url = remote.url().ok()?.to_string();
    (!is_local_address(&url)).then_some((name, url))
}

/// The default branch of the remote the repository follows, as last
/// fetched: the branch its `HEAD` names, or else its `main` or `master`.
/// Says the remote's name and address, the reference the branch is read
/// from, with any symbolic one resolved, and the commit there; see
/// [`followed_remote`].
pub(crate) fn followed_ref(
    repo: &Repository,
) -> Option<(String, String, git2::Reference<'_>, git2::Oid)> {
    let (remote, url) = followed_remote(repo)?;
    ["HEAD", "main", "master"].iter().find_map(|name| {
        let reference = repo
            .find_reference(&format!("refs/remotes/{remote}/{name}"))
            .ok()?
            .resolve()
            .ok()?;
        let tip = reference.peel_to_commit().ok()?.id();
        Some((remote.clone(), url.clone(), reference, tip))
    })
}

/// What a review of the folder's code can look at besides its uncommitted
/// changes: the branches to set the current one against, and the current
/// branch's recent commits.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewTargets {
    /// The branch checked out; none for a commit checked out alone.
    pub branch: Option<String>,
    /// The default branch, as the remote followed names it, else a local
    /// `main` or `master`; none where there is no such branch here.
    pub default_branch: Option<String>,
    /// The local branches other than the current one, the default first,
    /// then the most recently committed to.
    pub branches: Vec<BaseBranch>,
    /// The current branch's newest commits, newest first.
    pub commits: Vec<RecentCommit>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BaseBranch {
    pub name: String,
    /// The commits the current branch has that this one has not.
    pub ahead: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentCommit {
    pub sha: String,
    pub subject: String,
    /// When it was committed, in seconds since the epoch.
    pub time: i64,
}

/// The most branches and commits [`review_targets`] gives.
pub const REVIEW_BRANCHES: usize = 100;
pub const REVIEW_COMMITS: usize = 50;

/// What a review of the folder's code can look at; see [`ReviewTargets`].
pub fn review_targets(root: &Path) -> Result<ReviewTargets, String> {
    let repo = open(root)?;
    let head = repo.head().ok().and_then(|head| {
        let name = head
            .is_branch()
            .then(|| head.shorthand().ok().map(str::to_string))
            .flatten();
        Some((name, head.peel_to_commit().ok()?.id()))
    });
    let current = head.as_ref().and_then(|(name, _)| name.clone());
    let local = |name: &str| repo.find_branch(name, git2::BranchType::Local).is_ok();
    let default_branch = followed_ref(&repo)
        .and_then(|(remote, _, reference, _)| {
            let name = reference
                .name()
                .ok()?
                .strip_prefix(&format!("refs/remotes/{remote}/"))?;
            local(name).then(|| name.to_string())
        })
        .or_else(|| {
            ["main", "master"]
                .into_iter()
                .find(|name| local(name))
                .map(str::to_string)
        });
    // Branches are sorted and cut by their tips' times first, so only those
    // kept are walked for how far ahead of them the head is.
    let mut tips: Vec<(String, git2::Oid, i64)> = Vec::new();
    if head.is_some() {
        for (branch, _) in repo
            .branches(Some(git2::BranchType::Local))
            .map_err(|e| e.message().to_string())?
            .flatten()
        {
            let Some(name) = branch.name().ok().map(str::to_string) else {
                continue;
            };
            if Some(&name) == current.as_ref() {
                continue;
            }
            let Ok(commit) = branch.get().peel_to_commit() else {
                continue;
            };
            tips.push((name, commit.id(), commit.time().seconds()));
        }
    }
    tips.sort_by(|(a, _, a_time), (b, _, b_time)| {
        let default = |name: &String| Some(name) != default_branch.as_ref();
        default(a)
            .cmp(&default(b))
            .then(b_time.cmp(a_time))
            .then(a.cmp(b))
    });
    tips.truncate(REVIEW_BRANCHES);
    let branches = match &head {
        Some((_, tip)) => tips
            .into_iter()
            .map(|(name, branch, _)| BaseBranch {
                name,
                ahead: repo
                    .graph_ahead_behind(*tip, branch)
                    .map_or(0, |(ahead, _)| ahead),
            })
            .collect(),
        None => Vec::new(),
    };
    let mut commits = Vec::new();
    if let Some((_, tip)) = &head {
        let mut walk = repo.revwalk().map_err(|e| e.message().to_string())?;
        walk.push(*tip).map_err(|e| e.message().to_string())?;
        for oid in walk.flatten().take(REVIEW_COMMITS) {
            let Ok(commit) = repo.find_commit(oid) else {
                continue;
            };
            commits.push(RecentCommit {
                sha: oid.to_string(),
                subject: commit
                    .summary()
                    .ok()
                    .flatten()
                    .unwrap_or_default()
                    .to_string(),
                time: commit.time().seconds(),
            });
        }
    }
    Ok(ReviewTargets {
        branch: current,
        default_branch,
        branches,
        commits,
    })
}

// Complete walks depend only on immutable object ids. Missing objects
// may arrive on a fetch, so incomplete walks never enter the cache.
type HistoryCache<const N: usize, T> =
    std::sync::LazyLock<std::sync::Mutex<HashMap<[git2::Oid; N], T>>>;

fn history_cache<const N: usize, T>() -> std::sync::Mutex<HashMap<[git2::Oid; N], T>> {
    std::sync::Mutex::new(HashMap::new())
}

fn remember<const N: usize, T>(cache: &HistoryCache<N, T>, key: [git2::Oid; N], result: T) {
    if let Ok(mut entries) = cache.lock() {
        if entries.len() >= 1024 {
            entries.clear();
        }
        entries.insert(key, result);
    }
}

/// A commit met on a walk of history.
struct Met {
    /// Which of the walk's two commits it comes before, and whether it
    /// comes before one that both do: [`ONE`], [`OTHER`] and [`OLDER`].
    marks: u8,
    /// Whether it waits for its parents to be marked as it is.
    waits: bool,
    /// The date it carries, the earliest there is where it is not here.
    date: i64,
    parents: Vec<git2::Oid>,
}

const ONE: u8 = 1;
const OTHER: u8 = 2;
const OLDER: u8 = 4;

/// The date and the parents the commit's own object gives, none where it
/// is not here. The object is read by its id and checked against it, so
/// what it says cannot be changed. libgit2's own commits are not that: they
/// have the parents `info/grafts` and `shallow` give, read again each time
/// a repository is opened, and its walks take the commit-graph file's.
fn date_and_parents(odb: &git2::Odb, commit: git2::Oid) -> Option<(i64, Vec<git2::Oid>)> {
    let object = odb.read(commit).ok()?;
    if object.kind() != git2::ObjectType::Commit {
        return None;
    }
    let mut lines = object.data().split(|byte| *byte == b'\n').skip(1);
    let mut parents = Vec::new();
    let mut line = lines.next()?;
    while let Some(parent) = line.strip_prefix(b"parent ") {
        parents.push(git2::Oid::from_str(std::str::from_utf8(parent).ok()?).ok()?);
        line = lines.next()?;
    }
    let date = std::iter::once(line)
        .chain(lines)
        .take_while(|line| !line.is_empty())
        .find(|line| line.starts_with(b"committer "))
        .and_then(|line| {
            let mut words = line.rsplit(|byte| *byte == b' ');
            std::str::from_utf8(words.nth(1)?).ok()?.parse().ok()
        });
    Some((date.unwrap_or(0), parents))
}

/// The commits both `one` and `other` are or come after, without most of
/// those that come before another of them. `other` is among them exactly
/// where it is `one` or comes before it, whatever dates the commits carry:
/// the newest are read first, which only says how soon the walk ends. It
/// goes by [`date_and_parents`] alone, and history ends at a commit that is
/// not here.
fn shared(repo: &Repository, one: git2::Oid, other: git2::Oid) -> Vec<git2::Oid> {
    static CACHE: HistoryCache<2, Vec<git2::Oid>> = std::sync::LazyLock::new(history_cache);
    let key = [one, other];
    if let Some(result) = CACHE
        .lock()
        .ok()
        .and_then(|entries| entries.get(&key).cloned())
    {
        return result;
    }
    let Ok(odb) = repo.odb() else {
        return Vec::new();
    };
    let mut complete = true;
    let mut met: HashMap<git2::Oid, Met> = HashMap::new();
    let mut waiting = std::collections::BinaryHeap::new();
    // How many of those waiting do not come before one found.
    let mut open = 0usize;
    let mut found = Vec::new();
    let mut to_mark = vec![(one, ONE), (other, OTHER)];
    loop {
        for (commit, marks) in to_mark.drain(..) {
            let at = met.entry(commit).or_insert_with(|| {
                let (date, parents) = date_and_parents(&odb, commit).unwrap_or_else(|| {
                    complete = false;
                    (i64::MIN, vec![])
                });
                Met {
                    marks: 0,
                    waits: false,
                    date,
                    parents,
                }
            });
            let before = at.marks;
            at.marks |= marks;
            if at.marks == before {
                continue;
            }
            let was_open = at.waits && before & OLDER == 0;
            let is_open = at.marks & OLDER == 0;
            open = open + usize::from(is_open) - usize::from(was_open);
            if !at.waits {
                at.waits = true;
                waiting.push((at.date, commit));
            }
        }
        if open == 0 {
            break;
        }
        let Some((_, commit)) = waiting.pop() else {
            break;
        };
        let Some(at) = met.get_mut(&commit) else {
            break;
        };
        at.waits = false;
        let mut marks = at.marks;
        if marks & OLDER == 0 {
            open -= 1;
            if marks == ONE | OTHER {
                found.push(commit);
                marks |= OLDER;
            }
        }
        to_mark.extend(at.parents.iter().map(|parent| (*parent, marks)));
    }
    found.retain(|commit| met.get(commit).is_some_and(|at| at.marks & OLDER == 0));
    if complete {
        remember(&CACHE, key, found.clone());
    }
    found
}

/// Whether `commit` is `start` or comes after it, by the commits' own
/// objects and nothing else in the repository; see [`shared`].
pub(crate) fn from_start(repo: &Repository, commit: git2::Oid, start: git2::Oid) -> bool {
    commit == start || shared(repo, commit, start).contains(&start)
}

/// The latest known starting point for an outgoing commit. When it
/// merges unrelated lines of known work, neither line alone is a base.
pub(crate) fn outgoing_base(
    repo: &Repository,
    commit: git2::Oid,
    known: &[git2::Oid],
) -> Option<git2::Oid> {
    let starts: Vec<_> = known
        .iter()
        .copied()
        .filter(|start| from_start(repo, commit, *start))
        .collect();
    let latest = starts
        .iter()
        .copied()
        .reduce(|a, b| if from_start(repo, b, a) { b } else { a })?;
    starts
        .iter()
        .all(|start| from_start(repo, latest, *start))
        .then_some(latest)
}

/// The newest commit both are or come after, by the commits' own objects
/// and nothing else in the repository; see [`shared`]. None where they
/// share no history that is here.
pub(crate) fn newest_shared(
    repo: &Repository,
    one: git2::Oid,
    other: git2::Oid,
) -> Option<git2::Oid> {
    let found = shared(repo, one, other);
    found.iter().copied().find(|commit| {
        let before_another = found
            .iter()
            .any(|later| later != commit && from_start(repo, *later, *commit));
        !before_another && repo.odb().is_ok_and(|odb| odb.exists(*commit))
    })
}

/// Whether all of the folder's work is in the default branch of the
/// remote its run follows, whose newest commit known there is `tip`; see
/// [`crate::default_branch`]. That branch is `start`, the commit the
/// folder's work began at, or comes after it, and the folder's tree, as
/// [`tree_hash`] gives it, is its commit's, with nothing uncommitted, and
/// matches that branch, is in its history, or has a change that landed
/// in a first-parent step since the shared base.
/// False where there is no such branch, no start, or either cannot be read.
pub fn merged(dir: &Path, tree: &str, start: Option<&str>, tip: Option<&str>) -> bool {
    landing(dir, tree, start, tip, None) == Landing::Merged
}

pub(crate) fn landing(
    dir: &Path,
    tree: &str,
    start: Option<&str>,
    tip: Option<&str>,
    recorded: Option<&str>,
) -> Landing {
    (|| -> Option<Landing> {
        let repo = open(dir).ok()?;
        let start = git2::Oid::from_str(start?).ok()?;
        let tip = git2::Oid::from_str(tip?).ok()?;
        let tip = repo.find_commit(tip).ok()?;
        let head = repo.head().ok()?.peel_to_commit().ok()?;
        if head.tree_id().to_string() != tree {
            return Some(Landing::Open);
        }
        if !from_start(&repo, tip.id(), start) {
            // A member can build on the lead before either squash. The
            // recorded tip bounds the search even when the start cannot.
            let floor = git2::Oid::from_str(recorded?).ok()?;
            if !from_start(&repo, head.id(), start) || !from_start(&repo, tip.id(), floor) {
                return Some(Landing::Open);
            }
            let work = head.tree().ok()?;
            return landed_since(&repo, start, &work, tip.id(), Boundary::Squash(floor));
        }
        if tip.tree_id() == head.tree_id() || from_start(&repo, tip.id(), head.id()) {
            return Some(Landing::Merged);
        }
        let work = head.tree().ok()?;
        if newest_shared(&repo, head.id(), tip.id())? != start {
            return Some(Landing::Open);
        }
        landed_since(&repo, start, &work, tip.id(), Boundary::Squash(start))
    })()
    .unwrap_or(Landing::Open)
}

/// A reachable head has nothing left to send, but an older approval
/// cannot cover additional work the default branch has since undone.
pub(crate) fn still_on_branch(dir: &Path, base: &str, tree: &str, tip: &str) -> bool {
    let check = || -> Option<Landing> {
        let repo = open(dir).ok()?;
        let base = git2::Oid::from_str(base).ok()?;
        let tip = git2::Oid::from_str(tip).ok()?;
        let head = repo.head().ok()?.peel_to_commit().ok()?;
        if head.tree_id().to_string() != tree {
            return None;
        }
        // A squash has already passed the history check in landing.
        if !from_start(&repo, tip, head.id()) || head.id() == tip {
            return Some(Landing::Merged);
        }
        let work = head.tree().ok()?;
        landed_since(&repo, base, &work, tip, Boundary::Reachable(head.id()))
    };
    check() == Some(Landing::Merged)
}

/// Whether the change from `base` to `approved` is already in `current`.
/// A three-way merge must leave the current tree untouched, including
/// where the branch brought in other lines in the same file.
pub(crate) fn contains_change(dir: &Path, base: &str, approved: &str, current: &str) -> bool {
    let Ok(repo) = open(dir) else {
        return false;
    };
    let check = || -> Result<bool, git2::Error> {
        let base = repo.find_commit(git2::Oid::from_str(base)?)?.tree()?;
        let approved = repo.find_tree(git2::Oid::from_str(approved)?)?;
        let current = repo.find_tree(git2::Oid::from_str(current)?)?;
        unchanged(&repo, &base, &approved, &current)
    };
    check().unwrap_or(false)
}

type Entry = Option<(git2::Oid, i32)>;

fn entry(tree: &git2::Tree, path: &Path) -> Result<Entry, git2::Error> {
    match tree.get_path(path) {
        Ok(file) => Ok(Some((file.id(), file.filemode()))),
        Err(error) if error.code() == git2::ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(PartialEq, Eq)]
enum FileMatch {
    Present,
    Missing,
    Conflict,
    TooLarge,
}

// Repository merge drivers and attributes are under the checkout's control.
// Only regular text files admit a match other than exact object identity.
fn compare_file(
    repo: &Repository,
    base: Entry,
    work: Entry,
    current: Entry,
) -> Result<FileMatch, git2::Error> {
    if work == current {
        return Ok(FileMatch::Present);
    }
    let (Some((a, am)), Some((b, bm)), Some((c, cm))) = (base, work, current) else {
        return Ok(FileMatch::Missing);
    };
    if ![am, bm, cm]
        .iter()
        .all(|mode| matches!(mode, 0o100644 | 0o100755))
        || (am != bm && bm != cm)
    {
        return Ok(FileMatch::Missing);
    }
    if a == b || b == c {
        return Ok(FileMatch::Present);
    }
    if a == c {
        return Ok(FileMatch::Missing);
    }
    let odb = repo.odb()?;
    for id in [a, b, c] {
        if odb.read_header(id)?.0 > 2 * 1024 * 1024 {
            return Ok(FileMatch::TooLarge);
        }
    }
    let a = repo.find_blob(a)?;
    let b = repo.find_blob(b)?;
    let c = repo.find_blob(c)?;
    if a.is_binary() || b.is_binary() || c.is_binary() {
        return Ok(FileMatch::Missing);
    }
    let result = git2::merge_file(
        git2::MergeFileInput::new().content(a.content()),
        git2::MergeFileInput::new().content(c.content()),
        git2::MergeFileInput::new().content(b.content()),
        None,
    )?;
    Ok(if !result.is_automergeable() {
        FileMatch::Conflict
    } else if result.content() == c.content() {
        FileMatch::Present
    } else {
        FileMatch::Missing
    })
}

fn unchanged(
    repo: &Repository,
    base: &git2::Tree,
    work: &git2::Tree,
    current: &git2::Tree,
) -> Result<bool, git2::Error> {
    for delta in repo
        .diff_tree_to_tree(Some(base), Some(work), None)?
        .deltas()
    {
        let path = delta
            .new_file()
            .path()
            .ok_or_else(|| git2::Error::from_str("unreadable path"))?;
        if compare_file(
            repo,
            entry(base, path)?,
            entry(work, path)?,
            entry(current, path)?,
        )? != FileMatch::Present
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Landing {
    Merged,
    Open,
    Limited,
}

struct ChangedPath {
    path: PathBuf,
    base: Entry,
    work: Entry,
    versions: Vec<Entry>,
}

#[derive(Clone, Copy)]
enum Boundary {
    Squash(git2::Oid),
    Reachable(git2::Oid),
}

// A single squash must change every path. Read tree entries first, so
// unrelated steps cost no blob reads and no speculative merge writes.
fn landed_since(
    repo: &Repository,
    base: git2::Oid,
    work: &git2::Tree,
    tip: git2::Oid,
    boundary: Boundary,
) -> Option<Landing> {
    let began = std::time::Instant::now();
    cached_search(repo, base, work, tip, boundary, || {
        began.elapsed() >= std::time::Duration::from_millis(750)
    })
}

fn cached_search(
    repo: &Repository,
    base: git2::Oid,
    work: &git2::Tree,
    tip: git2::Oid,
    boundary: Boundary,
    expired: impl Fn() -> bool,
) -> Option<Landing> {
    static CACHE: HistoryCache<5, Landing> = std::sync::LazyLock::new(history_cache);
    let (floor, head) = match boundary {
        Boundary::Squash(floor) => (floor, git2::Oid::ZERO_SHA1),
        Boundary::Reachable(head) => (git2::Oid::ZERO_SHA1, head),
    };
    let key = [base, work.id(), tip, floor, head];
    if let Some(result) = CACHE.lock().ok()?.get(&key) {
        return Some(*result);
    }
    let result = scan_history(repo, base, work, tip, boundary, &expired);
    // A timeout describes this reading alone. A later one can finish.
    if expired() {
        return Some(Landing::Limited);
    }
    let result = result?;
    remember(&CACHE, key, result);
    Some(result)
}

// A conflict only describes the overlapping lines. Keeping main's side
// there still applies any missing, independent part of the folder's work.
fn conflict_leaves_work(
    repo: &Repository,
    base: Entry,
    work: Entry,
    current: Entry,
) -> Option<bool> {
    let old = repo.find_blob(base?.0).ok()?;
    let new = repo.find_blob(work?.0).ok()?;
    let main = repo.find_blob(current?.0).ok()?;
    let merged = git2::merge_file(
        git2::MergeFileInput::new().content(old.content()),
        git2::MergeFileInput::new().content(main.content()),
        git2::MergeFileInput::new().content(new.content()),
        Some(git2::MergeFileOptions::new().favor(git2::FileFavor::Ours)),
    )
    .ok()?;
    if !merged.is_automergeable() || merged.content() != main.content() {
        return Some(true);
    }

    // Adjacent edits can share a conflict. Each original line removed
    // by the folder must also have been removed on main.
    let mut options = DiffOptions::new();
    options
        .context_lines(0)
        .interhunk_lines(0)
        .indent_heuristic(false);
    let mut missing = Vec::new();
    for (blob, mark) in [(&new, true), (&main, false)] {
        let patch = git2::Patch::from_blobs(&old, None, blob, None, Some(&mut options)).ok()?;
        for i in 0..patch.num_hunks() {
            let (hunk, _) = patch.hunk(i).ok()?;
            let start = hunk.old_start() as usize;
            let end = start + hunk.old_lines() as usize;
            if end > missing.len() {
                missing.resize(end, false);
            }
            missing[start..end].fill(mark);
        }
    }
    Some(missing.contains(&true))
}

// Only additions and deletions in the same step can form a rename.
fn renames(
    repo: &Repository,
    from: &git2::Tree,
    to: &git2::Tree,
) -> Result<Option<HashMap<PathBuf, PathBuf>>, git2::Error> {
    let mut diff = repo.diff_tree_to_tree(Some(from), Some(to), None)?;
    if !diff.deltas().any(|d| d.status() == git2::Delta::Added) {
        return Ok(Some(HashMap::new()));
    }
    let odb = repo.odb()?;
    let mut count = 0;
    for delta in diff.deltas() {
        let file = match delta.status() {
            git2::Delta::Added => delta.new_file(),
            git2::Delta::Deleted => delta.old_file(),
            _ => continue,
        };
        count += 1;
        if count > 512
            || (file.mode() != git2::FileMode::Commit
                && odb.read_header(file.id())?.0 > 2 * 1024 * 1024)
        {
            return Ok(None);
        }
    }
    diff.find_similar(Some(
        git2::DiffFindOptions::new()
            .renames(true)
            .copies(false)
            .rename_limit(512),
    ))?;
    let mut names = HashMap::new();
    for delta in diff.deltas().filter(|d| d.status() == git2::Delta::Renamed) {
        if let (Some(old), Some(new)) = (delta.old_file().path(), delta.new_file().path()) {
            names.insert(old.to_owned(), new.to_owned());
        }
    }
    Ok(Some(names))
}

// Follow names forward from the landing, including its own result. A
// merge can leave a first-parent file unchanged and omit the work.
fn still_landed(
    repo: &Repository,
    paths: &mut [ChangedPath],
    before: &git2::Tree,
    work: &git2::Tree,
    history: &[git2::Oid],
    expired: &impl Fn() -> bool,
) -> Option<Landing> {
    if paths.iter().any(|p| p.work.is_none()) && paths.iter().any(|p| p.base.is_none()) {
        let Some(names) = renames(repo, before, work).ok()? else {
            return Some(Landing::Limited);
        };
        for (old, new) in names {
            if let Some(change) = paths.iter_mut().find(|p| p.path == new) {
                change.base = entry(before, &old).ok()?;
            }
        }
    }
    let mut previous = None;
    let mut touched = 0;
    for &id in history.iter().rev() {
        if expired() {
            return Some(Landing::Limited);
        }
        let tree = repo.find_tree(id).ok()?;
        let mut moves = None;
        let mut changed = false;
        for change in paths.iter_mut() {
            let mut file = entry(&tree, &change.path).ok()?;
            if file.is_none() && change.versions.last().is_some_and(Option::is_some) {
                if moves.is_none() {
                    moves = renames(repo, previous.as_ref()?, &tree).ok()?;
                    if moves.is_none() {
                        return Some(Landing::Limited);
                    }
                }
                if let Some(name) = moves.as_ref()?.get(&change.path) {
                    change.path = name.clone();
                    file = entry(&tree, name).ok()?;
                }
            }
            if change.versions.last() != Some(&file) {
                changed = true;
                change.versions.push(file);
            }
        }
        if changed {
            touched += 1;
            if touched > 128 {
                return Some(Landing::Limited);
            }
        }
        previous = Some(tree);
    }

    // The newest definite match or undo decides each path.
    for change in paths {
        let (old, new) = (change.base, change.work);
        for &now in change.versions.iter().rev() {
            if expired() {
                return Some(Landing::Limited);
            }
            if now == new {
                break;
            }
            if now == old {
                return Some(Landing::Open);
            }
            if now.is_none() || old.is_none() || new.is_none() {
                continue;
            }
            match compare_file(repo, old, new, now).ok()? {
                FileMatch::Present => break,
                FileMatch::Missing => return Some(Landing::Open),
                FileMatch::TooLarge => return Some(Landing::Limited),
                FileMatch::Conflict => match compare_file(repo, new, old, now).ok()? {
                    FileMatch::Conflict => {
                        if conflict_leaves_work(repo, old, new, now)? {
                            return Some(Landing::Open);
                        }
                    }
                    FileMatch::TooLarge => return Some(Landing::Limited),
                    _ => return Some(Landing::Open),
                },
            }
        }
    }
    Some(Landing::Merged)
}

fn scan_history(
    repo: &Repository,
    base: git2::Oid,
    work: &git2::Tree,
    tip: git2::Oid,
    boundary: Boundary,
    expired: &impl Fn() -> bool,
) -> Option<Landing> {
    let before = repo.find_commit(base).ok()?.tree().ok()?;
    let diff = repo
        .diff_tree_to_tree(Some(&before), Some(work), None)
        .ok()?;
    if diff.deltas().len() > 512 {
        return Some(Landing::Limited);
    }
    let mut paths = Vec::new();
    for delta in diff.deltas() {
        let path = delta.new_file().path()?.to_owned();
        paths.push(ChangedPath {
            base: entry(&before, &path).ok()?,
            work: entry(work, &path).ok()?,
            path,
            versions: Vec::new(),
        });
    }
    if paths.is_empty() {
        return Some(match boundary {
            Boundary::Reachable(_) => Landing::Merged,
            Boundary::Squash(_) => Landing::Open,
        });
    }
    let odb = repo.odb().ok()?;
    let mut id = tip;
    let mut current = repo.find_commit(id).ok()?.tree().ok()?;
    let mut candidates = 0;
    let mut entries = Vec::new();
    let mut history = Vec::new();
    for _ in 0..8192 {
        if expired() {
            return Some(Landing::Limited);
        }
        history.push(current.id());
        match boundary {
            Boundary::Squash(floor) if id == floor => return Some(Landing::Open),
            Boundary::Reachable(head) if id == head => {
                return still_landed(repo, &mut paths, &before, work, &history, expired)
            }
            _ => (),
        }
        let (_, parents) = date_and_parents(&odb, id)?;
        let parent = *parents.first()?;
        let floor = match boundary {
            Boundary::Squash(floor) => Some(floor),
            Boundary::Reachable(head) => {
                if parents.len() > 1 && !from_start(repo, parent, head) {
                    return still_landed(repo, &mut paths, &before, work, &history, expired);
                }
                None
            }
        };
        let previous = repo.find_commit(parent).ok()?.tree().ok()?;
        entries.clear();
        let mut touched = false;
        for change in &paths {
            let from = entry(&previous, &change.path).ok()?;
            let to = entry(&current, &change.path).ok()?;
            touched |= from != to;
            entries.push((from, to));
        }
        if touched {
            candidates += 1;
            if candidates > 128 {
                return Some(Landing::Limited);
            }
        }
        if let Some(floor) = floor.filter(|_| entries.iter().all(|(from, to)| from != to)) {
            let mut matches = true;
            'paths: for (change, &(from, to)) in paths.iter().zip(&entries) {
                if expired() {
                    return Some(Landing::Limited);
                }
                for (old, new, current) in [
                    (change.base, change.work, to),
                    (change.work, change.base, from),
                ] {
                    match compare_file(repo, old, new, current).ok()? {
                        FileMatch::Present => (),
                        FileMatch::TooLarge => return Some(Landing::Limited),
                        _ => {
                            matches = false;
                            break 'paths;
                        }
                    }
                }
            }
            if matches && from_start(repo, parent, floor) {
                if floor != base {
                    let common = repo
                        .find_commit(newest_shared(repo, base, floor)?)
                        .ok()?
                        .tree()
                        .ok()?;
                    let recorded = repo.find_commit(floor).ok()?.tree().ok()?;
                    // The lead's change must be absent at run start and
                    // present before the member's squash.
                    if common.id() == before.id()
                        || parent == floor
                        || !unchanged(repo, &before, &common, &recorded).ok()?
                        || !unchanged(repo, &common, &before, &previous).ok()?
                    {
                        return Some(Landing::Open);
                    }
                }
                return still_landed(repo, &mut paths, &before, work, &history, expired);
            }
        }
        id = parent;
        current = previous;
    }
    Some(Landing::Limited)
}

/// The tree `tree` with each file it changed since the commit `base` set
/// back to what `base` has where its contents and mode are already those
/// on the default branch of the remote its run follows, at `tip`, the
/// newest commit known there, so a change measured to it leaves those
/// files out; see [`crate::default_branch`]. A
/// file taken away counts as already there where that branch has none.
/// That branch counts only where it is `start`, the commit the folder's
/// work began at, or comes after it, so a file put back to what it was
/// before the work began is never left out. The tree as given where there
/// is no such branch, no base or start, or any of them cannot be read.
pub fn without_landed(
    dir: &Path,
    base: Option<&str>,
    start: Option<&str>,
    tip: Option<&str>,
    tree: &str,
) -> Result<String, String> {
    let landed = (|| -> Option<String> {
        let repo = open(dir).ok()?;
        let start = git2::Oid::from_str(start?).ok()?;
        let tip = git2::Oid::from_str(tip?).ok()?;
        if !from_start(&repo, tip, start) {
            return None;
        }
        let on_main = repo.find_commit(tip).ok()?.tree().ok()?;
        let base = git2::Oid::from_str(base?).ok()?;
        // A checkout can start ahead of the common ancestor. Restoring
        // the ancestor's version is work even where main still has it.
        let original = if base != start && !from_start(&repo, tip, base) {
            Some(repo.find_commit(start).ok()?.tree().ok()?)
        } else {
            None
        };
        let base = repo.find_commit(base).ok()?.tree().ok()?;
        let now = repo.find_tree(git2::Oid::from_str(tree).ok()?).ok()?;
        let diff = repo.diff_tree_to_tree(Some(&base), Some(&now), None).ok()?;
        let mut update = git2::build::TreeUpdateBuilder::new();
        let mut any = false;
        for delta in diff.deltas() {
            let (old, new) = (delta.old_file(), delta.new_file());
            let path = new.path().or(old.path())?;
            let there = entry(&on_main, path).ok()?;
            if there != entry(&now, path).ok()? {
                continue;
            }
            if let Some(original) = &original {
                if there == entry(original, path).ok()? {
                    continue;
                }
            }
            if old.exists() {
                update.upsert(path, old.id(), old.mode()).ok()?;
            } else {
                update.remove(path).ok()?;
            }
            any = true;
        }
        if !any {
            return None;
        }
        Some(update.create_updated(&repo, &now).ok()?.to_string())
    })();
    Ok(landed.unwrap_or_else(|| tree.to_string()))
}

/// The git directory of the folder's repository that all of its
/// worktrees share, where its branches are, as an absolute path; none for
/// a folder that is not in a repository.
pub fn common_dir(dir: &Path) -> Option<PathBuf> {
    let repo = open(dir).ok()?;
    let common = repo.commondir();
    Some(dunce::canonicalize(common).unwrap_or_else(|_| common.to_path_buf()))
}

/// The main worktree of the repository the folder is a linked worktree
/// of, as an absolute path; none for a folder that is no linked worktree,
/// or whose repository is bare.
pub fn main_worktree(dir: &Path) -> Option<PathBuf> {
    let repo = open(dir).ok()?;
    if !repo.is_worktree() {
        return None;
    }
    let common = repo.commondir();
    let common = dunce::canonicalize(common).unwrap_or_else(|_| common.to_path_buf());
    let main = Repository::open(&common).ok()?;
    main.workdir()
        .map(|dir| dunce::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()))
}

/// The branch the folder has checked out, by its name under
/// `refs/heads/`; none for a commit checked out alone, a branch with no
/// commit yet, or a folder that is not a repository.
pub fn branch(dir: &Path) -> Option<String> {
    let repo = open(dir).ok()?;
    let head = repo.head().ok()?;
    let name = head.name().ok()?.strip_prefix("refs/heads/")?;
    head.is_branch().then(|| name.to_string())
}

/// The newest commit shared with the followed branch in start..head.
/// A squash can put it on a different line of the same history. A
/// branch rewritten onto unrelated history cannot move the base.
pub(crate) fn shared_change(
    repo: &Repository,
    head: git2::Oid,
    tip: git2::Oid,
    start: git2::Oid,
) -> Option<git2::Oid> {
    let commit = newest_shared(repo, head, tip)?;
    if commit == start {
        return None;
    }
    let common = shared(repo, start, commit);
    (!common.is_empty() && !common.contains(&commit)).then_some(commit)
}

/// The commit the change in the folder counts from, given the one it
/// began at: the newest commit the folder's branch shares with the default
/// branch of the remote its run follows, at `tip`, the newest commit known
/// there, when that commit is in the change (see [`shared_change`]),
/// otherwise the one it began at. See
/// [`crate::default_branch`] for how that commit is known. The folder's own
/// branches, local `main` among them, and its remote-tracking ones never
/// move it, so committing work or merging it into a local branch does not
/// take it out of the change.
pub fn moved_base(dir: &Path, start: Option<&str>, tip: Option<&str>) -> Option<String> {
    let start_text = start?;
    let moved = (|| -> Option<String> {
        let repo = open(dir).ok()?;
        let start = git2::Oid::from_str(start_text).ok()?;
        let head = repo.head().ok()?.peel_to_commit().ok()?.id();
        let tip = git2::Oid::from_str(tip?).ok()?;
        shared_change(&repo, head, tip, start).map(|base| base.to_string())
    })();
    Some(moved.unwrap_or_else(|| start_text.to_string()))
}

/// Adds a worktree of the project under `.claude/worktrees`, on a new
/// branch of the same name, and says where it is, absolute. The name is a
/// plain identifier, and a worktree that is already there is left alone.
/// The name itself when nothing has it, else the first of `name-2`,
/// `name-3` and so on that is free, as a path and as a branch.
pub(crate) fn free_worktree_name(project: &Path, name: &str) -> Result<String, String> {
    let taken = |candidate: &str| {
        project.join(WORKTREES).join(candidate).exists()
            || run(
                project,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    "--end-of-options",
                    &format!("refs/heads/{candidate}"),
                ],
            )
            .is_ok()
    };
    if !taken(name) {
        return Ok(name.to_string());
    }
    (2..100)
        .map(|n| format!("{name}-{n}"))
        .find(|candidate| !taken(candidate))
        .ok_or_else(|| format!("a hundred worktrees are named after {name} already"))
}

pub fn worktree_add(project: &Path, name: &str) -> Result<String, String> {
    if !plain_worktree_name(name) {
        return Err(format!(
            "{name:?} is not a name for a worktree: letters, digits, dashes and underscores"
        ));
    }
    // Without a repository there is nothing to add a worktree to.
    open(project)?;
    // The name is a wish: a worktree of that name already there, from an
    // earlier run of the same work, makes this one the next number up.
    let name = free_worktree_name(project, name)?;
    let path = project.join(WORKTREES).join(&name);
    let target = path.to_string_lossy().to_string();
    run(project, &["worktree", "add", "-b", &name, "--", &target])?;
    Ok(dunce::canonicalize(&path)
        .unwrap_or(path)
        .to_string_lossy()
        .to_string())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    /// Where it is, absolute.
    pub path: String,
    /// Its directory's name, which is also its branch's.
    pub name: String,
    /// The branch it is on, short, and empty for a tree on no branch.
    pub branch: String,
    /// True when the branch holds nothing the project's own checkout does
    /// not, so taking the tree away loses no work.
    pub merged: bool,
    /// True when something in the tree is uncommitted.
    pub dirty: bool,
}

/// The path as the window would name it, and the path itself when it
/// cannot be resolved, which is what adding a worktree answers with.
fn canonical(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Whether the project's checked-out HEAD already has everything the
/// reference does. A reference the project no longer knows holds nothing,
/// so it counts as merged.
fn merged_into_head(project: &Path, reference: &str) -> bool {
    let known = run(
        project,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            reference,
        ],
    )
    .is_ok();
    !known
        || run(
            project,
            &[
                "merge-base",
                "--is-ancestor",
                "--end-of-options",
                reference,
                "HEAD",
            ],
        )
        .is_ok()
}

#[cfg(test)]
thread_local! {
    /// How many worktrees this thread has read the status of.
    static TREES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A worktree as git lists it: its path, the commit it has checked out and
/// the branch it is on.
type Listed = (PathBuf, Option<String>, Option<String>);

/// The worktrees git knows of whose path is under the project's
/// `.claude/worktrees`, each with its path resolved.
fn made_worktrees(project: &Path) -> Result<Vec<Listed>, String> {
    // Without a repository there are no worktrees, and saying so beats
    // whatever git makes of a directory that is not there.
    open(project)?;
    // Nothing here is a caller's string: the listing takes no path, so
    // there is no positional argument for one to reach.
    let listed = run(project, &["worktree", "list", "--porcelain"])?;

    // One entry per `worktree` line, the lines under it belonging to it.
    let mut entries: Vec<Listed> = Vec::new();
    for line in listed.lines() {
        let line = line.trim_end();
        if let Some(path) = line.strip_prefix("worktree ") {
            entries.push((PathBuf::from(path), None, None));
            continue;
        }
        let Some(entry) = entries.last_mut() else {
            continue;
        };
        if let Some(head) = line.strip_prefix("HEAD ") {
            entry.1 = Some(head.to_string());
        } else if let Some(branch) = line.strip_prefix("branch ") {
            entry.2 = Some(branch.to_string());
        }
    }

    let base = canonical(&project.join(WORKTREES));
    Ok(entries
        .into_iter()
        .map(|(path, head, branch)| (canonical(&path), head, branch))
        .filter(|(path, _, _)| path.starts_with(&base))
        .collect())
}

/// Where each of the worktrees the workbench has made for the project is,
/// resolved, and nothing else about them.
pub fn worktree_paths(project: &Path) -> Result<Vec<PathBuf>, String> {
    Ok(made_worktrees(project)?
        .into_iter()
        .map(|(path, _, _)| path)
        .collect())
}

/// The worktrees the workbench has made for the project: those git knows
/// about whose path is under `.claude/worktrees`, with enough about each
/// to say whether it can go. A worktree the user made elsewhere is theirs
/// and is not listed.
///
/// With `names`, only the ones of those names, which is all that is read:
/// what is in a worktree takes a status of all of it.
pub fn worktrees(project: &Path, names: Option<&[String]>) -> Result<Vec<Worktree>, String> {
    if names.is_some_and(<[String]>::is_empty) {
        return Ok(Vec::new());
    }
    let mut trees: Vec<Worktree> = Vec::new();
    for (path, head, reference) in made_worktrees(project)? {
        let Some(name) = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .filter(|name| names.is_none_or(|names| names.contains(name)))
        else {
            continue;
        };
        #[cfg(test)]
        TREES_READ.with(|read| read.set(read.get() + 1));
        // What the tree holds is its branch, or the commit it has checked
        // out when it is on no branch.
        let reference = reference.or(head).unwrap_or_default();
        trees.push(Worktree {
            merged: reference.is_empty() || merged_into_head(project, &reference),
            // A status that cannot be read lists nothing. Git itself
            // refuses to remove a tree with work in it, so the removal is
            // guarded either way.
            dirty: status(&path)
                .map(|files| !files.is_empty())
                .unwrap_or(false),
            path: path.to_string_lossy().to_string(),
            name,
            branch: reference
                .strip_prefix("refs/heads/")
                .unwrap_or_default()
                .to_string(),
        });
    }
    trees.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(trees)
}

/// Takes a worktree of the project away, and the branch it was on with it.
/// Only one of the project's own, and only when what is in it is safe to
/// lose: work not committed, or committed and not in the project, is work
/// the user has nowhere else.
pub fn worktree_remove(project: &Path, name: &str) -> Result<(), String> {
    if !plain_worktree_name(name) {
        return Err(format!(
            "{name:?} is not a name for a worktree: letters, digits, dashes and underscores"
        ));
    }
    let tree = worktrees(project, Some(&[name.to_string()]))?
        .pop()
        .ok_or_else(|| format!("{name} is not a worktree of this project"))?;
    if tree.dirty {
        return Err(format!("{name} has uncommitted work"));
    }
    if !tree.merged {
        return Err(format!("{name} has commits the project does not"));
    }

    run(project, &["worktree", "remove", "--", &tree.path])?;
    // The tree is gone by here, which is what the call is for. A branch
    // that will not delete is left standing rather than reported as a
    // removal that did not happen.
    if !tree.branch.is_empty() {
        let _ = run(project, &["branch", "-d", "--", &tree.branch]);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// How many changes this thread hashed or listed the paths of.
        pub(crate) static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    use crate::scratch::Scratch;
    use std::io::Write as _;
    use std::process::Command;

    /// A throwaway repository. Shelling out to git rather than building one
    /// through the API keeps the fixtures readable and matches what a user's
    /// tree actually looks like.
    fn repo(name: &str) -> Scratch {
        let dir = Scratch::new(&format!("git-{name}"));

        let run = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .expect("git should be installed");
        };
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test"]);
        dir
    }

    fn write(dir: &Path, name: &str, body: &str) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn commit(dir: &Path) {
        for args in [vec!["add", "-A"], vec!["commit", "-qm", "commit"]] {
            Command::new("git")
                .args(&args)
                .current_dir(dir)
                .output()
                .unwrap();
        }
    }

    // A file in a `[id]` folder is diffed and searched by its name, not
    // read as a pattern matching `i` and `d`.
    #[test]
    fn a_path_with_pattern_characters_is_taken_literally() {
        let dir = repo("literal");
        write(&dir, "seed.txt", "seed\n");
        commit(&dir);
        write(&dir, "[id]/a.txt", "one needle\n");
        write(&dir, "i/a.txt", "two needle\nthree\n");
        let diff = diff(&dir, "[id]/a.txt").unwrap();
        let added: Vec<&str> = diff
            .lines
            .iter()
            .filter(|line| line.kind == "add")
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(added, ["one needle"]);
        let found = grep(&dir, "needle", Some(&["[id]/a.txt".to_string()])).unwrap();
        assert_eq!(found.hits.len(), 1, "{:?}", found.hits);
    }

    fn head_sha(dir: &Path) -> String {
        let out = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(dir)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    #[test]
    fn the_diff_stat_names_changed_and_untracked_files() {
        let dir = repo("diff-stat");
        assert_eq!(diff_stat(&dir), None, "no commit to stand against");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        assert_eq!(diff_stat(&dir).as_deref(), Some(""));
        write(&dir, "a.txt", "one\ntwo\n");
        write(&dir, "new.txt", "fresh\n");
        let stat = diff_stat(&dir).unwrap();
        assert!(stat.contains("a.txt | 1 +"), "{stat}");
        assert!(stat.ends_with("1 untracked: new.txt"), "{stat}");
    }

    #[test]
    fn review_targets_list_the_other_branches_and_the_recent_commits() {
        let dir = repo("review-targets");
        let git = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap();
        };
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        git(&["branch", "old"]);
        git(&["checkout", "-qb", "feature"]);
        for n in 0..3 {
            write(&dir, "a.txt", &format!("{n}\n"));
            git(&["commit", "-qam", &format!("Change {n}")]);
        }
        let targets = review_targets(&dir).unwrap();
        assert_eq!(targets.branch.as_deref(), Some("feature"));
        assert_eq!(targets.default_branch.as_deref(), Some("main"));
        let names: Vec<_> = targets.branches.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(
            names,
            ["main", "old"],
            "the default first, the current left out"
        );
        assert!(targets.branches.iter().all(|b| b.ahead == 3));
        let subjects: Vec<_> = targets.commits.iter().map(|c| c.subject.as_str()).collect();
        assert_eq!(subjects, ["Change 2", "Change 1", "Change 0", "commit"]);
        assert_eq!(targets.commits[0].sha.len(), 40);

        git(&["checkout", "-q", "--detach"]);
        let detached = review_targets(&dir).unwrap();
        assert_eq!(detached.branch, None);
        assert_eq!(detached.branches.len(), 3, "every branch, none current");
    }

    #[test]
    fn review_targets_keep_the_default_and_the_newest_branches_up_to_the_most() {
        let dir = repo("review-many");
        let git = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap();
        };
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        {
            let repo = Repository::open(&dir).unwrap();
            let tip = repo.head().unwrap().peel_to_commit().unwrap();
            for n in 0..REVIEW_BRANCHES + 2 {
                repo.branch(&format!("b{n:03}"), &tip, false).unwrap();
            }
        }
        git(&["checkout", "-qb", "feature"]);
        write(&dir, "a.txt", "two\n");
        git(&["commit", "-qam", "Two"]);
        let targets = review_targets(&dir).unwrap();
        assert_eq!(targets.branches.len(), REVIEW_BRANCHES);
        assert_eq!(targets.branches[0].name, "main");
        assert_eq!(targets.branches[1].name, "b000", "same time, by name");
        assert!(targets.branches.iter().all(|b| b.ahead == 1));
    }

    #[test]
    fn a_range_lists_and_diffs_a_branch_s_own_changes_and_a_commit_s() {
        let dir = repo("range");
        let git = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap();
        };
        write(&dir, "a.txt", "one\n");
        write(&dir, "gone.txt", "bye\n");
        commit(&dir);
        let first = head_sha(&dir);
        git(&["checkout", "-qb", "feature"]);
        write(&dir, "a.txt", "one\ntwo\n");
        git(&["commit", "-qam", "Two"]);
        let second = head_sha(&dir);
        write(&dir, "b.txt", "new\n");
        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-qm", "Three"]);
        // A later commit on main is not the branch's own.
        git(&["checkout", "-q", "main"]);
        write(&dir, "main.txt", "main\n");
        git(&["add", "-A"]);
        git(&["commit", "-qm", "Main"]);
        git(&["checkout", "-q", "feature"]);
        // A change not committed is, staged or not, as `git diff <sha>` has
        // it, but an untracked file is not.
        write(&dir, "a.txt", "one\ntwo\ndirty\n");
        write(&dir, "staged.txt", "staged\n");
        git(&["add", "staged.txt"]);
        write(&dir, "untracked.txt", "untracked\n");

        let listed = |range: &Range| -> Vec<(String, String, u32, u32)> {
            range_status(&dir, range)
                .unwrap()
                .into_iter()
                .map(|f| (f.path, f.status, f.add, f.del))
                .collect()
        };
        let base = Range::Base {
            branch: "main".into(),
        };
        assert_eq!(
            listed(&base),
            [
                ("a.txt".into(), "M".into(), 2, 0),
                ("b.txt".into(), "A".into(), 1, 0),
                ("gone.txt".into(), "D".into(), 0, 1),
                ("staged.txt".into(), "A".into(), 1, 0),
            ]
        );
        let diff = range_diff(&dir, &base, "a.txt").unwrap();
        let added: Vec<_> = diff
            .lines
            .iter()
            .filter(|l| l.kind == "add")
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(added, ["two", "dirty"]);

        let between = Range::of_rev(&format!("{first}..{second}")).unwrap();
        assert_eq!(listed(&between), [("a.txt".into(), "M".into(), 1, 0)]);
        assert_eq!(
            Range::of_rev(&format!("{first}..")).unwrap(),
            Range::Between {
                from: first.clone(),
                to: "HEAD".into()
            },
            "an end left out is the head"
        );
        assert!(Range::of_rev(&format!("{first}...{second}")).is_err());

        let commit = Range::Commit { sha: second };
        assert_eq!(listed(&commit), [("a.txt".into(), "M".into(), 1, 0)]);
        assert!(range_diff(&dir, &commit, "b.txt").unwrap().lines.is_empty());

        let root = Range::Commit { sha: first };
        assert_eq!(
            listed(&root),
            [
                ("a.txt".into(), "A".into(), 1, 0),
                ("gone.txt".into(), "A".into(), 1, 0),
            ],
            "the first commit against nothing"
        );

        assert!(range_status(&dir, &Range::Commit { sha: "f00d".into() }).is_err());
        assert!(range_diff(&dir, &base, "../a.txt").is_err());
    }

    #[test]
    fn a_range_shows_a_renamed_file_as_one_rename() {
        let dir = repo("range-rename");
        let git = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap();
        };
        let text = "one\ntwo\nthree\nfour\nfive\nsix\n";
        write(&dir, "old.txt", text);
        commit(&dir);
        git(&["mv", "old.txt", "new.txt"]);
        write(&dir, "new.txt", &format!("{text}seven\n"));
        git(&["commit", "-qam", "Move"]);
        let moved = Range::Commit {
            sha: head_sha(&dir),
        };

        let listed: Vec<_> = range_status(&dir, &moved)
            .unwrap()
            .into_iter()
            .map(|f| (f.path, f.status, f.add, f.del))
            .collect();
        assert_eq!(listed, [("new.txt".into(), "R".into(), 1, 0)]);
        let added: Vec<_> = range_diff(&dir, &moved, "new.txt")
            .unwrap()
            .lines
            .into_iter()
            .filter(|l| l.kind == "add")
            .map(|l| l.text)
            .collect();
        assert_eq!(
            added,
            ["seven"],
            "the rename's own change, not the whole file"
        );
    }

    #[test]
    fn a_branch_s_range_counts_from_its_upstream_where_that_is_ahead() {
        let dir = repo("range-upstream");
        let git = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap();
        };
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        let behind = head_sha(&dir);
        write(&dir, "upstream.txt", "merged\n");
        git(&["add", "-A"]);
        git(&["commit", "-qm", "Merged upstream"]);
        // The remote's main has the merged commit; the local main does not.
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(&["checkout", "-qb", "feature"]);
        write(&dir, "feature.txt", "mine\n");
        git(&["add", "-A"]);
        git(&["commit", "-qm", "Mine"]);
        git(&["update-ref", "refs/heads/main", &behind]);
        git(&[
            "remote",
            "add",
            "origin",
            "https://example.invalid/repo.git",
        ]);
        git(&["config", "branch.main.remote", "origin"]);
        git(&["config", "branch.main.merge", "refs/heads/main"]);

        let base = Range::Base {
            branch: "main".into(),
        };
        let paths: Vec<_> = range_status(&dir, &base)
            .unwrap()
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(paths, ["feature.txt"]);
    }

    #[test]
    fn review_targets_of_a_repository_with_no_commit_are_empty() {
        let dir = repo("review-empty");
        let targets = review_targets(&dir).unwrap();
        assert!(targets.branches.is_empty() && targets.commits.is_empty());
        assert!(review_targets(&std::env::temp_dir().join("nowhere-at-all-448")).is_err());
    }

    #[test]
    fn a_clean_tree_has_nothing_to_show() {
        let dir = repo("clean");
        write(&dir, "a.txt", "one\n");
        commit(&dir);

        assert!(status(&dir).unwrap().is_empty());
    }

    #[test]
    fn status_and_diffs_leave_stale_index_entries_untouched() {
        let dir = repo("read-only-index");
        write(&dir, "tracked", "same contents");
        commit(&dir);
        // Only the stat cache is stale. A refresh would rewrite the index.
        std::fs::File::options()
            .write(true)
            .open(dir.join("tracked"))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
            .unwrap();
        let index = dir.join(".git/index");
        let before = std::fs::read(&index).unwrap();
        assert!(status(&dir).unwrap().is_empty());
        assert_eq!(std::fs::read(&index).unwrap(), before);
        assert!(!ignored(&dir, "tracked"));
        diff(&dir, "tracked").unwrap();
        let base = Range::Base {
            branch: "main".into(),
        };
        assert!(range_status(&dir, &base).unwrap().is_empty());
        assert_eq!(list_files(&dir).unwrap(), ["tracked"]);
        assert_eq!(diff_stat(&dir).unwrap(), "");
        assert_eq!(std::fs::read(index).unwrap(), before);
    }

    #[test]
    fn reports_a_modified_file_with_its_line_counts() {
        let dir = repo("modified");
        write(&dir, "a.txt", "one\ntwo\nthree\n");
        commit(&dir);
        write(&dir, "a.txt", "one\nTWO\nthree\nfour\n");

        let files = status(&dir).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "a.txt");
        assert_eq!(files[0].status, "M");
        assert_eq!(files[0].add, 2, "the changed line and the new one");
        assert_eq!(files[0].del, 1);
    }

    #[test]
    fn reports_an_untracked_file_as_added() {
        let dir = repo("untracked");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        write(&dir, "new.txt", "fresh\n");

        let files = status(&dir).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "new.txt");
        assert_eq!(files[0].status, "A");
    }

    #[test]
    fn counts_a_folder_of_hundreds_of_new_files_each_as_its_own() {
        let dir = repo("untracked-many");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        let many = COUNT_ALONE * 5 + 3;
        for at in 0..many {
            let name = format!("shots/set{}/frame{at:04}.txt", at % 7);
            write(&dir, &name, &"line\n".repeat(at % 11 + 1));
        }
        write(&dir, "shots/picture.png", "\u{0}\u{0}binary");

        let files = status(&dir).unwrap();
        assert_eq!(files.len(), many + 1);
        for file in &files {
            assert_eq!(file.status, "A", "{}", file.path);
            if file.path == "shots/picture.png" {
                assert!(file.binary);
                continue;
            }
            let at: usize = file.path[file.path.len() - 8..file.path.len() - 4]
                .parse()
                .unwrap();
            assert_eq!(
                (file.add, file.del, file.binary),
                ((at % 11 + 1) as u32, 0, false),
                "{}",
                file.path
            );
        }
    }

    #[test]
    fn counts_a_new_file_again_once_it_changes() {
        let dir = repo("untracked-recount");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        write(&dir, "new.txt", "one\ntwo\n");
        let first = status(&dir).unwrap();
        assert_eq!(first[0].add, 2);
        // Read from what was kept, the file unchanged.
        assert_eq!(status(&dir).unwrap()[0].add, 2);

        write(&dir, "new.txt", "one\ntwo\nthree\nfour\n");
        assert_eq!(status(&dir).unwrap()[0].add, 4);
    }

    // The verdict of the diff attribute is kept per file, and follows a
    // change to the attributes of the folders above it.
    #[test]
    fn a_new_file_follows_a_change_to_its_attributes() {
        let dir = repo("untracked-attributes");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        write(&dir, "new/deep/x.dat", "one\ntwo\n");
        let counts = |dir: &Path| {
            let file = status(dir).unwrap();
            let file = file
                .iter()
                .find(|file| file.path == "new/deep/x.dat")
                .unwrap();
            (file.add, file.binary)
        };
        assert_eq!(counts(&dir), (2, false));
        write(&dir, "new/.gitattributes", "*.dat binary\n");
        assert_eq!(counts(&dir), (0, true));
        std::fs::remove_file(dir.join("new/.gitattributes")).unwrap();
        assert_eq!(counts(&dir), (2, false));
        std::fs::write(dir.join(".git/info/attributes"), "*.dat -diff\n").unwrap();
        assert_eq!(counts(&dir), (0, true));
    }

    // Read once for both, the status and listing are what each reads on
    // its own, and a file moved into a new folder is still a rename.
    #[test]
    fn the_status_and_listing_read_together_match_their_own_reads() {
        let dir = repo("read-together");
        write(&dir, "moved.txt", &"a line\n".repeat(20));
        write(&dir, "kept.txt", "one\n");
        commit(&dir);
        for n in 0..40 {
            write(&dir, &format!("v2/f{}/n{n}.md", n % 4), "a\nb\n");
        }
        let together = read_until(&dir, &|| false, true).unwrap();
        assert_eq!(together.files.unwrap(), list_files(&dir).unwrap());
        let paths = |files: &[ChangedFile]| -> Vec<(String, String)> {
            files
                .iter()
                .map(|file| (file.path.clone(), file.status.clone()))
                .collect()
        };
        assert_eq!(together.status.len(), 40);

        std::fs::rename(dir.join("moved.txt"), dir.join("v2/f0/moved.txt")).unwrap();
        let repo = Repository::open(&*dir).unwrap();
        let mut options = read_status_options();
        options
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .renames_head_to_index(true)
            .renames_index_to_workdir(true);
        let walked = repo.statuses(Some(&mut options)).unwrap().len();
        let together = read_until(&dir, &|| false, true).unwrap();
        assert_eq!(together.status.len(), walked);
        assert_eq!(paths(&together.status), paths(&status(&dir).unwrap()));
        assert!(together.status.iter().any(|file| file.status == "R"));
        assert_eq!(together.files.unwrap(), list_files(&dir).unwrap());
    }

    // A file gone from the tree has git walk the untracked folders once
    // for it, not on every read; a file moved into one stays a rename
    // while it is there, and is walked for again once it is not.
    #[test]
    fn a_file_gone_walks_the_untracked_folders_once() {
        let dir = repo("gone-once");
        write(&dir, "moved.txt", &"a line\n".repeat(20));
        write(&dir, "gone.txt", "one\n");
        write(&dir, "kept.txt", &"another line\n".repeat(20));
        commit(&dir);
        for n in 0..8 {
            write(&dir, &format!("v2/f/n{n}.md"), "a\n");
        }
        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        // A rename between tracked paths beside it is paired without the
        // walk, and does not keep bringing the walk back.
        std::fs::rename(dir.join("kept.txt"), dir.join("renamed.txt")).unwrap();
        let walks = || WALKS.with(std::cell::Cell::get);
        let paths = |files: &[ChangedFile]| -> Vec<(String, String)> {
            files
                .iter()
                .map(|file| (file.path.clone(), file.status.clone()))
                .collect()
        };
        let before = walks();
        let first = status(&dir).unwrap();
        assert_eq!(walks(), before + 1);
        assert!(first
            .iter()
            .any(|file| file.status == "R" && file.path == "kept.txt"));
        assert_eq!(paths(&status(&dir).unwrap()), paths(&first));
        assert_eq!(walks(), before + 1);

        std::fs::rename(dir.join("moved.txt"), dir.join("v2/f/moved.txt")).unwrap();
        let walked = status(&dir).unwrap();
        assert_eq!(walks(), before + 2);
        assert!(walked.iter().any(|file| file.status == "R"), "{walked:?}");
        assert_eq!(paths(&status(&dir).unwrap()), paths(&walked));
        assert_eq!(walks(), before + 2);

        std::fs::remove_file(dir.join("v2/f/moved.txt")).unwrap();
        let gone = status(&dir).unwrap();
        assert_eq!(walks(), before + 3);
        assert!(gone
            .iter()
            .any(|file| file.path == "moved.txt" && file.status == "D"));
    }

    #[test]
    fn counts_untracked_files_as_libgit2_diffs_them() {
        let dir = repo("untracked-counts");
        write(&dir, ".gitattributes", "*.dat binary\n*.dt diff\n");
        commit(&dir);
        write(&dir, "ends.txt", "one\ntwo\n");
        write(&dir, "open.txt", "one\ntwo");
        write(&dir, "empty.txt", "");
        write(&dir, "blank.txt", "\n\n\n");
        write(&dir, "marked.dat", "text, but marked binary\n");
        write(&dir, "deep/er/nested.md", "# a\n\nb\n");
        let mut late = vec![b'x'; BINARY_PROBE + 10];
        late.push(0);
        std::fs::write(dir.join("late-nul.txt"), &late).unwrap();
        std::fs::write(
            dir.join("shot.png"),
            [0x89, b'P', b'N', b'G', 0, 1, 2, b'\n'],
        )
        .unwrap();
        write(&dir, "forced.dt", "a\0b\nc\n");
        // Windows allows no `*` or `?` in a file's name.
        let glob = if cfg!(windows) {
            "a[1].txt"
        } else {
            "a[1]*?.txt"
        };
        write(&dir, glob, "glob\ncharacters\n");
        // Text to well past the probe, then sparse to just over the size
        // libgit2 reads.
        let large = std::fs::File::create(dir.join("large.log")).unwrap();
        (&large)
            .write_all(&b"line\n".repeat(4 * BINARY_PROBE))
            .unwrap();
        large.set_len(MAX_TEXT + 1).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("ends.txt", dir.join("link")).unwrap();
        let expected = if cfg!(unix) { 12 } else { 11 };

        let files = status(&dir).unwrap();
        let repo = Repository::open(&*dir).unwrap();
        let libgit2 = line_counts(&repo, files.iter().map(|file| file.path.as_str()));
        assert_eq!(files.len(), expected);
        for file in &files {
            assert_eq!(file.status, "A", "{}", file.path);
            let (add, del, binary) = libgit2.get(&file.path).copied().unwrap_or_default();
            assert_eq!(
                (file.add, file.del, file.binary),
                (add, del, binary),
                "{}",
                file.path
            );
        }
    }

    /// Reads from an endless stream and keeps count of what it handed out.
    struct Counted<R> {
        inner: R,
        read: usize,
    }

    impl<R: Read> Read for Counted<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let read = self.inner.read(buf)?;
            self.read += read;
            Ok(read)
        }
    }

    #[test]
    fn reads_no_further_into_a_binary_file_than_it_takes_to_call_it_binary() {
        let mut stream = Counted {
            inner: std::io::repeat(0).take(1 << 30),
            read: 0,
        };

        assert_eq!(added_lines(&mut stream, true), None);
        assert!(stream.read <= BINARY_PROBE, "read {} bytes", stream.read);
    }

    #[test]
    fn reports_a_deleted_file() {
        let dir = repo("deleted");
        write(&dir, "gone.txt", "bye\n");
        commit(&dir);
        std::fs::remove_file(dir.join("gone.txt")).unwrap();

        let files = status(&dir).unwrap();
        assert_eq!(files[0].status, "D");
    }

    #[test]
    fn respects_gitignore() {
        let dir = repo("ignored");
        write(&dir, ".gitignore", "secret.txt\n");
        commit(&dir);
        write(&dir, "secret.txt", "shh\n");

        assert!(status(&dir).unwrap().iter().all(|f| f.path != "secret.txt"));
        assert!(list_files(&dir).unwrap().iter().all(|p| p != "secret.txt"));
    }

    #[test]
    fn sorts_by_path_so_the_tree_is_stable() {
        let dir = repo("sorted");
        write(&dir, "a.txt", "x\n");
        commit(&dir);
        write(&dir, "z.txt", "z\n");
        write(&dir, "b.txt", "b\n");

        let paths: Vec<String> = status(&dir).unwrap().into_iter().map(|f| f.path).collect();
        assert_eq!(paths, vec!["b.txt", "z.txt"]);
    }

    #[test]
    fn produces_a_readable_diff() {
        let dir = repo("diff");
        write(&dir, "a.txt", "one\ntwo\n");
        commit(&dir);
        write(&dir, "a.txt", "one\nTWO\n");

        let result = diff(&dir, "a.txt").unwrap();
        assert!(!result.binary);
        assert!(result.lines.iter().any(|l| l.kind == "hunk"));

        let added: Vec<&DiffLine> = result.lines.iter().filter(|l| l.kind == "add").collect();
        let removed: Vec<&DiffLine> = result.lines.iter().filter(|l| l.kind == "del").collect();
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].text, "TWO");
        assert_eq!(removed[0].text, "two");
    }

    #[test]
    fn diff_lines_carry_both_line_numbers() {
        let dir = repo("linenos");
        write(&dir, "a.txt", "one\ntwo\n");
        commit(&dir);
        write(&dir, "a.txt", "one\nTWO\n");

        let result = diff(&dir, "a.txt").unwrap();
        let context = result.lines.iter().find(|l| l.kind == "ctx").unwrap();
        assert_eq!(context.old, Some(1));
        assert_eq!(context.new, Some(1));

        let added = result.lines.iter().find(|l| l.kind == "add").unwrap();
        assert_eq!(added.old, None, "an addition has no old line");
        assert_eq!(added.new, Some(2));
    }

    #[test]
    fn diffs_an_untracked_file_as_all_additions() {
        let dir = repo("newdiff");
        write(&dir, "a.txt", "x\n");
        commit(&dir);
        write(&dir, "new.txt", "alpha\nbeta\n");

        let result = diff(&dir, "new.txt").unwrap();
        assert!(result.lines.iter().filter(|l| l.kind == "add").count() >= 2);
        assert!(result.lines.iter().all(|l| l.kind != "del"));
    }

    #[test]
    fn diffs_a_file_in_a_commit_and_across_a_range() {
        let dir = repo("revdiff");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        let first = git(&dir, &["rev-parse", "HEAD"]);
        write(&dir, "a.txt", "one\ntwo\n");
        commit(&dir);
        write(&dir, "a.txt", "one\ntwo\nthree\n");
        commit(&dir);

        // Committed, so nothing against the last commit.
        assert!(diff(&dir, "a.txt").unwrap().lines.is_empty());

        let added = |rev: &str| -> Vec<String> {
            range_diff(&dir, &Range::of_rev(rev).unwrap(), "a.txt")
                .unwrap()
                .lines
                .into_iter()
                .filter(|l| l.kind == "add")
                .map(|l| l.text)
                .collect()
        };
        assert_eq!(added("HEAD"), ["three"]);
        assert_eq!(added(&format!("{first}..HEAD")), ["two", "three"]);
        // A root commit is diffed against nothing.
        assert_eq!(added(&first), ["one"]);
        assert!(range_diff(&dir, &Range::of_rev("no-such-branch").unwrap(), "a.txt").is_err());
    }

    #[test]
    fn names_the_worktree_a_file_is_in() {
        let dir = repo("repository-of");
        write(&dir, "src/a.txt", "x\n");
        commit(&dir);
        let tree = worktree_add(&dir, "side").unwrap();

        let of = |path: &Path| repository_of(path).map(|p| p.canonicalize().unwrap());
        let canonical = |path: &Path| Some(path.canonicalize().unwrap());
        assert_eq!(of(&dir.join("src/a.txt")), canonical(&dir));
        assert_eq!(
            of(&Path::new(&tree).join("src/a.txt")),
            canonical(Path::new(&tree))
        );
        assert_eq!(repository_of(Path::new("/")), None);
    }

    #[test]
    fn calls_a_binary_file_binary_rather_than_rendering_it() {
        let dir = repo("binary");
        write(&dir, "a.txt", "x\n");
        commit(&dir);
        std::fs::write(dir.join("blob.bin"), [0u8, 1, 2, 0, 3]).unwrap();

        assert!(content(&dir, "blob.bin").unwrap().binary);
    }

    #[test]
    fn refuses_to_read_outside_the_worktree() {
        let dir = repo("escape");
        write(&dir, "a.txt", "x\n");
        commit(&dir);

        assert!(content(&dir, "../etc/passwd").is_err());
        assert!(content(&dir, "/etc/passwd").is_err());
        assert!(content(&dir, "src/../../a.txt").is_err());
        assert!(content(&dir, "").is_err());
        assert!(content(&dir, "./a.txt").is_ok());
    }

    #[test]
    fn counts_lines_for_several_files_at_once() {
        let dir = repo("several");
        write(&dir, "a.txt", "one\n");
        write(&dir, "b.txt", "one\ntwo\n");
        commit(&dir);
        write(&dir, "a.txt", "one\ntwo\nthree\n");
        write(&dir, "b.txt", "one\n");
        write(&dir, "c.txt", "fresh\n");

        let files = status(&dir).unwrap();
        let find = |name: &str| files.iter().find(|f| f.path == name).unwrap();
        assert_eq!((find("a.txt").add, find("a.txt").del), (2, 0));
        assert_eq!((find("b.txt").add, find("b.txt").del), (0, 1));
        assert_eq!((find("c.txt").add, find("c.txt").del), (1, 0));
    }

    #[test]
    fn reads_file_content() {
        let dir = repo("content");
        write(&dir, "a.txt", "one\ntwo\nthree\n");
        commit(&dir);

        let result = content(&dir, "a.txt").unwrap();
        assert_eq!(result.lines, vec!["one", "two", "three"]);
        assert!(!result.truncated);
    }

    #[test]
    fn truncates_a_very_long_file_rather_than_crawling() {
        let dir = repo("long");
        let body: String = (0..MAX_CONTENT_LINES + 500)
            .map(|i| format!("line {i}\n"))
            .collect();
        write(&dir, "long.txt", &body);
        commit(&dir);

        let result = content(&dir, "long.txt").unwrap();
        assert_eq!(result.lines.len(), MAX_CONTENT_LINES);
        assert!(result.truncated);
    }

    #[test]
    fn lists_tracked_and_untracked_files_together() {
        let dir = repo("listing");
        write(&dir, "src/a.rs", "x\n");
        commit(&dir);
        write(&dir, "src/b.rs", "y\n");

        let files = list_files(&dir).unwrap();
        assert!(files.contains(&"src/a.rs".to_string()));
        assert!(files.contains(&"src/b.rs".to_string()));
    }

    #[test]
    fn works_from_a_subdirectory_of_the_repository() {
        let dir = repo("subdir");
        write(&dir, "src/deep/a.txt", "one\n");
        commit(&dir);
        write(&dir, "src/deep/a.txt", "two\n");

        // Paths stay relative to the worktree root, not to where you looked.
        let files = status(&dir.join("src/deep")).unwrap();
        assert_eq!(files[0].path, "src/deep/a.txt");
    }

    // A worktree under the project is a repository of its own, which git
    // reports as one directory rather than the files inside it. A directory
    // is not something the pane can show, so it is not a change.
    #[test]
    fn a_worktree_under_the_project_is_not_a_changed_file() {
        let dir = repo("worktree-status");
        write(&dir, "a.txt", "one\n");
        commit(&dir);

        let tree = worktree_add(&dir, "feature").unwrap();
        write(Path::new(&tree), "b.txt", "two\n");

        assert!(status(&dir).unwrap().is_empty(), "{:?}", status(&dir));
        assert!(!list_files(&dir)
            .unwrap()
            .iter()
            .any(|path| path.contains("worktrees")));

        // The worktree's own changes are its own to show.
        let inside = status(Path::new(&tree)).unwrap();
        assert_eq!(inside.len(), 1);
        assert_eq!(inside[0].path, "b.txt");
    }

    #[test]
    fn status_refuses_formats_that_comparisons_cannot_read() {
        for (objects, refs, extension) in [
            (
                git2::ObjectFormat::Sha256,
                git2::RefFormat::Files,
                "objectformat",
            ),
            (
                git2::ObjectFormat::Sha1,
                git2::RefFormat::Reftable,
                "refstorage",
            ),
        ] {
            let dir = Scratch::new("unsupported-format");
            let mut options = git2::RepositoryInitOptions::new();
            options
                .external_template(false)
                .object_format(objects)
                .ref_format(refs);
            Repository::init_opts(&*dir, &options).unwrap();
            let nested = dir.join("nested");
            std::fs::create_dir(&nested).unwrap();
            assert_eq!(
                status(&nested).unwrap_err(),
                format!("not a git repository: unsupported extension name extensions.{extension}")
            );
        }
    }

    #[test]
    fn says_plainly_when_there_is_no_repository() {
        let dir = Scratch::new("git-none");
        // A temp directory can sit inside someone's repository, so only assert
        // on the error when discovery genuinely finds nothing.
        if let Err(message) = status(&dir) {
            assert!(message.contains("not a git repository"), "{message}");
        }
    }

    #[test]
    fn finds_lines_by_text_across_tracked_and_untracked_files() {
        let dir = repo("grep");
        write(&dir, "src/lib.rs", "fn handle_client() {}\nfn other() {}\n");
        commit(&dir);
        write(&dir, "notes.md", "call handle_client twice\n");
        write(&dir, "image.bin", "\0\0handle_client\0");

        let found = grep(&dir, "Handle_Client", None).unwrap();
        assert!(!found.truncated);
        let mut where_: Vec<(String, u32)> = found
            .hits
            .iter()
            .map(|h| (h.path.clone(), h.line))
            .collect();
        where_.sort();
        assert_eq!(
            where_,
            [("notes.md".to_string(), 1), ("src/lib.rs".to_string(), 1)]
        );
        assert_eq!(
            found
                .hits
                .iter()
                .find(|h| h.path == "src/lib.rs")
                .unwrap()
                .text,
            "fn handle_client() {}"
        );
    }

    #[test]
    fn narrows_to_the_given_files() {
        let dir = repo("grep-scope");
        write(&dir, "a.rs", "needle\n");
        write(&dir, "b.rs", "needle\n");
        commit(&dir);
        let found = grep(&dir, "needle", Some(&["b.rs".to_string()])).unwrap();
        assert_eq!(found.hits.len(), 1);
        assert_eq!(found.hits[0].path, "b.rs");
        assert!(grep(&dir, "needle", Some(&[])).unwrap().hits.is_empty());
    }

    #[test]
    fn nothing_matched_is_an_empty_list_not_an_error() {
        let dir = repo("grep-none");
        write(&dir, "a.rs", "fn main() {}\n");
        commit(&dir);
        assert!(grep(&dir, "zzz-not-here", None).unwrap().hits.is_empty());
        assert!(grep(&dir, "   ", None).unwrap().hits.is_empty());
    }

    #[test]
    fn adds_a_worktree_under_the_project_on_a_branch_of_its_own() {
        let dir = repo("worktree");
        write(&dir, "a.txt", "one\n");
        commit(&dir);

        let path = worktree_add(&dir, "review-42").unwrap();
        assert!(path
            .replace('\\', "/")
            .ends_with(".claude/worktrees/review-42"));
        assert!(Path::new(&path).is_absolute());
        assert!(Path::new(&path).join("a.txt").is_file());
        let branches = Command::new("git")
            .args(["branch", "--list", "review-42"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&branches.stdout).contains("review-42"));

        // The same name again is the next number up, as a path and a branch.
        let again = worktree_add(&dir, "review-42").unwrap();
        assert!(
            again
                .replace('\\', "/")
                .ends_with(".claude/worktrees/review-42-2"),
            "{again}"
        );
        let third = worktree_add(&dir, "review-42").unwrap();
        assert!(third.ends_with("review-42-3"), "{third}");
    }

    #[test]
    fn a_made_worktree_names_the_branch_it_was_made_on() {
        let dir = repo("made-branch");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        let path = worktree_add(&dir, "fix-login").unwrap();
        assert_eq!(
            made_branch(&dir, Path::new(&path)).as_deref(),
            Some("fix-login")
        );
        let again = worktree_add(&dir, "fix-login").unwrap();
        assert_eq!(
            made_branch(&dir, Path::new(&again)).as_deref(),
            Some("fix-login-2")
        );
        // The project itself, a folder inside a worktree and one that is
        // not there name no branch.
        assert_eq!(made_branch(&dir, &dir), None);
        std::fs::create_dir_all(Path::new(&path).join("src")).unwrap();
        assert_eq!(made_branch(&dir, &Path::new(&path).join("src")), None);
        assert_eq!(made_branch(&dir, &dir.join(WORKTREES).join("gone")), None);
    }

    #[test]
    fn refuses_a_worktree_name_that_is_not_a_plain_one() {
        let dir = repo("worktree-names");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        for name in ["../escape", "one/two", "-b", "", "with space", "quote\"d"] {
            let refused = worktree_add(&dir, name).unwrap_err();
            assert!(
                refused.contains("is not a name for a worktree"),
                "{name}: {refused}"
            );
        }
        assert!(!dir.join(".claude").exists());
    }

    #[test]
    fn a_directory_that_is_no_repository_says_so() {
        let dir = Scratch::new("git-worktree-bare");
        let refused = worktree_add(&dir, "review").unwrap_err();
        assert!(refused.contains("not a git repository"), "{refused}");
    }

    /// Runs git in a directory and hands back what it said, for the parts
    /// of a fixture the helpers above do not cover.
    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    #[test]
    fn a_loose_commit_is_the_same_each_time_unsigned_and_on_no_branch() {
        let dir = repo("loose-commit");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        git(&dir, &["config", "commit.gpgSign", "true"]);
        git(&dir, &["config", "gpg.program", "false"]);
        let parent = head(&dir).unwrap();
        write(&dir, "a.txt", "two\n");
        let tree = tree_hash(&dir).unwrap();

        let made = loose_commit(&dir, &tree, &parent).unwrap();
        assert_eq!(loose_commit(&dir, &tree, &parent).unwrap(), made);
        assert_eq!(git(&dir, &["rev-parse", &format!("{made}^{{tree}}")]), tree);
        assert_eq!(git(&dir, &["rev-parse", &format!("{made}^")]), parent);
        assert!(!git(&dir, &["cat-file", "commit", &made]).contains("gpgsig"));
        assert_eq!(head(&dir).unwrap(), parent, "the branch stays where it was");
        assert!(git(&dir, &["branch", "--contains", &made]).is_empty());

        assert!(loose_commit(&dir, "--all", &parent).is_err());
        assert!(loose_commit(&dir, &tree, "").is_err());
    }

    #[test]
    fn lists_the_worktrees_it_made_and_nothing_else() {
        let dir = repo("worktree-list");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        worktree_add(&dir, "review").unwrap();
        // One the user made somewhere else is theirs, not the workbench's.
        let elsewhere = dir.join("aside");
        git(
            &dir,
            &[
                "worktree",
                "add",
                "-b",
                "aside",
                "--",
                &elsewhere.to_string_lossy(),
            ],
        );

        let trees = worktrees(&dir, None).unwrap();
        assert_eq!(trees.len(), 1, "{trees:?}");
        assert_eq!(trees[0].name, "review");
        assert_eq!(trees[0].branch, "review");
        assert!(Path::new(&trees[0].path).is_absolute());
        assert!(trees[0]
            .path
            .replace('\\', "/")
            .ends_with(".claude/worktrees/review"));
        assert!(trees[0].merged, "a fresh worktree is where the project is");
        assert!(!trees[0].dirty);
    }

    #[test]
    fn reads_only_the_worktrees_asked_for() {
        let dir = repo("worktree-named");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        for name in ["one", "two", "three"] {
            worktree_add(&dir, name).unwrap();
        }
        let read = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
            let before = TREES_READ.get();
            let trees = worktrees(&dir, Some(&names)).unwrap();
            let found: Vec<String> = trees.into_iter().map(|tree| tree.name).collect();
            (found, TREES_READ.get() - before)
        };
        assert_eq!(read(&["two"]), (vec!["two".to_string()], 1));
        assert_eq!(read(&["gone"]), (vec![], 0));
        assert_eq!(read(&[]), (vec![], 0));

        let before = TREES_READ.get();
        worktree_remove(&dir, "three").unwrap();
        assert_eq!(TREES_READ.get() - before, 1, "a removal reads its own");
        assert_eq!(worktrees(&dir, None).unwrap().len(), 2);
    }

    #[test]
    fn a_worktree_with_commits_of_its_own_stays_until_they_are_merged() {
        let dir = repo("worktree-unmerged");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        let path = PathBuf::from(worktree_add(&dir, "work").unwrap());
        write(&path, "b.txt", "two\n");
        commit(&path);

        let trees = worktrees(&dir, None).unwrap();
        assert!(!trees[0].merged);
        assert!(!trees[0].dirty);
        let refused = worktree_remove(&dir, "work").unwrap_err();
        assert!(
            refused.contains("has commits the project does not"),
            "{refused}"
        );
        assert!(path.exists());

        git(&dir, &["merge", "-q", "--no-edit", "work"]);
        assert!(worktrees(&dir, None).unwrap()[0].merged);
        worktree_remove(&dir, "work").unwrap();
        assert!(!path.exists(), "the tree is gone");
        assert!(worktrees(&dir, None).unwrap().is_empty());
        let branches = git(&dir, &["branch", "--list", "work"]);
        assert!(branches.is_empty(), "the branch is gone too: {branches}");
    }

    #[test]
    fn a_worktree_with_uncommitted_work_stays() {
        let dir = repo("worktree-dirty");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        let path = PathBuf::from(worktree_add(&dir, "busy").unwrap());
        write(&path, "a.txt", "changed\n");

        let trees = worktrees(&dir, None).unwrap();
        assert!(trees[0].dirty);
        assert!(trees[0].merged, "it has committed nothing");
        let refused = worktree_remove(&dir, "busy").unwrap_err();
        assert!(refused.contains("has uncommitted work"), "{refused}");
        assert!(path.exists());
    }

    #[test]
    fn removes_only_a_worktree_of_the_project_under_a_plain_name() {
        let dir = repo("worktree-remove-names");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        worktree_add(&dir, "review").unwrap();

        for name in ["../escape", "one/two", "-f", ""] {
            let refused = worktree_remove(&dir, name).unwrap_err();
            assert!(
                refused.contains("is not a name for a worktree"),
                "{name}: {refused}"
            );
        }
        let missing = worktree_remove(&dir, "nothing").unwrap_err();
        assert!(
            missing.contains("is not a worktree of this project"),
            "{missing}"
        );
        assert_eq!(worktrees(&dir, None).unwrap().len(), 1);
    }

    #[test]
    fn cuts_a_flood_of_hits_and_says_so() {
        let dir = repo("grep-cap");
        let body: String = (0..(GREP_CAP + 20))
            .map(|i| format!("common line {i}\n"))
            .collect();
        write(&dir, "big.txt", &body);
        commit(&dir);
        let found = grep(&dir, "common", None).unwrap();
        assert_eq!(found.hits.len(), GREP_CAP);
        assert!(found.truncated);
    }

    #[test]
    fn the_tree_hash_follows_the_files_and_leaves_the_index_alone() {
        let dir = repo("tree-hash");
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        let clean = tree_hash(&dir).unwrap();
        let committed = run(&dir, &["rev-parse", "HEAD^{tree}"]).unwrap();
        assert_eq!(clean, committed);

        write(&dir, "b.txt", "new\n");
        let untracked = tree_hash(&dir).unwrap();
        assert_ne!(untracked, clean);
        assert_eq!(tree_hash(&dir).unwrap(), untracked);
        // The folder's own index holds nothing of it.
        assert_eq!(run(&dir, &["diff", "--cached", "--name-only"]).unwrap(), "");
        let git_dir = dir.join(".git");
        let left: Vec<_> = std::fs::read_dir(&git_dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("chord-index")
            })
            .collect();
        assert!(left.is_empty());

        // Ignored files are not part of it.
        write(&dir, ".gitignore", "out/\n");
        let ignoring = tree_hash(&dir).unwrap();
        write(&dir, "out/built.txt", "x\n");
        assert_eq!(tree_hash(&dir).unwrap(), ignoring);

        // A commit of the same files keeps the hash.
        commit(&dir);
        assert_eq!(tree_hash(&dir).unwrap(), ignoring);
    }

    /// The tree of the folder's files as an index made from nothing holds
    /// them, every file read afresh.
    fn fresh_tree(dir: &Path) -> String {
        let index = dir.join(".git").join("fresh-index");
        let in_fresh = |args: &[&str]| {
            let output = Command::new("git")
                .args(args)
                .env("GIT_INDEX_FILE", &index)
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(output.status.success());
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        };
        in_fresh(&["add", "--all"]);
        let tree = in_fresh(&["write-tree"]);
        std::fs::remove_file(&index).unwrap();
        tree
    }

    #[test]
    fn a_file_changed_in_the_second_the_index_was_written_changes_the_tree_hash() {
        let dir = repo("tree-racy");
        // Stat data compared in whole seconds, as a git built without
        // sub-second times compares it, and without the change time, which
        // cannot be set.
        run(&dir, &["config", "core.checkStat", "minimal"]).unwrap();
        run(&dir, &["config", "core.trustctime", "false"]).unwrap();
        // The file, its rewrite and the index all carry one time, long past,
        // so the entry's stat data matches the rewritten file and only the
        // index's own time tells git to read it.
        let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let at_then = |name: &str| {
            std::fs::File::options()
                .write(true)
                .open(dir.join(name))
                .unwrap()
                .set_modified(then)
                .unwrap();
        };
        write(&dir, "a.txt", "one\n");
        at_then("a.txt");
        commit(&dir);
        write(&dir, "a.txt", "two\n");
        at_then("a.txt");
        at_then(".git/index");
        assert_eq!(tree_hash(&dir).unwrap(), fresh_tree(&dir));
    }

    #[test]
    fn a_file_the_index_says_is_unchanged_still_changes_the_tree_hash() {
        let dir = repo("tree-marked");
        write(&dir, "a.txt", "one\n");
        write(&dir, "b.txt", "one\n");
        commit(&dir);
        let clean = tree_hash(&dir).unwrap();
        run(&dir, &["update-index", "--assume-unchanged", "a.txt"]).unwrap();
        run(&dir, &["update-index", "--skip-worktree", "b.txt"]).unwrap();
        write(&dir, "a.txt", "two\n");
        let edited = tree_hash(&dir).unwrap();
        assert_ne!(edited, clean);
        write(&dir, "b.txt", "two\n");
        assert_ne!(tree_hash(&dir).unwrap(), edited);
        // One a sparse checkout left out stays as committed.
        std::fs::remove_file(dir.join("b.txt")).unwrap();
        assert_eq!(tree_hash(&dir).unwrap(), edited);
    }

    #[test]
    fn a_folder_before_its_first_commit_has_a_tree_and_every_path_changed() {
        let dir = repo("tree-first");
        assert_eq!(head(&dir), None);
        write(&dir, "src/a.rs", "fn a() {}\n");
        let tree = tree_hash(&dir).unwrap();
        assert_eq!(
            changed_paths(&dir, "", None, &tree).unwrap(),
            vec!["src/a.rs"]
        );
    }

    #[test]
    fn the_changed_paths_are_those_since_a_commit_renames_by_both_names() {
        let dir = repo("changed-paths");
        write(&dir, "keep.txt", "same\n");
        write(&dir, "old name.txt", "moved\n");
        commit(&dir);
        let since = head(&dir).unwrap();
        std::fs::rename(dir.join("old name.txt"), dir.join("new name.txt")).unwrap();
        write(&dir, "infra/main.tf", "x\n");
        let tree = tree_hash(&dir).unwrap();
        let mut paths = changed_paths(&dir, "", Some(&since), &tree).unwrap();
        paths.sort();
        assert_eq!(paths, vec!["infra/main.tf", "new name.txt", "old name.txt"]);
    }

    #[test]
    fn the_changed_paths_are_measured_from_the_folder_named() {
        let dir = repo("changed-from");
        write(&dir, "apps/web/keep.txt", "same\n");
        commit(&dir);
        let since = head(&dir).unwrap();
        write(&dir, "apps/web/infra/main.tf", "x\n");
        write(&dir, "apps/api/a.rs", "x\n");
        let web = dir.join("apps/web");
        assert_eq!(prefix(&web).unwrap(), "apps/web/");
        let tree = tree_hash(&web).unwrap();
        assert_eq!(tree, tree_hash(&dir).unwrap());
        let mut paths = changed_paths(&web, "apps/web/", Some(&since), &tree).unwrap();
        paths.sort();
        assert_eq!(paths, vec!["../api/a.rs", "infra/main.tf"]);
        let mut every = changed_paths(&web, "apps/web/", None, &tree).unwrap();
        every.sort();
        assert_eq!(every, vec!["../api/a.rs", "infra/main.tf", "keep.txt"]);
    }

    /// A commit on `parent` with `files` written over its own, by its id.
    fn commit_on(dir: &Path, parent: &str, files: &[(&str, &str)]) -> String {
        git(dir, &["checkout", "-q", "--detach", parent]);
        for (name, body) in files {
            write(dir, name, body);
        }
        commit(dir);
        head(dir).unwrap()
    }

    /// The hash of the change from the commit `since` to the commit `to`,
    /// for work that began at `start`.
    fn change(dir: &Path, start: &str, since: &str, to: &str) -> String {
        let tree = git(dir, &["rev-parse", &format!("{to}^{{tree}}")]);
        change_hash(dir, Some(start), Some(since), &tree).unwrap()
    }

    /// A repository whose first commit holds `body` as `src/lib.rs`.
    fn begun(name: &str, body: &str) -> (Scratch, String) {
        let dir = repo(name);
        write(&dir, "src/lib.rs", body);
        commit(&dir);
        let start = head(&dir).unwrap();
        (dir, start)
    }

    const GUARDED: &str = "fn delete_user(user: &User) {\n    require_admin(user);\n    delete(user);\n}\n\nfn list_users(user: &User) {\n    require_admin(user);\n    list();\n}\n";

    #[test]
    fn the_same_line_taken_out_of_another_place_is_another_change() {
        let (dir, start) = begun("change-removed-copy", GUARDED);
        let unguarded = |function: &str| {
            GUARDED.replacen(
                &format!("{function}(user: &User) {{\n    require_admin(user);\n"),
                &format!("{function}(user: &User) {{\n"),
                1,
            )
        };
        let listing = commit_on(&dir, &start, &[("src/lib.rs", &unguarded("list_users"))]);
        let deleting = commit_on(&dir, &start, &[("src/lib.rs", &unguarded("delete_user"))]);
        assert_ne!(
            git(&dir, &["rev-parse", &format!("{listing}^{{tree}}")]),
            git(&dir, &["rev-parse", &format!("{start}^{{tree}}")]),
            "the guard is out"
        );
        assert_ne!(
            change(&dir, &start, &start, &listing),
            change(&dir, &start, &start, &deleting)
        );
    }

    const PAYING: &str =
        "fn pay(order: &Order) {\n    let total = order.total();\n    charge(total);\n}\n";

    #[test]
    fn the_same_line_put_in_at_another_place_is_another_change() {
        let (dir, start) = begun("change-added-moved", PAYING);
        let before = commit_on(
            &dir,
            &start,
            &[(
                "src/lib.rs",
                &PAYING.replace("    charge(", "    check(order);\n    charge("),
            )],
        );
        let after = commit_on(
            &dir,
            &start,
            &[(
                "src/lib.rs",
                &PAYING.replace("total);\n", "total);\n    check(order);\n"),
            )],
        );
        assert_ne!(
            change(&dir, &start, &start, &before),
            change(&dir, &start, &start, &after)
        );
        let top = commit_on(
            &dir,
            &start,
            &[("src/lib.rs", &format!("    check(order);\n{PAYING}"))],
        );
        assert_ne!(
            change(&dir, &start, &start, &top),
            change(&dir, &start, &start, &before)
        );
    }

    #[test]
    fn a_line_put_below_lines_the_base_brought_in_place_of_others_is_another_change() {
        let (dir, start) = begun("change-added-below", PAYING);
        let checked = PAYING.replace("    let total", "    check(order);\n    let total");
        let work = commit_on(&dir, &start, &[("src/lib.rs", &checked)]);
        let returning = "    let Some(total) = order.total() else {\n        return;\n    };\n";
        let main = commit_on(
            &dir,
            &start,
            &[(
                "src/lib.rs",
                &PAYING.replace("    let total = order.total();\n", returning),
            )],
        );
        let kept = commit_on(
            &dir,
            &main,
            &[(
                "src/lib.rs",
                &checked.replace("    let total = order.total();\n", returning),
            )],
        );
        let below = commit_on(
            &dir,
            &main,
            &[(
                "src/lib.rs",
                &PAYING.replace(
                    "    let total = order.total();\n",
                    &format!("{returning}    check(order);\n"),
                ),
            )],
        );
        let reviewed = change(&dir, &start, &start, &work);
        assert_eq!(
            change(&dir, &start, &main, &kept),
            reviewed,
            "the check is where it was reviewed, above the base's lines"
        );
        assert_ne!(
            change(&dir, &start, &main, &below),
            reviewed,
            "the check is below the return the base brought"
        );
    }

    #[test]
    fn the_same_line_the_base_brought_above_leaves_each_copy_its_own_place() {
        let (dir, start) = begun("change-copy-above", GUARDED);
        let unguarded = |body: &str, function: &str| {
            body.replacen(
                &format!("{function}(user: &User) {{\n    require_admin(user);\n"),
                &format!("{function}(user: &User) {{\n"),
                1,
            )
        };
        let work = commit_on(
            &dir,
            &start,
            &[("src/lib.rs", &unguarded(GUARDED, "list_users"))],
        );
        let more = format!(
            "fn add_user(user: &User) {{\n    require_admin(user);\n    add(user);\n}}\n\n{GUARDED}"
        );
        let main = commit_on(&dir, &start, &[("src/lib.rs", &more)]);
        let rebased = commit_on(
            &dir,
            &main,
            &[("src/lib.rs", &unguarded(&more, "list_users"))],
        );
        let other = commit_on(
            &dir,
            &main,
            &[("src/lib.rs", &unguarded(&more, "delete_user"))],
        );
        let reviewed = change(&dir, &start, &start, &work);
        assert_eq!(change(&dir, &start, &main, &rebased), reviewed);
        assert_ne!(
            change(&dir, &start, &main, &other),
            reviewed,
            "the second copy in the file now, which was the first when it was reviewed"
        );
    }

    #[test]
    fn lines_put_where_the_base_put_its_own_read_the_same_either_side_of_them() {
        let (dir, start) = begun("change-same-gap", "one\ntwo\n");
        let work = commit_on(&dir, &start, &[("src/lib.rs", "one\ntwo\nwork\n")]);
        let main = commit_on(&dir, &start, &[("src/lib.rs", "one\ntwo\nmain\n")]);
        let below = commit_on(&dir, &main, &[("src/lib.rs", "one\ntwo\nmain\nwork\n")]);
        let above = commit_on(&dir, &main, &[("src/lib.rs", "one\ntwo\nwork\nmain\n")]);
        let reviewed = change(&dir, &start, &start, &work);
        assert_eq!(change(&dir, &start, &main, &below), reviewed);
        assert_eq!(change(&dir, &start, &main, &above), reviewed);
        let apart = commit_on(&dir, &main, &[("src/lib.rs", "one\nwork\ntwo\nmain\n")]);
        assert_ne!(change(&dir, &start, &main, &apart), reviewed);
    }

    const CACHE: &str = "    if let Some(hit) = cache(req) {\n        return hit;\n    }\n";
    const GUARD: &str = "    require_auth(req);\n";

    /// A function body with `parts` between its first line and its last
    /// two.
    fn served(parts: &[&str]) -> String {
        format!(
            "fn get(req: &Req) -> Resp {{\n{}    let data = load(req);\n    render(data)\n}}\n",
            parts.concat()
        )
    }

    #[test]
    fn a_line_among_lines_the_base_brought_has_its_place_only_in_the_bases_files() {
        let (dir, start) = begun("change-anchor-gap", &served(&[]));
        let main = commit_on(&dir, &start, &[("src/lib.rs", &served(&[CACHE]))]);
        let (first, rest) = CACHE.split_once('\n').unwrap();
        let places = [
            served(&[GUARD, CACHE]),
            served(&[CACHE, GUARD]),
            served(&[first, "\n", GUARD, rest]),
        ]
        .map(|body| commit_on(&dir, &main, &[("src/lib.rs", &body)]));
        let [above, below, inside] = places.each_ref().map(|to| change(&dir, &start, &main, to));
        assert_eq!(above, below, "the start has one gap for all of them");
        assert_eq!(above, inside);
        let [above, below, inside] = places.each_ref().map(|to| change(&dir, &main, &main, to));
        assert_ne!(above, below);
        assert_ne!(above, inside);
        assert_ne!(below, inside);
    }

    #[test]
    fn a_line_among_lines_the_base_put_for_others_reads_as_one_after_them() {
        let (dir, start) = begun("change-among", "a\nb\nc\n");
        let main = commit_on(&dir, &start, &[("src/lib.rs", "a\nb1\nb2\nc\n")]);
        let places = [
            "a\nX\nb1\nb2\nc\n",
            "a\nb1\nX\nb2\nc\n",
            "a\nb1\nb2\nX\nc\n",
        ]
        .map(|body| commit_on(&dir, &main, &[("src/lib.rs", body)]));
        let [before, among, after] = places.each_ref().map(|to| change(&dir, &start, &main, to));
        assert_ne!(before, after);
        assert_eq!(among, after, "the start has no place between the two");
        let [before, among, after] = places.each_ref().map(|to| change(&dir, &main, &main, to));
        assert_ne!(before, among);
        assert_ne!(among, after);
        assert_ne!(before, after);
    }

    #[test]
    fn line_endings_are_in_the_change() {
        let (dir, start) = begun("change-crlf", "one\r\ntwo\r\n");
        let unix = commit_on(&dir, &start, &[("src/lib.rs", "one\ntwo\n")]);
        assert_ne!(
            change(&dir, &start, &start, &unix),
            change(&dir, &start, &start, &start),
            "every line differs by its ending"
        );
        let crlf = commit_on(&dir, &start, &[("src/lib.rs", "one\r\ntwo\r\nwork\r\n")]);
        let lf = commit_on(&dir, &start, &[("src/lib.rs", "one\r\ntwo\r\nwork\n")]);
        assert_ne!(
            change(&dir, &start, &start, &crlf),
            change(&dir, &start, &start, &lf)
        );
        let main = commit_on(&dir, &start, &[("src/lib.rs", "top\r\none\r\ntwo\r\n")]);
        let rebased = commit_on(
            &dir,
            &main,
            &[("src/lib.rs", "top\r\none\r\ntwo\r\nwork\r\n")],
        );
        assert_eq!(
            change(&dir, &start, &main, &rebased),
            change(&dir, &start, &start, &crlf),
            "the same line on a newer base"
        );
    }

    #[test]
    fn an_empty_file_is_in_the_change() {
        let (dir, start) = begun("change-empty", "one\n");
        let none = change(&dir, &start, &start, &start);
        let empty = commit_on(&dir, &start, &[("src/empty.rs", "")]);
        let added = change(&dir, &start, &start, &empty);
        assert_ne!(added, none, "a file with nothing in it is a file more");
        let elsewhere = commit_on(&dir, &start, &[("src/other.rs", "")]);
        assert_ne!(change(&dir, &start, &start, &elsewhere), added);
        let line = commit_on(&dir, &start, &[("src/empty.rs", "\n")]);
        assert_ne!(change(&dir, &start, &start, &line), added);
        let emptied = commit_on(&dir, &start, &[("src/lib.rs", "")]);
        assert_ne!(change(&dir, &start, &start, &emptied), none);
        assert_ne!(
            change(&dir, &empty, &empty, &line),
            change(&dir, &empty, &empty, &empty),
            "a line put in a file that had none"
        );

        let main = commit_on(&dir, &start, &[("README.md", "main's own\n")]);
        let rebased = commit_on(&dir, &main, &[("src/empty.rs", "")]);
        assert_eq!(change(&dir, &start, &main, &rebased), added);
    }

    #[test]
    fn a_change_of_mode_a_deletion_and_the_end_of_a_file_are_in_the_change() {
        let dir = repo("change-kinds");
        write(&dir, "run.sh", "echo\n");
        write(&dir, "gone.txt", "gone\n");
        write(&dir, "end.txt", "last\n");
        write(&dir, "empty.txt", "");
        write(&dir, "dos.txt", "a\r\n");
        commit(&dir);
        let start = head(&dir).unwrap();
        let same = change(&dir, &start, &start, &start);
        let differs = |files: &[(&str, &str)], why: &str| {
            let to = commit_on(&dir, &start, files);
            let hash = change(&dir, &start, &start, &to);
            assert_ne!(hash, same, "{why}");
            hash
        };
        let ended = differs(&[("end.txt", "last")], "the last line loses its end");
        let more = differs(&[("end.txt", "last\n\n")], "an empty line more");
        assert_ne!(ended, more);
        differs(&[("empty.txt", "\n")], "an empty file gets a line");
        differs(&[("dos.txt", "a\n")], "a line loses its carriage return");
        let added = differs(&[("new.txt", "")], "an empty file more");
        assert_ne!(added, differs(&[("other.txt", "")], "by another name"));

        git(&dir, &["checkout", "-q", "--detach", &start]);
        git(&dir, &["rm", "-q", "gone.txt"]);
        commit(&dir);
        let deleted = change(&dir, &start, &start, &head(&dir).unwrap());
        assert_ne!(deleted, same, "a file deleted");
        assert_ne!(
            deleted,
            differs(&[("gone.txt", "")], "a file emptied"),
            "a file deleted is not a file emptied"
        );

        git(&dir, &["checkout", "-q", "--detach", &start]);
        git(&dir, &["update-index", "--chmod=+x", "run.sh"]);
        git(&dir, &["commit", "-q", "-m", "mode"]);
        let run = change(&dir, &start, &start, &head(&dir).unwrap());
        assert_ne!(run, same, "a file made runnable, its lines as they were");
    }

    #[test]
    fn a_submodule_is_in_the_change_by_the_commit_it_is_at() {
        let dir = repo("change-submodule");
        write(&dir, "keep.txt", "x\n");
        commit(&dir);
        let start = head(&dir).unwrap();
        let at = |commit: &str| {
            git(&dir, &["checkout", "-q", "--detach", &start]);
            git(
                &dir,
                &[
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    &format!("160000,{commit},vendor/lib"),
                ],
            );
            git(&dir, &["commit", "-q", "-m", "submodule"]);
            let to = head(&dir).unwrap();
            git(&dir, &["reset", "-q", "--hard"]);
            change(&dir, &start, &start, &to)
        };
        let one = at("1111111111111111111111111111111111111111");
        let other = at("2222222222222222222222222222222222222222");
        assert_ne!(one, change(&dir, &start, &start, &start));
        assert_ne!(one, other);
    }

    /// A repository on the branch `work` at its first commit, with the
    /// remote `origin` at an address elsewhere and its `main` there too.
    fn followed(name: &str) -> (Scratch, String) {
        let dir = repo(name);
        write(&dir, "a.txt", "a\n");
        commit(&dir);
        let start = head(&dir).unwrap();
        git(&dir, &["checkout", "-q", "-b", "work"]);
        git(
            &dir,
            &["remote", "add", "origin", "https://example.invalid/p.git"],
        );
        git(&dir, &["update-ref", "refs/remotes/origin/main", &start]);
        (dir, start)
    }

    /// The base with the default branch taken as it is here.
    fn moved_base(dir: &Path, start: Option<&str>) -> Option<String> {
        let tip = followed_ref(&open(dir).unwrap()).map(|(.., tip)| tip.to_string());
        super::moved_base(dir, start, tip.as_deref())
    }

    /// Whether the folder is merged, with the default branch as a run that
    /// began at `start` knows it, the repository standing in for its own
    /// remote.
    fn merged(dir: &Path, tree: &str, start: Option<&str>) -> bool {
        git(
            dir,
            &[
                "config",
                crate::default_branch::STANDS_IN,
                &dir.to_string_lossy(),
            ],
        );
        let mut followed = crate::default_branch::recorded(dir).unwrap();
        if let Some(start) = start {
            followed.tip = start.to_string();
        }
        let run = crate::run::Run {
            lead: "lead".into(),
            checkouts: HashMap::new(),
            branch_tips: HashMap::new(),
            team: crate::team::shipped().remove(0),
            folder: dir.to_path_buf(),
            base: start.map(str::to_string),
            at: crate::notes::now(),
            followed: Some(followed),
            landed: None,
            pushed: None,
        };
        let known =
            crate::default_branch::read(&run, &[], &[], crate::default_branch::Patience::Answer);
        super::merged(dir, tree, start, known.tip.as_deref())
    }

    /// A commit on the work with one file more, by its id.
    fn more(dir: &Path, name: &str) -> String {
        write(dir, name, "x\n");
        commit(dir);
        head(dir).unwrap()
    }

    #[test]
    fn no_file_there_as_history_is_read_gives_a_commit_other_parents() {
        let (dir, start) = followed("history-forged");
        let theirs = commit_on(&dir, &start, &[("theirs.txt", "x\n")]);
        git(&dir, &["checkout", "-q", "work"]);
        let work = more(&dir, "work.txt");
        let tree = tree_hash(&dir).unwrap();
        let [first, tip, head] = [&start, &theirs, &work].map(|c| git2::Oid::from_str(c).unwrap());
        // The default branch after the work, which begins anew.
        let forged = format!("{theirs} {work}\n{work}\n");
        let stays = |repo: &Repository, how: &str| {
            assert!(!from_start(repo, tip, head), "{how}");
            assert!(from_start(repo, tip, first), "{how}");
            assert!(
                !super::merged(&dir, &tree, Some(&start), Some(&theirs)),
                "{how}"
            );
            let base = super::moved_base(&dir, Some(&start), Some(&theirs));
            assert_eq!(base.as_deref(), Some(start.as_str()), "{how}");
            let base = merge_base(&dir, &theirs, &work);
            assert_eq!(base.as_deref(), Some(start.as_str()), "{how}");
        };
        for name in ["info/grafts", "shallow"] {
            let file = dir.join(".git").join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, &forged).unwrap();
            let repo = open(&dir).unwrap();
            assert!(
                repo.graph_descendant_of(tip, head).unwrap(),
                "libgit2 takes {name} at its word"
            );
            stays(&repo, name);
            std::fs::remove_file(&file).unwrap();
            stays(&repo, "a repository opened while it was there");
        }
        git(&dir, &["replace", "--graft", &theirs, &work]);
        stays(&open(&dir).unwrap(), "refs/replace");
    }

    #[test]
    fn history_is_read_right_whatever_dates_its_commits_carry() {
        let dir = repo("history-dates");
        let repo = open(&dir).unwrap();
        let tree = repo.treebuilder(None).unwrap().write().unwrap();
        let tree = repo.find_tree(tree).unwrap();
        let mut seed = 7u64;
        let mut any = |below: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        // Each commit, with itself and all that come before it by place.
        let mut commits: Vec<(git2::Oid, std::collections::BTreeSet<usize>)> = Vec::new();
        for n in 0..48usize {
            let parents: std::collections::BTreeSet<usize> = match n {
                0 => Default::default(),
                _ => (0..any(3) + usize::from(n % 9 != 0))
                    .map(|_| n - 1 - any(n.min(6)))
                    .collect(),
            };
            let when = git2::Time::new(1_000_000 + any(40) as i64, 0);
            let by = git2::Signature::new("T", "t@example.com", &when).unwrap();
            let found: Vec<_> = parents
                .iter()
                .map(|p| repo.find_commit(commits[*p].0).unwrap())
                .collect();
            let found: Vec<_> = found.iter().collect();
            let id = repo
                .commit(None, &by, &by, &format!("{n}\n\nparent x"), &tree, &found)
                .unwrap();
            let mut before: std::collections::BTreeSet<usize> =
                parents.iter().flat_map(|p| commits[*p].1.clone()).collect();
            before.insert(n);
            commits.push((id, before));
        }
        for (one, (id, before)) in commits.iter().enumerate() {
            for (other, (other_id, other_before)) in commits.iter().enumerate() {
                assert_eq!(
                    from_start(&repo, *id, *other_id),
                    before.contains(&other),
                    "{one} from {other}"
                );
                let both: Vec<usize> = before.intersection(other_before).copied().collect();
                let best: Vec<git2::Oid> = both
                    .iter()
                    .filter(|c| !both.iter().any(|l| l != *c && commits[*l].1.contains(c)))
                    .map(|c| commits[*c].0)
                    .collect();
                match newest_shared(&repo, *id, *other_id) {
                    Some(found) => assert!(best.contains(&found), "{one} and {other}"),
                    None => assert!(best.is_empty(), "{one} and {other}"),
                }
            }
        }
    }

    #[test]
    fn the_base_follows_the_one_remote_and_no_second_one_ahead_of_it() {
        let (dir, start) = followed("base-second-remote");
        git(
            &dir,
            &["remote", "add", "bob", "https://example.invalid/bob.git"],
        );
        let theirs = more(&dir, "theirs.txt");
        git(&dir, &["update-ref", "refs/remotes/bob/main", &theirs]);
        more(&dir, "work.txt");
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(start.as_str()),
            "bob's commit is in the work's history and stays in the change"
        );

        git(&dir, &["update-ref", "refs/remotes/origin/main", &theirs]);
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(theirs.as_str())
        );
    }

    #[test]
    fn remotes_that_part_leave_the_base_with_the_one_followed() {
        let (dir, start) = followed("base-remotes-part");
        git(
            &dir,
            &["remote", "add", "bob", "https://example.invalid/bob.git"],
        );
        let ours = more(&dir, "ours.txt");
        git(&dir, &["update-ref", "refs/remotes/origin/main", &ours]);
        let aside = commit_on(&dir, &start, &[("aside.txt", "x\n")]);
        git(&dir, &["update-ref", "refs/remotes/bob/main", &aside]);
        git(&dir, &["checkout", "-q", "work"]);
        more(&dir, "work.txt");
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(ours.as_str())
        );

        git(&dir, &["config", "branch.work.remote", "bob"]);
        git(&dir, &["config", "branch.work.merge", "refs/heads/main"]);
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(ours.as_str()),
            "the remote the branch tracks is not followed"
        );
        git(&dir, &["config", "remote.pushDefault", "bob"]);
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(start.as_str()),
            "the work is pushed to bob, whose main it is not on"
        );
        git(&dir, &["config", "remote.pushDefault", "gone"]);
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(start.as_str()),
            "a remote that is not there is not passed over for origin"
        );
    }

    #[test]
    fn a_branch_made_from_another_remotes_branch_leaves_the_base() {
        let (dir, start) = followed("base-upstream");
        git(
            &dir,
            &["remote", "add", "bob", "https://example.invalid/bob.git"],
        );
        let theirs = more(&dir, "theirs.txt");
        git(&dir, &["update-ref", "refs/remotes/bob/main", &theirs]);
        git(&dir, &["checkout", "-q", "-b", "fix", "bob/main"]);
        assert_eq!(git(&dir, &["config", "branch.fix.remote"]), "bob");
        more(&dir, "work.txt");
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(start.as_str()),
            "bob's commit stays in the change"
        );
    }

    #[test]
    fn a_remote_that_is_a_folder_here_never_moves_the_base() {
        let (dir, start) = followed("base-local-remote");
        let feature = more(&dir, "feature.txt");
        more(&dir, "work.txt");
        for address in ["../peer", "/tmp/peer", "file:///tmp/peer", "C:/peer"] {
            git(&dir, &["remote", "set-url", "origin", address]);
            git(
                &dir,
                &["update-ref", "refs/remotes/origin/feature", &feature],
            );
            git(
                &dir,
                &[
                    "symbolic-ref",
                    "refs/remotes/origin/HEAD",
                    "refs/remotes/origin/feature",
                ],
            );
            assert_eq!(
                moved_base(&dir, Some(&start)).as_deref(),
                Some(start.as_str()),
                "{address}"
            );
        }
        for address in [
            "git@example.invalid:p.git",
            "example.invalid:team/p.git",
            "ssh://example.invalid/p.git",
        ] {
            git(&dir, &["remote", "set-url", "origin", address]);
            assert_eq!(
                moved_base(&dir, Some(&start)).as_deref(),
                Some(feature.as_str()),
                "{address}"
            );
        }
    }

    #[test]
    fn the_remotes_default_branch_is_its_head_or_else_main_or_master() {
        let (dir, start) = followed("base-default-branch");
        let trunk = more(&dir, "trunk.txt");
        let work = more(&dir, "work.txt");
        git(&dir, &["update-ref", "refs/remotes/origin/trunk", &trunk]);
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(start.as_str()),
            "main is where the work began"
        );
        git(
            &dir,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/trunk",
            ],
        );
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(trunk.as_str())
        );

        git(&dir, &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"]);
        git(&dir, &["update-ref", "-d", "refs/remotes/origin/main"]);
        git(&dir, &["update-ref", "refs/remotes/origin/master", &trunk]);
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(trunk.as_str())
        );
        git(&dir, &["update-ref", "-d", "refs/remotes/origin/master"]);
        assert_eq!(
            moved_base(&dir, Some(&start)).as_deref(),
            Some(start.as_str()),
            "no default branch is known"
        );
        let _ = work;
    }

    /// Fetches the repository's own branches as `origin`'s, from its
    /// address, as a fetch from the host writes them. The repository's
    /// `HEAD` is not taken for the remote's, as it is the branch checked
    /// out here.
    fn fetched_from_itself(dir: &Path) {
        let path = dir.to_string_lossy();
        git(
            dir,
            &[
                "-c",
                &format!("url.{path}.insteadOf=https://example.invalid/p.git"),
                "-c",
                "remote.origin.followRemoteHEAD=never",
                "fetch",
                "-q",
                "origin",
            ],
        );
    }

    #[test]
    fn a_folder_is_merged_only_into_a_default_branch_the_remote_has() {
        let (dir, start) = followed("merged-fetched");
        let work = more(&dir, "work.txt");
        let tree = tree_hash(&dir).unwrap();
        git(&dir, &["update-ref", "refs/remotes/origin/main", &work]);
        assert!(
            !merged(&dir, &tree, Some(&start)),
            "a branch moved by hand says nothing of the remote"
        );
        git(
            &dir,
            &[
                "update-ref",
                "-m",
                "update by push",
                "refs/remotes/origin/main",
                &work,
            ],
        );
        assert!(!merged(&dir, &tree, Some(&start)), "nor does a push");

        git(&dir, &["update-ref", "refs/remotes/origin/main", &start]);
        git(&dir, &["branch", "-f", "main", "work"]);
        fetched_from_itself(&dir);
        assert_eq!(git(&dir, &["rev-parse", "origin/main"]), work);
        assert!(merged(&dir, &tree, Some(&start)));
        assert!(
            !merged(&dir, &tree, None),
            "with no start, nothing anchors the branch"
        );

        let later = commit_on(&dir, &work, &[("later.txt", "x\n")]);
        git(&dir, &["checkout", "-q", "work"]);
        std::fs::write(
            dir.join(".git/refs/remotes/origin/main"),
            format!("{later}\n"),
        )
        .unwrap();
        assert!(
            !merged(&dir, &tree, Some(&start)),
            "the reference written over leaves the fetch's entry behind"
        );
        git(&dir, &["update-ref", "refs/remotes/origin/main", &work]);
        assert!(
            !merged(&dir, &tree, Some(&start)),
            "a record with a gap does not say how the branch got there"
        );

        let (dir, start) = followed("merged-later");
        let work = more(&dir, "work.txt");
        let tree = tree_hash(&dir).unwrap();
        let later = commit_on(&dir, &work, &[("later.txt", "x\n")]);
        git(&dir, &["checkout", "-q", "work"]);
        git(&dir, &["branch", "-f", "main", &later]);
        fetched_from_itself(&dir);
        assert!(merged(&dir, &tree, Some(&start)));

        git(&dir, &["checkout", "-q", "--orphan", "elsewhere"]);
        git(&dir, &["commit", "-qm", "the work's files on no history"]);
        git(&dir, &["branch", "-f", "main", "elsewhere"]);
        git(&dir, &["checkout", "-q", "work"]);
        fetched_from_itself(&dir);
        assert!(
            !merged(&dir, &tree, Some(&start)),
            "a branch that does not come after the start has none of the work"
        );
    }

    #[test]
    fn a_folder_with_the_branchs_files_is_merged_only_with_them_committed() {
        let (dir, start) = followed("merged-tree");
        more(&dir, "work.txt");
        let tree = tree_hash(&dir).unwrap();
        let squashed = commit_on(&dir, &start, &[("work.txt", "x\n")]);
        git(&dir, &["branch", "-f", "main", &squashed]);
        git(&dir, &["checkout", "-q", "work"]);
        fetched_from_itself(&dir);
        assert!(
            merged(&dir, &tree, Some(&start)),
            "the work's commit has the files of the branch it was squashed into"
        );

        write(&dir, "unseen.txt", "x\n");
        commit(&dir);
        git(&dir, &["rm", "-q", "unseen.txt"]);
        let tree = tree_hash(&dir).unwrap();
        assert_ne!(head_tree(&dir).as_deref(), Some(tree.as_str()));
        assert!(
            !merged(&dir, &tree, Some(&start)),
            "the commit that goes out holds more than the branch's files"
        );
    }

    #[test]
    fn an_added_file_must_land_with_the_same_mode() {
        let (dir, start) = followed("added-mode");
        write(&dir, "tool", "contents");
        git(&dir, &["add", "--chmod=+x", "tool"]);
        let executable = git(&dir, &["write-tree"]);
        let tip = git(
            &dir,
            &["commit-tree", &executable, "-p", &start, "-m", "executable"],
        );
        git(&dir, &["add", "--chmod=-x", "tool"]);
        git(&dir, &["commit", "-qm", "regular"]);
        let tree = head_tree(&dir).unwrap();
        assert_ne!(tree, executable);
        assert_eq!(
            super::without_landed(&dir, Some(&start), Some(&start), Some(&tip), &tree).unwrap(),
            tree
        );
        assert!(!super::merged(&dir, &tree, Some(&start), Some(&tip)));
    }

    #[test]
    fn a_timed_out_search_retries_the_same_commits() {
        let (dir, start) = followed("retry-landing");
        let body = uuid::Uuid::new_v4().to_string();
        let tip = commit_on(&dir, &start, &[("work", &body), ("other", "extra")]);
        let work = commit_on(&dir, &start, &[("work", &body)]);
        let repo = open(&dir).unwrap();
        let [base, tip, work] = [start, tip, work].map(|id| git2::Oid::from_str(&id).unwrap());
        let tree = repo.find_commit(work).unwrap().tree().unwrap();
        let read =
            |expired| cached_search(&repo, base, &tree, tip, Boundary::Squash(base), || expired);
        assert_eq!(read(true), Some(Landing::Limited));
        assert_eq!(read(false), Some(Landing::Merged));
        assert_eq!(read(true), Some(Landing::Merged));
    }

    #[test]
    fn checking_an_unlanded_change_writes_no_git_objects() {
        let (dir, start) = followed("no-merge-writes");
        let base = commit_on(&dir, &start, &[("a.txt", "a\nb\nc\nd\ne\nf\n")]);
        let tip = commit_on(&dir, &base, &[("a.txt", "A\nb\nc\nd\ne\nf\n")]);
        commit_on(&dir, &base, &[("a.txt", "a\nb\nc\nd\ne\nF\n")]);
        let tree = tree_hash(&dir).unwrap();
        let objects = || git(&dir, &["count-objects", "-v"]);
        let before = objects();
        assert_eq!(
            landing(&dir, &tree, Some(&base), Some(&tip), None),
            Landing::Open
        );
        assert_eq!(objects(), before);
    }

    #[test]
    fn the_head_tree_is_the_tree_hash_once_everything_is_committed() {
        let dir = repo("head-tree");
        assert_eq!(head_tree(&dir), None);
        write(&dir, "a.txt", "one\n");
        commit(&dir);
        assert_eq!(head_tree(&dir), Some(tree_hash(&dir).unwrap()));
        write(&dir, "a.txt", "two\n");
        assert_ne!(head_tree(&dir), Some(tree_hash(&dir).unwrap()));
    }
}
