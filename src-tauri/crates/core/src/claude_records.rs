//! Claude Code's records: the transcript it keeps of each session, how the
//! sessions of a project are listed and titled, and how a conversation is
//! read, held, gone back on and taken up again.
//!
//! Listing is built on filenames and stat data, not on contents. The
//! filename is the session id, mtime is recency and size is a rough length:
//! all stable, all cheap, and none of it depends on a format that is
//! documented as internal and version-unstable.
//!
//! Titles are the exception. The entry format "is internal to Claude Code
//! and changes between versions, so scripts that parse these files directly
//! can break on any release." So a title that cannot be read is a missing
//! title, never an error, and the pane falls back to a timestamp.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::going_on::{decided, GoingOn, EXCHANGES};
use crate::integrated::{Back, History, Point, Points};
use crate::one_row::Turns;
use crate::records::{GoingBack, Records, RecordsCtx, TakeUp, EMPTY, FIRST, UNSAID};
use crate::transcripts::{
    epoch_seconds, first_at, last_in_tail, read_head, read_tail, tidy, Transcript, TITLE_SCAN_BYTES,
};

/// Why no message of a Claude Code conversation can be gone back to.
const UNFOLLOWED: &str = "Claude Code's record of this conversation could not be followed.";

/// Why a Claude Code conversation cannot go back to before a message.
const COMPACTED: &str =
    "The conversation was compacted after this message, so it cannot go back to before it.";

/// Claude Code's records: a transcript file per session under the
/// configuration directory, in a folder named for the project.
pub struct ClaudeCodeRecords;

pub static CLAUDE_CODE_RECORDS: ClaudeCodeRecords = ClaudeCodeRecords;

pub(crate) fn first_briefing(path: &Path, id: &str) -> Option<String> {
    use crate::history_repair::{content, rows, source};
    for row in rows(path)? {
        let row = row?;

        match row["type"].as_str()? {
            "user" => {
                if row["sessionId"]
                    .as_str()
                    .is_some_and(|session| session != id)
                    || [
                        "isMeta",
                        "isSidechain",
                        "isCompactSummary",
                        "isVisibleInTranscriptOnly",
                    ]
                    .iter()
                    .any(|key| row[key] == true)
                    || row["message"]["role"]
                        .as_str()
                        .is_some_and(|role| role != "user")
                {
                    return None;
                }
                return source(content(&row["message"]["content"])?);
            }
            "assistant" => return None,

            _ => {}
        }
    }
    None
}

impl Records for ClaudeCodeRecords {
    fn briefing_source(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<String> {
        let path = crate::claude_history::find(&ctx.dir, project, cwd, session)?;
        first_briefing(&path, session)
    }

    fn list(&self, ctx: &RecordsCtx, project: &Path) -> Vec<Transcript> {
        list(&ctx.dir, project)
    }

    fn list_many(&self, ctx: &RecordsCtx, projects: &[PathBuf]) -> Vec<Vec<Transcript>> {
        list_many(&ctx.dir, projects)
    }

    /// The name the user gave the session, which its transcript keeps.
    fn title(&self, ctx: &RecordsCtx, session: &str) -> Option<String> {
        given_name(&ctx.dir, session)
    }

    fn command_file(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<std::path::PathBuf> {
        crate::claude_history::find(&ctx.dir, project, cwd, session)
    }

    fn turns(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<Turns> {
        let path = crate::claude_history::find(&ctx.dir, project, cwd, session)?;
        Turns::read(&path, last_in_tail(&path, last_turn_at))
    }

    /// Read from the session's transcript in the project, or in the folder
    /// under it the session ran in. A conversation held at the point it
    /// went back to reads as far as that point.
    fn history(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Result<History, String> {
        let Some(path) = crate::claude_history::find(&ctx.dir, project, cwd, session) else {
            return Err(format!(
                "Claude Code has no transcript of it in {}",
                crate::account::shown(ctx.home, &ctx.dir)
            ));
        };
        let leaf = crate::claude_history::leaf(&path);
        let at = ctx.held.at(session, leaf.as_deref());
        crate::claude_history::try_read_from(&path, at.as_deref(), ctx.images_apart)
    }

    /// Read from the session's transcript wherever the conversation is
    /// held, only the messages the refs name.
    fn images(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        refs: &[String],
    ) -> Result<Vec<Option<crate::integrated::Image>>, String> {
        let Some(path) = crate::claude_history::find(&ctx.dir, project, cwd, session) else {
            return Err(format!(
                "Claude Code has no transcript of it in {}",
                crate::account::shown(ctx.home, &ctx.dir)
            ));
        };
        Ok(crate::claude_history::images_in(&path, refs))
    }

    /// Whole where the transcript folders could not be read, missing where
    /// they hold no transcript of it or Claude Code has made none yet,
    /// whole with notes off, and otherwise judged and briefed as it stands
    /// at the point it is held at.
    fn going_on(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        take: &TakeUp,
    ) -> GoingOn {
        let path = match crate::claude_history::locate(&ctx.dir, project, cwd, session) {
            Ok(Some(path)) => path,
            Ok(None) => return crate::going_on::missing(take.notes),
            Err(_) => return crate::going_on::whole(),
        };
        if !take.notes_on {
            return crate::going_on::whole();
        }
        let leaf = crate::claude_history::leaf(&path);
        let held = ctx.held.at(session, leaf.as_deref());
        if take.always {
            from_notes(&path, take.notes, take.now, held.as_deref())
        } else {
            judge(&path, take.notes, take.now, held.as_deref())
        }
    }

    /// Held until the transcript holds the cut, which Claude Code writes
    /// with the next message sent from the point.
    fn held(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<String> {
        let path = crate::claude_history::find(&ctx.dir, project, cwd, session)?;
        let leaf = crate::claude_history::leaf(&path);
        ctx.held.at(session, leaf.as_deref())
    }

    fn leaf(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<String> {
        crate::claude_history::find(&ctx.dir, project, cwd, session)
            .and_then(|path| crate::claude_history::leaf(&path))
    }

    /// Read from the transcript, as far as the point the conversation is
    /// held at. A message after a compaction cannot take the conversation
    /// back to before it.
    fn points(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Result<Points, String> {
        let Some(path) = crate::claude_history::find(&ctx.dir, project, cwd, session) else {
            return Ok(Points::default());
        };
        let leaf = crate::claude_history::leaf(&path);
        let at = ctx.held.at(session, leaf.as_deref());
        let Some(marks) = crate::claude_history::marks(&path, at.as_deref()) else {
            return Ok(Points {
                points: Vec::new(),
                why: Some(UNFOLLOWED.into()),
            });
        };
        Ok(Points {
            points: marks
                .into_iter()
                .map(|mark| Point {
                    message: mark.message,
                    conversation: mark.resumable,
                    files: mark.files,
                    why: (!mark.resumable).then(|| COMPACTED.to_string()),
                })
                .collect(),
            why: None,
        })
    }

    /// By starting again from the entry before the message, or with the
    /// files alone where the conversation stays.
    #[allow(clippy::too_many_arguments)]
    fn back(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        message: &str,
        conversation: bool,
        files: bool,
    ) -> Result<GoingBack, String> {
        let path = crate::claude_history::find(&ctx.dir, project, cwd, session).ok_or(UNSAID)?;
        let leaf = crate::claude_history::leaf(&path);
        let held = ctx.held.at(session, leaf.as_deref());
        let mark = crate::claude_history::marks(&path, held.as_deref())
            .ok_or(UNFOLLOWED)?
            .into_iter()
            .find(|mark| mark.message == message)
            .ok_or(UNSAID)?;
        if files && !mark.files {
            return Err("Claude Code kept no files from before this message.".into());
        }
        let back = if !conversation {
            Back::Files
        } else if !mark.resumable {
            return Err(COMPACTED.into());
        } else {
            Back::Entry(mark.at)
        };
        Ok(GoingBack { back, held })
    }

    /// From the entry before the message, as going back starts again from
    /// it; from the end, where the conversation is held at a point it went
    /// back to, from that point.
    fn fork_at(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        message: Option<&str>,
    ) -> Result<Option<String>, String> {
        let path = crate::claude_history::find(&ctx.dir, project, cwd, session)
            .ok_or(if message.is_some() { UNSAID } else { EMPTY })?;
        let leaf = crate::claude_history::leaf(&path);
        let held = ctx.held.at(session, leaf.as_deref());
        let Some(message) = message else {
            return Ok(held);
        };
        let mark = crate::claude_history::marks(&path, held.as_deref())
            .ok_or(UNFOLLOWED)?
            .into_iter()
            .find(|mark| mark.message == message)
            .ok_or(UNSAID)?;
        if !mark.resumable {
            return Err(COMPACTED.into());
        }
        mark.at.map(Some).ok_or_else(|| FIRST.to_string())
    }

    /// The entry the conversation is held at, where it went back, else
    /// its newest.
    fn fork_end(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<String> {
        let path = crate::claude_history::find(&ctx.dir, project, cwd, session)?;
        let leaf = crate::claude_history::leaf(&path);
        ctx.held.at(session, leaf.as_deref()).or(leaf)
    }

    /// Read from the transcript.
    fn holds(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        entry: &str,
    ) -> bool {
        crate::claude_history::find(&ctx.dir, project, cwd, session)
            .is_some_and(|path| crate::claude_history::holds(&path, entry))
    }

    /// Read from the transcript.
    fn last_turn(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<serde_json::Value> {
        crate::claude_history::find(&ctx.dir, project, cwd, session)
            .and_then(|path| crate::usage::last_turn(&path))
    }
}

/// How a Claude Code conversation is taken up again: from its notes when
/// it is cold and large, and whole otherwise. `notes` answers the session's
/// brief and list, given the time in seconds after which a note was kept
/// on a turn the conversation went back on. `held` is the entry the
/// conversation is held at, where it went back: it is judged and quoted
/// as it stands there, and one whose line cannot be followed there is
/// resumed whole.
pub fn judge(
    transcript: &Path,
    notes: impl FnOnce(Option<i64>) -> Option<String>,
    now: u64,
    held: Option<&str>,
) -> GoingOn {
    judged(transcript, notes, now, held, false)
}

/// How a Claude Code conversation goes on from its notes whatever its
/// size and however long it rested: as [`judge`] takes it up, but with the
/// briefing always, where the conversation can be followed at all.
pub fn from_notes(
    transcript: &Path,
    notes: impl FnOnce(Option<i64>) -> Option<String>,
    now: u64,
    held: Option<&str>,
) -> GoingOn {
    judged(transcript, notes, now, held, true)
}

fn judged(
    transcript: &Path,
    notes: impl FnOnce(Option<i64>) -> Option<String>,
    now: u64,
    held: Option<&str>,
    always: bool,
) -> GoingOn {
    let line = match held {
        Some(at) => match crate::claude_history::held_line(transcript, at) {
            Some(line) => Some(line),
            None => return crate::going_on::whole(),
        },
        None => None,
    };
    let (standing, model) = crate::claude_history::standing_and_model(transcript, line.as_ref());
    let mut going = decided(
        transcript,
        standing,
        notes,
        now,
        always,
        held.is_some(),
        || {
            (
                crate::claude_history::first_said(transcript),
                crate::claude_history::last_said(transcript, EXCHANGES, line.as_ref()),
            )
        },
    );
    going.model = model;
    going
}

/// Claude Code's directory name for a project: the working directory path with
/// every non-alphanumeric character replaced by a dash.
///
/// This is lossy and cannot be reversed, which is why the workbench keys its
/// own index by the real path and only ever mangles forwards.
pub fn mangle(project: &Path) -> String {
    project
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// The longest folder name Claude Code files transcripts under in full.
pub const FOLDER_MOST: usize = 200;

/// Claude Code's folder name for a working directory: its mangled path,
/// or where that is longer than `FOLDER_MOST`, the first `FOLDER_MOST`
/// characters of it, a dash and a hash of the path. The hash is the 32-bit
/// string hash of the path's UTF-16 code units, unsigned, in base 36.
pub fn folder_name(path: &Path) -> String {
    let text = path.to_string_lossy();
    let mangled: String = text
        .encode_utf16()
        .map(|unit| match char::from_u32(u32::from(unit)) {
            Some(c) if c.is_ascii_alphanumeric() => c,
            _ => '-',
        })
        .collect();
    if mangled.len() <= FOLDER_MOST {
        return mangled;
    }
    let hash = text.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_shl(5)
            .wrapping_sub(hash)
            .wrapping_add(i32::from(unit))
    });
    format!(
        "{}-{}",
        &mangled[..FOLDER_MOST],
        base36(hash.unsigned_abs())
    )
}

fn base36(mut value: u32) -> String {
    let mut digits = Vec::new();
    loop {
        digits.push(char::from_digit(value % 36, 36).unwrap_or('0'));
        value /= 36;
        if value == 0 {
            break;
        }
    }
    digits.iter().rev().collect()
}

/// A stable order for copies of a transcript, including writes within one second.
pub(crate) fn copy_order(
    time: Option<std::time::SystemTime>,
    path: &Path,
) -> (Option<std::time::SystemTime>, &Path) {
    (time, path)
}

/// The folder used for new records. Extended Windows paths retain the
/// supplied spelling because Claude Code's extended-path encoding is not established.
pub(crate) fn writing_name(path: &Path) -> String {
    writing_path(path, &crate::transcripts::forms(path)[0], cfg!(windows))
}
fn writing_path(given: &Path, resolved: &Path, windows: bool) -> String {
    if windows && resolved.to_string_lossy().starts_with(r"\\?\") {
        folder_name(given)
    } else {
        folder_name(resolved)
    }
}

/// Folder names for a working directory, resolved first, then as given.
/// The unshortened spelling is kept for transcripts filed under it.
pub(crate) fn folder_names(path: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for path in crate::transcripts::forms(path) {
        for name in [folder_name(&path), mangle(&path)] {
            if name.len() <= 255 && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// The folders a project and its subdirectories can be filed under.
pub(crate) struct ProjectFolders {
    paths: Vec<PathBuf>,
    names: Vec<String>,
    prefixes: Vec<String>,
}

impl ProjectFolders {
    pub(crate) fn new(project: &Path) -> Self {
        let paths = crate::transcripts::forms(project);
        let names = folder_names(project);
        let mut prefixes = Vec::new();
        for path in &paths {
            let mangled = mangle(path);
            prefixes.push(format!("{mangled}-"));
            if mangled.len() > FOLDER_MOST {
                prefixes.push(format!("{}-", &mangled[..FOLDER_MOST]));
            }
        }
        Self {
            paths,
            names,
            prefixes,
        }
    }

    pub(crate) fn exact(&self, name: &str) -> bool {
        self.names.iter().any(|own| own == name)
    }

    pub(crate) fn matches(&self, name: &str) -> bool {
        self.exact(name) || self.prefixes.iter().any(|prefix| name.starts_with(prefix))
    }
}

/// Where Claude Code files new transcripts, using the resolved directory
/// where it is reachable and the path as given otherwise.
pub fn directory_for(claude_dir: &Path, project: &Path) -> PathBuf {
    claude_dir.join("projects").join(&folder_names(project)[0])
}

/// What is read from inside a transcript, and so what is kept against its
/// path. The title is read the first time it is wanted: a transcript that
/// belongs to no project asked for never needs one.
struct Details {
    cwd: Option<String>,
    active: Option<u64>,
    began: Option<u64>,
    title: OnceLock<Option<String>>,
}

impl Details {
    fn title(&self, path: &Path, size: u64) -> Option<String> {
        self.title.get_or_init(|| read_title(path, size)).clone()
    }
}

/// A transcript as it was when it was read: a change to its modification
/// time or size, and on unix to the file that is there (its inode) or to its
/// metadata (ctime), is a different transcript.
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    modified: Option<std::time::SystemTime>,
    size: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    changed: (i64, i64),
}

impl Stamp {
    fn of(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Stamp {
            modified: meta.modified().ok(),
            size: meta.len(),
            #[cfg(unix)]
            inode: meta.ino(),
            #[cfg(unix)]
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}

#[derive(Clone)]
struct Cached {
    stamp: Stamp,
    details: Arc<Details>,
}

/// What was read from transcripts, by directory and then file name. A
/// directory's entry is replaced each time the directory is listed, so a
/// transcript that is gone is gone from here too.
type Cache = HashMap<PathBuf, HashMap<OsString, Cached>>;

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

static OPENED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many transcripts have been opened to read their details since the
/// process began. A listing that is served from what was kept does not add
/// to it.
pub fn opened() -> u64 {
    OPENED.load(std::sync::atomic::Ordering::Relaxed)
}

/// One transcript file found in a directory.
struct Found {
    path: PathBuf,
    id: String,
    modified: u64,
    time: Option<std::time::SystemTime>,
    size: u64,
    details: Arc<Details>,
}

/// Newest first. A project Claude Code has never been used in has none, which
/// is an empty list rather than an error.
pub fn list(claude_dir: &Path, project: &Path) -> Vec<Transcript> {
    list_many(claude_dir, &[project.to_path_buf()])
        .pop()
        .unwrap_or_default()
}

/// The sessions of every project given, in the order given, from one read of
/// the account's projects directory. A directory several projects draw on
/// is listed once, and a transcript that has not changed since it was last
/// read is not opened again.
///
/// A session started in a directory under the project, a worktree most of
/// all, is filed by Claude Code under that directory's own name. Those are
/// the project's sessions too, so every directory whose name begins with
/// the project's is read, and each transcript in one is kept when it says
/// it ran under the project: the names alone would take a sibling project
/// with a longer name for a subdirectory.
pub fn list_many(claude_dir: &Path, projects: &[PathBuf]) -> Vec<Vec<Transcript>> {
    let root = claude_dir.join("projects");
    let Ok(directories) = std::fs::read_dir(&root) else {
        forget_directories(&root, &[]);
        return vec![Vec::new(); projects.len()];
    };
    let names: Vec<String> = directories
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    forget_directories(&root, &names);

    let wanted: Vec<ProjectFolders> = projects
        .iter()
        .map(|project| ProjectFolders::new(project))
        .collect();
    let needed: Vec<&String> = names
        .iter()
        .filter(|name| wanted.iter().any(|project| project.matches(name)))
        .collect();
    let scanned = scan_directories(&root, &needed);

    // Which transcripts each project keeps. Titles are read afterwards, for
    // those only.
    let mut cwd_forms = crate::transcripts::CwdForms::default();
    let kept: Vec<Vec<&Found>> = wanted
        .iter()
        .map(|project| {
            let mut keep: Vec<&Found> = Vec::new();
            for name in &names {
                let exact = project.exact(name);
                if !project.matches(name) {
                    continue;
                }
                let Some(found) = scanned.get(name.as_str()) else {
                    continue;
                };
                for item in found {
                    let cwd = item.details.cwd.as_deref();
                    if exact
                        || cwd.is_some_and(|cwd| {
                            cwd_forms.within(&project.paths, Path::new(cwd)).is_some()
                        })
                    {
                        keep.push(item);
                    }
                }
            }

            // A session resumed from another directory is written again there
            // under the same id, so one session can be in several folders: it
            // is listed once, as the copy that moved last.
            keep.sort_by(|a, b| copy_order(b.time, &b.path).cmp(&copy_order(a.time, &a.path)));
            let mut seen = HashSet::new();
            keep.retain(|item| seen.insert(item.id.as_str()));
            keep
        })
        .collect();

    let mut unique: Vec<&Found> = kept.iter().flatten().copied().collect();
    unique.sort_by_key(|item| Arc::as_ptr(&item.details));
    unique.dedup_by_key(|item| Arc::as_ptr(&item.details));
    read_titles(&unique);

    kept.iter()
        .zip(projects.iter().zip(&wanted))
        .map(|(keep, (project, folders))| {
            keep.iter()
                .map(|item| Transcript {
                    id: item.id.clone(),
                    modified: item.modified,
                    active: item.details.active,
                    began: item.details.began,
                    size: item.size,
                    title: item.details.title(&item.path, item.size),
                    cwd: item
                        .details
                        .cwd
                        .as_deref()
                        .and_then(|cwd| cwd_forms.shown(project, &folders.paths, cwd)),
                })
                .collect()
        })
        .collect()
}

/// Reads the titles not yet read, spread over a few threads.
fn read_titles(items: &[&Found]) {
    let queue = Mutex::new(items.iter());
    std::thread::scope(|scope| {
        for _ in 0..SCAN_THREADS.min(items.len()) {
            scope.spawn(|| loop {
                let next = queue
                    .lock()
                    .ok()
                    .and_then(|mut queue| queue.next().copied());
                let Some(item) = next else { break };
                item.details.title(&item.path, item.size);
            });
        }
    });
}

/// How many directories are read at once. Reading a transcript is mostly
/// waiting on the disk, so a handful in flight is faster than one.
const SCAN_THREADS: usize = 8;

/// The directories listed, each by its name, spread over a few threads.
fn scan_directories<'a>(root: &Path, names: &[&'a String]) -> HashMap<&'a str, Vec<Found>> {
    let queue = Mutex::new(names.iter());
    let mut scanned = HashMap::new();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..SCAN_THREADS.min(names.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let next = queue
                            .lock()
                            .ok()
                            .and_then(|mut queue| queue.next().copied());
                        let Some(name) = next else { break };
                        done.push((name.as_str(), scan_directory(&root.join(name))));
                    }
                    done
                })
            })
            .collect();
        for worker in workers {
            scanned.extend(worker.join().unwrap_or_default());
        }
    });
    scanned
}

/// Drops what was kept for directories under `root` that are not among
/// `names` any more.
fn forget_directories(root: &Path, names: &[String]) {
    let Ok(mut kept) = cache().lock() else { return };
    kept.retain(|directory, _| {
        directory.parent() != Some(root)
            || directory
                .file_name()
                .is_some_and(|name| names.iter().any(|known| known.as_str() == name))
    });
}

/// The transcripts in one directory. What is in each is read only when the
/// file's modification time or size is not what it was when it was last read.
fn scan_directory(directory: &Path) -> Vec<Found> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        if let Ok(mut kept) = cache().lock() {
            kept.remove(directory);
        }
        return Vec::new();
    };
    let before: HashMap<OsString, Cached> = cache()
        .lock()
        .ok()
        .and_then(|kept| kept.get(directory).cloned())
        .unwrap_or_default();

    let mut after: HashMap<OsString, Cached> = HashMap::new();
    let mut found = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if !path.extension().is_some_and(|ext| ext == "jsonl") {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
        else {
            continue;
        };
        // Followed through a link, so a linked transcript is the file it
        // points at.
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let stamp = Stamp::of(&meta);
        let name = entry.file_name();
        let details = match before.get(&name) {
            Some(cached) if cached.stamp == stamp => Arc::clone(&cached.details),
            _ => Arc::new(read_details(&path)),
        };
        found.push(Found {
            time: stamp.modified,
            path,
            id,
            modified: stamp
                .modified
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|since| since.as_secs())
                .unwrap_or(0),
            size: stamp.size,
            details: Arc::clone(&details),
        });
        after.insert(name, Cached { stamp, details });
    }
    if let Ok(mut kept) = cache().lock() {
        kept.insert(directory.to_path_buf(), after);
    }
    found
}

/// Where the session ran, from one read of the head of the file.
fn read_details(path: &Path) -> Details {
    OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let head = read_head(path);
    Details {
        cwd: head.as_deref().and_then(cwd_in),
        began: head.as_deref().and_then(first_at),
        active: last_in_tail(path, last_turn_at),
        title: OnceLock::new(),
    }
}

/// When the last user or assistant entry of the tail was written, in seconds
/// since the epoch.
fn last_turn_at(tail: &str) -> Option<u64> {
    tail.lines().rev().find_map(|line| {
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        match value.get("type")?.as_str()? {
            "user" | "assistant" => epoch_seconds(value.get("timestamp")?.as_str()?),
            _ => None,
        }
    })
}

/// Where the session ran, from the first line that says.
fn cwd_in(head: &str) -> Option<String> {
    head.lines().find_map(|line| {
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        value.get("cwd")?.as_str().map(str::to_string)
    })
}

/// Everything below here is the part that can break on any release.
///
/// What Claude Code's own picker shows, in its order: a name the user gave
/// the session (`custom-title`, last one wins), then the name Claude Code
/// gave it (`ai-title`, last one wins), then an older `summary`, then the
/// first thing the user actually said.
fn read_title(path: &Path, size: u64) -> Option<String> {
    let head = read_head(path)?;
    // A file no longer than the head is the head.
    let read;
    let tail = if size <= TITLE_SCAN_BYTES as u64 {
        head.as_str()
    } else {
        read = read_tail(path)?;
        read.as_str()
    };
    if let Some(title) = latest(tail, "custom-title", "customTitle") {
        return Some(tidy(&title));
    }
    if let Some(title) = latest(tail, "ai-title", "aiTitle") {
        return Some(tidy(&title));
    }

    for line in head.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        match value.get("type").and_then(serde_json::Value::as_str) {
            Some("summary") => {
                if let Some(summary) = value.get("summary").and_then(serde_json::Value::as_str) {
                    return Some(tidy(summary));
                }
            }
            Some("user") => {
                if let Some(text) = prompt_text(&value) {
                    return Some(tidy(&text));
                }
            }
            _ => {}
        }
    }
    None
}

/// The name the user gave a session through the agent's rename command,
/// read from the end of its transcript, wherever under the configuration
/// directory the session was filed. None where it was given none.
pub fn given_name(claude_dir: &Path, id: &str) -> Option<String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let file = format!("{id}.jsonl");
    let path = std::fs::read_dir(claude_dir.join("projects"))
        .ok()?
        .flatten()
        .map(|folder| folder.path().join(&file))
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            meta.is_file().then(|| (meta.modified().ok(), path))
        })
        .max_by_key(|(modified, _)| *modified)?
        .1;
    latest(&read_tail(&path)?, "custom-title", "customTitle").map(|title| tidy(&title))
}

/// The newest entry of a kind in the tail, and the field it carries. The
/// kind is checked as text before any parsing: most lines are not it.
fn latest(tail: &str, kind: &str, field: &str) -> Option<String> {
    let marker = format!("\"type\":\"{kind}\"");
    tail.lines().rev().find_map(|line| {
        if !line.contains(&marker) {
            return None;
        }
        let value = serde_json::from_str::<serde_json::Value>(line).ok()?;
        if value.get("type").and_then(serde_json::Value::as_str) != Some(kind) {
            return None;
        }
        let title = value.get(field).and_then(serde_json::Value::as_str)?.trim();
        if title.is_empty() {
            None
        } else {
            Some(title.to_string())
        }
    })
}

/// What the user said in a user entry, as the picker would show it: not the
/// caveats Claude Code writes around slash commands, not a command's output,
/// and a slash command itself by its name. Meta and sidechain entries are
/// not the user's.
fn prompt_text(entry: &serde_json::Value) -> Option<String> {
    let flagged = |key: &str| entry.get(key).and_then(serde_json::Value::as_bool) == Some(true);
    if flagged("isMeta") || flagged("isSidechain") {
        return None;
    }
    let text = first_text(entry)?;
    let text = text.trim();
    // A command the user ran, and what it printed, name nothing.
    if text.starts_with("<local-command-") || text.starts_with("<command-") {
        return None;
    }
    Some(text.to_string())
}

/// Content has been both a bare string and a list of typed blocks. Accept
/// either, and anything else is simply not a title. A block that is a system
/// reminder is not what the user said.
fn first_text(entry: &serde_json::Value) -> Option<String> {
    let content = entry.get("message")?.get("content")?;

    if let Some(text) = content.as_str() {
        return Some(text.to_string());
    }

    content.as_array()?.iter().find_map(|block| {
        let text = block.get("text").and_then(serde_json::Value::as_str)?;
        if text.trim_start().starts_with("<system-reminder>") {
            return None;
        }
        Some(text.to_string())
    })
}

#[cfg(test)]
#[path = "claude_records_tests.rs"]
mod tests;
