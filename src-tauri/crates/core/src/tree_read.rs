//! The file tree's read of a working tree: its status and, when the tree
//! lists every file, the listing, each sent as what changed since the read
//! the window holds.
//!
//! A tree of thousands of files moves a few at a time. The core keeps the
//! last answer it gave for each tree, and a window that names the version
//! it holds gets back the entries added, changed and removed since, which
//! is nothing at all when the tree did not move. A window that names no
//! version, or one the core no longer holds, gets the whole answer.
//!
//! A newer read of a tree stops an older one that is still counting the
//! lines of untracked files: its answer would be dropped anyway.
//!
//! One answer is kept per tree, the latest given to anyone. Two windows on
//! one tree, or two desktops on one machine's core, each find the other's
//! version kept and get whole answers, as does a window that dropped an
//! answer the core had already kept. That is correct and costs only what
//! the read cost before it sent what changed.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::{json, Value};

use crate::client::Lacking;
use crate::git::{self, ChangedFile};

/// One part of a read: the whole of it, or what changed since `version`.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Part<T> {
    /// The version this answer brings the window to. The same version as
    /// the one asked from means nothing changed.
    pub version: u64,
    /// Every entry, when the window's version was not the one kept.
    pub full: Option<Vec<T>>,
    /// Entries new since the window's version, or changed: an entry with
    /// a path the window holds takes its place.
    pub added: Vec<T>,
    /// The paths gone since the window's version.
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeRead {
    pub status: Part<ChangedFile>,
    /// None unless the listing was asked for.
    pub files: Option<Part<String>>,
}

struct Kept {
    status: Option<(u64, Vec<ChangedFile>)>,
    files: Option<(u64, Vec<String>)>,
}

/// The trees whose answers are kept; past it the one read longest ago goes.
const KEPT_TREES: usize = 8;

#[derive(Default)]
struct Reads {
    kept: Vec<(PathBuf, Kept)>,
    /// Each tree's latest read, counted up as reads start.
    turns: HashMap<PathBuf, Arc<AtomicU64>>,
}

static READS: Mutex<Option<Reads>> = Mutex::new(None);
static VERSIONS: AtomicU64 = AtomicU64::new(1);

fn next_version() -> u64 {
    VERSIONS.fetch_add(1, Ordering::Relaxed)
}

/// Reads `root`'s status, and its listing when `all` is set, as what
/// changed since the versions the window holds. Fails with
/// `git::SUPERSEDED` when a newer read of the same tree started before
/// this one finished counting.
pub fn read(
    root: &Path,
    status_since: Option<u64>,
    files_since: Option<u64>,
    all: bool,
) -> Result<TreeRead, String> {
    let turn = {
        let mut reads = READS.lock().expect("tree reads lock");
        let reads = reads.get_or_insert_with(Reads::default);
        Arc::clone(reads.turns.entry(root.to_path_buf()).or_default())
    };
    let mine = turn.fetch_add(1, Ordering::SeqCst) + 1;
    let stop = || turn.load(Ordering::SeqCst) != mine;

    let status = git::status_until(root, &stop)?;
    let files = if all {
        Some(git::list_files(root)?)
    } else {
        None
    };
    if stop() {
        return Err(git::SUPERSEDED.to_string());
    }

    let mut reads = READS.lock().expect("tree reads lock");
    let reads = reads.get_or_insert_with(Reads::default);
    let at = match reads.kept.iter().position(|(kept, _)| kept == root) {
        Some(at) => at,
        None => {
            if reads.kept.len() >= KEPT_TREES {
                reads.kept.remove(0);
            }
            reads.kept.push((
                root.to_path_buf(),
                Kept {
                    status: None,
                    files: None,
                },
            ));
            reads.kept.len() - 1
        }
    };
    let (path, mut kept) = reads.kept.remove(at);
    let status = part(&mut kept.status, status_since, status, |file| &file.path);
    let files = files.map(|files| part(&mut kept.files, files_since, files, |path| path));
    reads.kept.push((path, kept));
    Ok(TreeRead { status, files })
}

/// The read through `call`, a connection to another machine's core. A core
/// without `git_tree` is read whole through `git_status` and `git_files`,
/// at version 0, which no read is ever at; `lacking` remembers it has no
/// such read, so later reads ask it no more.
pub fn read_remote(
    call: impl Fn(&str, Value) -> Result<Value, String>,
    lacking: &Lacking,
    root: &str,
    status_since: Option<u64>,
    files_since: Option<u64>,
    all: bool,
) -> Result<Value, String> {
    const METHOD: &str = "git_tree";
    if !lacking.has(METHOD) {
        let params = json!({
            "root": root,
            "statusSince": status_since,
            "filesSince": files_since,
            "all": all,
        });
        match call(METHOD, params) {
            Err(error) if crate::protocol::unknown_method(&error) => lacking.note(METHOD),
            answer => return answer,
        }
    }
    let whole =
        |entries: Value| json!({ "version": 0, "full": entries, "added": [], "removed": [] });
    let status = call("git_status", json!({ "root": root }))?;
    let files = if all {
        whole(call("git_files", json!({ "root": root }))?)
    } else {
        Value::Null
    };
    Ok(json!({ "status": whole(status), "files": files }))
}

/// The answer for one part, and `kept` brought to it.
fn part<T: Clone + PartialEq>(
    kept: &mut Option<(u64, Vec<T>)>,
    since: Option<u64>,
    now: Vec<T>,
    path: impl Fn(&T) -> &str,
) -> Part<T> {
    let held = kept
        .as_ref()
        .filter(|(version, _)| since == Some(*version))
        .map(|(version, entries)| (*version, entries));
    let Some((version, before)) = held else {
        let version = next_version();
        *kept = Some((version, now.clone()));
        return Part {
            version,
            full: Some(now),
            added: Vec::new(),
            removed: Vec::new(),
        };
    };

    let was: HashMap<&str, &T> = before.iter().map(|entry| (path(entry), entry)).collect();
    let is: HashSet<&str> = now.iter().map(&path).collect();
    let added: Vec<T> = now
        .iter()
        .filter(|entry| was.get(path(entry)) != Some(entry))
        .cloned()
        .collect();
    let removed: Vec<String> = before
        .iter()
        .map(&path)
        .filter(|gone| !is.contains(gone))
        .map(str::to_string)
        .collect();
    if added.is_empty() && removed.is_empty() {
        return Part {
            version,
            full: None,
            added,
            removed,
        };
    }
    let version = next_version();
    *kept = Some((version, now));
    Part {
        version,
        full: None,
        added,
        removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::process::Command;

    fn repo(name: &str) -> Scratch {
        let dir = Scratch::new(&format!("tree-read-{name}"));
        let git = |args: &[&str]| {
            let done = Command::new("git")
                .args(args)
                .current_dir(&dir)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@t")
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(dir.join("kept.txt"), "one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "start"]);
        dir
    }

    fn write(dir: &Path, name: &str, text: &str) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A core from before `git_tree`: it answers the two plain reads and
    /// says it has no other, and the calls made are noted.
    fn older_core(
        calls: &Mutex<Vec<String>>,
    ) -> impl Fn(&str, Value) -> Result<Value, String> + '_ {
        move |method, _| {
            calls.lock().unwrap().push(method.to_string());
            match method {
                "git_status" => Ok(
                    json!([{ "path": "a.txt", "status": "A", "add": 1, "del": 0, "binary": false }]),
                ),
                "git_files" => Ok(json!(["a.txt"])),
                other => Err(format!("{} {other}", crate::protocol::NO_SUCH_METHOD)),
            }
        }
    }

    #[test]
    fn an_older_core_is_read_whole_and_asked_for_the_new_read_once() {
        let calls = Mutex::new(Vec::new());
        let lacking = Lacking::default();
        let first = read_remote(older_core(&calls), &lacking, "/r", None, None, true).unwrap();
        assert_eq!(first["status"]["version"], 0);
        assert_eq!(first["status"]["full"][0]["path"], "a.txt");
        assert_eq!(first["files"]["full"], json!(["a.txt"]));
        let again =
            read_remote(older_core(&calls), &lacking, "/r", Some(0), Some(0), false).unwrap();
        assert_eq!(again["files"], Value::Null);
        assert_eq!(
            *calls.lock().unwrap(),
            ["git_tree", "git_status", "git_files", "git_status"]
        );
    }

    #[test]
    fn a_core_with_the_new_read_is_asked_for_it_alone() {
        let calls = Mutex::new(Vec::new());
        let call = |method: &str, params: Value| {
            calls.lock().unwrap().push(method.to_string());
            Ok(params)
        };
        let answer = read_remote(call, &Lacking::default(), "/r", Some(4), None, true).unwrap();
        assert_eq!(answer["statusSince"], 4);
        assert_eq!(answer["filesSince"], Value::Null);
        assert_eq!(*calls.lock().unwrap(), ["git_tree"]);
    }

    #[test]
    fn a_window_with_no_version_gets_everything() {
        let dir = repo("whole");
        write(&dir, "new/a.txt", "a\n");
        let read = read(&dir, None, None, true).unwrap();
        let status = read.status.full.unwrap();
        assert_eq!(status.len(), 1);
        assert_eq!(status[0].path, "new/a.txt");
        assert_eq!(read.files.unwrap().full.unwrap(), ["kept.txt", "new/a.txt"]);
    }

    #[test]
    fn a_tree_that_did_not_move_sends_nothing() {
        let dir = repo("still");
        for at in 0..300 {
            write(&dir, &format!("shots/{at}.txt"), "line\n");
        }
        let first = read(&dir, None, None, true).unwrap();
        let files = first.files.unwrap();
        let again = read(&dir, Some(first.status.version), Some(files.version), true).unwrap();
        assert_eq!(again.status.version, first.status.version);
        assert!(again.status.full.is_none());
        assert!(again.status.added.is_empty() && again.status.removed.is_empty());
        let again_files = again.files.unwrap();
        assert_eq!(again_files.version, files.version);
        assert!(again_files.full.is_none());
        assert!(again_files.added.is_empty() && again_files.removed.is_empty());
    }

    #[test]
    fn a_tree_that_moved_sends_only_what_moved() {
        let dir = repo("moved");
        for at in 0..300 {
            write(&dir, &format!("shots/{at}.txt"), "line\n");
        }
        let first = read(&dir, None, None, true).unwrap();
        let files = first.files.unwrap();

        write(&dir, "shots/new.txt", "a\nb\n");
        write(&dir, "shots/7.txt", "line\nmore\n");
        std::fs::remove_file(dir.join("shots/8.txt")).unwrap();
        let next = read(&dir, Some(first.status.version), Some(files.version), true).unwrap();

        assert_ne!(next.status.version, first.status.version);
        assert!(next.status.full.is_none());
        let mut added: Vec<(String, u32)> = next
            .status
            .added
            .iter()
            .map(|file| (file.path.clone(), file.add))
            .collect();
        added.sort();
        assert_eq!(
            added,
            [
                ("shots/7.txt".to_string(), 2),
                ("shots/new.txt".to_string(), 2)
            ]
        );
        assert_eq!(next.status.removed, ["shots/8.txt"]);
        let next_files = next.files.unwrap();
        assert!(next_files.full.is_none());
        assert_eq!(next_files.added, ["shots/new.txt"]);
        assert_eq!(next_files.removed, ["shots/8.txt"]);
    }

    #[test]
    fn a_version_the_core_no_longer_holds_gets_everything() {
        let dir = repo("stale");
        write(&dir, "a.txt", "a\n");
        let first = read(&dir, None, None, false).unwrap();
        assert!(first.files.is_none());
        let next = read(&dir, Some(first.status.version + 1000), None, true).unwrap();
        assert_eq!(next.status.full.unwrap().len(), 1);
        assert_eq!(next.files.unwrap().full.unwrap(), ["a.txt", "kept.txt"]);
    }

    #[test]
    fn a_newer_read_of_the_tree_stops_an_older_one() {
        let dir = repo("stopped");
        for at in 0..200 {
            write(&dir, &format!("shots/{at}.txt"), "line\n");
        }
        // A read that started before another: its turn is no longer the
        // tree's latest by the time it counts.
        let turn = {
            let mut reads = READS.lock().unwrap();
            let reads = reads.get_or_insert_with(Reads::default);
            Arc::clone(reads.turns.entry(dir.to_path_buf()).or_default())
        };
        let mine = turn.fetch_add(1, Ordering::SeqCst) + 1;
        let newer = std::sync::Once::new();
        let stopped = git::status_until(&dir, &|| {
            // A newer read starts, and finishes, while this one counts.
            newer.call_once(|| {
                read(&dir, None, None, false).unwrap();
            });
            turn.load(Ordering::SeqCst) != mine
        });
        assert_eq!(stopped.unwrap_err(), git::SUPERSEDED);
    }
}
