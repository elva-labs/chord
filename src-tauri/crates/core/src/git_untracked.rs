//! The files inside the untracked folders of a tree, read again only where
//! a folder changed.
//!
//! Git lists an untracked folder's files by walking all of it on every
//! status. A folder of thousands of new files moves a few at a time, so the
//! listing of each folder is kept with the folder's stamp: its modification
//! time, which changes whenever an entry is added, removed or renamed in it,
//! and on Unix its change time and inode, which no tool can set back. A
//! folder whose stamp is unchanged is not read again; one whose stamp moved
//! is read again, and of its entries only the new ones are asked whether git
//! ignores them.
//!
//! What git ignores is part of a listing, so a listing is kept only while
//! the rules it was made under stand: the folder's own `.gitignore`, the
//! `.gitignore` of every folder above it, the repository's `info/exclude`
//! and the global excludes file. A change to any of them, a folder never
//! listed, or names git would spell otherwise, has the folder walked by git
//! again.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use git2::Repository;

/// What a folder or a file of rules is known by between two reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Stamp {
    modified: SystemTime,
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(unix)]
    inode: (u64, u64),
}

impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Some(Self {
            modified: meta.modified().ok()?,
            #[cfg(unix)]
            changed: (meta.ctime(), meta.ctime_nsec()),
            #[cfg(unix)]
            inode: (meta.dev(), meta.ino()),
        })
    }

    /// The latest time the stamp holds.
    fn latest(&self) -> SystemTime {
        #[cfg(unix)]
        {
            let (secs, nanos) = self.changed;
            let changed = u64::try_from(secs).ok().map(|secs| {
                SystemTime::UNIX_EPOCH
                    + std::time::Duration::new(secs, u32::try_from(nanos).unwrap_or(0))
            });
            if let Some(changed) = changed.filter(|changed| *changed > self.modified) {
                return changed;
            }
        }
        self.modified
    }
}

/// A file of rules as it stood when a listing was made under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Rules {
    Absent,
    At(Stamp),
    /// Changed too lately to be told from a change to come; never the same
    /// as the file read again.
    Young,
}

impl Rules {
    /// The file at `path` as it stands.
    fn now(path: &Path) -> Self {
        Stamp::of(path).map_or(Rules::Absent, Rules::At)
    }

    /// The file at `path`, kept to be compared with `now` later.
    fn kept(path: &Path) -> Self {
        match Rules::now(path) {
            Rules::At(stamp) if trusted(stamp).is_none() => Rules::Young,
            rules => rules,
        }
    }
}

/// What one folder held when it was listed.
#[derive(Clone, Debug)]
struct Listing {
    /// None when the folder changed too lately to be trusted, which has it
    /// read again next time.
    stamp: Option<Stamp>,
    /// The folder's own `.gitignore`.
    rules: Rules,
    /// The names of the files in it git does not ignore.
    files: Vec<String>,
    /// The names of the folders in it git does not ignore, other than
    /// repositories of their own.
    folders: Vec<String>,
}

/// The listings kept for one tree.
#[derive(Default)]
struct Kept {
    /// Each untracked folder at the top, by the rules above it it was
    /// listed under.
    tops: HashMap<String, u64>,
    /// Every folder listed, by its place under the tree.
    folders: HashMap<String, Listing>,
    /// The files gone from the tree when git last walked it whole, and the
    /// renames into untracked folders it found for them.
    renames: Option<(Vec<String>, Renames)>,
}

/// Files renamed in the tree, from where to where.
pub(crate) type Renames = Vec<(String, String)>;

/// The trees whose listings are kept; past it the one read longest ago goes.
const KEPT_TREES: usize = 8;

static KEPT: Mutex<Vec<(PathBuf, Kept)>> = Mutex::new(Vec::new());

/// The untracked files under the untracked folders `tops`, as git names
/// them in a status that does not look into them (`dir/`). A top that is a
/// repository of its own is left out, as git leaves it out. None when the
/// repository has no working tree.
pub(crate) fn files_under(repo: &Repository, tops: &[&str]) -> Option<Vec<String>> {
    let workdir = repo.workdir()?.to_path_buf();
    let mut kept = take(&workdir);
    let mut fresh = Kept {
        renames: kept.renames.take(),
        ..Kept::default()
    };
    let reader = Reader::new(repo, &workdir);
    let mut files = Vec::new();
    let mut cold = Vec::new();
    for top in tops {
        let top = top.trim_end_matches('/');
        if workdir.join(top).join(".git").exists() {
            continue;
        }
        let stamp = reader.stamp(top);
        let warm = (stamp.is_some() && kept.tops.get(top) == stamp.as_ref())
            .then(|| reader.expand(top, &kept.folders, &mut fresh.folders))
            .flatten();
        match (warm, stamp) {
            (Some(found), Some(stamp)) => {
                files.extend(found);
                fresh.tops.insert(top.to_string(), stamp);
            }
            _ => cold.push((top.to_string(), stamp)),
        }
    }
    drop(kept);
    if !cold.is_empty() {
        let tops: Vec<&str> = cold.iter().map(|(top, _)| top.as_str()).collect();
        let (found, listed) = reader.walk(&tops)?;
        files.extend(found);
        for (top, stamp) in cold {
            if let Some(stamp) = stamp.filter(|_| listed.contains_key(&top)) {
                fresh.tops.insert(top, stamp);
            }
        }
        fresh.folders.extend(listed);
    }
    put(workdir, fresh);
    Some(files)
}

/// The renames git found into untracked folders when the files `deleted`
/// were last gone from the tree, if they were the same files.
pub(crate) fn kept_renames(workdir: &Path, deleted: &[String]) -> Option<Renames> {
    let kept = KEPT.lock().expect("untracked listings lock");
    let (_, kept) = kept.iter().find(|(tree, _)| tree == workdir)?;
    let (was, renames) = kept.renames.as_ref()?;
    (was.as_slice() == deleted).then(|| renames.clone())
}

/// Keeps the renames git found for the files `deleted` walking the tree
/// whole.
pub(crate) fn keep_renames(workdir: &Path, deleted: Vec<String>, renames: Renames) {
    let mut kept = take(workdir);
    kept.renames = Some((deleted, renames));
    put(workdir.to_path_buf(), kept);
}

fn take(workdir: &Path) -> Kept {
    let mut kept = KEPT.lock().expect("untracked listings lock");
    match kept.iter().position(|(tree, _)| tree == workdir) {
        Some(at) => kept.remove(at).1,
        None => Kept::default(),
    }
}

fn put(workdir: PathBuf, fresh: Kept) {
    let mut kept = KEPT.lock().expect("untracked listings lock");
    kept.retain(|(tree, _)| *tree != workdir);
    if kept.len() >= KEPT_TREES {
        kept.remove(0);
    }
    kept.push((workdir, fresh));
}

/// How recent a stamp may be and still be trusted. A folder or file
/// changed within one tick of its filesystem's clock of being read keeps
/// the stamp it was read at, so one that young is read again. FAT rounds to
/// two seconds, and a network mount's clock may run a little behind.
const RACY: std::time::Duration = std::time::Duration::from_secs(3);

/// The stamp to keep, or None when it is too young to trust.
fn trusted(stamp: Stamp) -> Option<Stamp> {
    let young = now()
        .duration_since(stamp.latest())
        .map_or(true, |age| age < RACY);
    (!young).then_some(stamp)
}

#[cfg(not(test))]
fn now() -> SystemTime {
    SystemTime::now()
}

#[cfg(test)]
thread_local! {
    /// How far ahead of the clock a test reads, so what it just wrote
    /// counts as old.
    static AHEAD: std::cell::Cell<std::time::Duration> =
        const { std::cell::Cell::new(std::time::Duration::ZERO) };
}

#[cfg(test)]
fn now() -> SystemTime {
    SystemTime::now() + AHEAD.with(std::cell::Cell::get)
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

struct Reader<'a> {
    repo: &'a Repository,
    workdir: &'a Path,
    /// The rules every folder shares, as they stand.
    shared: Vec<Rules>,
    /// Whether git spells names in Unicode's composed form, which a folder
    /// read here may not.
    composes: bool,
}

impl<'a> Reader<'a> {
    fn new(repo: &'a Repository, workdir: &'a Path) -> Self {
        let config = repo.config().ok();
        let excludes = config
            .as_ref()
            .and_then(|config| config.get_path("core.excludesFile").ok())
            .or_else(default_excludes);
        let exclude = repo.commondir().join("info").join("exclude");
        let shared = vec![
            Rules::kept(&exclude),
            excludes.as_deref().map_or(Rules::Absent, Rules::kept),
        ];
        let composes = config
            .and_then(|config| config.get_bool("core.precomposeunicode").ok())
            .unwrap_or(false);
        Self {
            repo,
            workdir,
            shared,
            composes,
        }
    }

    /// The rules a top folder is listed under from outside it: those every
    /// folder shares, and the `.gitignore` of each folder above it. None
    /// when any of them changed too lately to be trusted.
    fn stamp(&self, top: &str) -> Option<u64> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let mut rules = self.shared.clone();
        let mut above = Path::new(top).parent();
        while let Some(folder) = above {
            rules.push(Rules::kept(&self.workdir.join(folder).join(".gitignore")));
            above = folder.parent();
        }
        if rules.contains(&Rules::Young) {
            return None;
        }
        rules.hash(&mut hasher);
        Some(hasher.finish())
    }

    fn named(&self, name: &std::ffi::OsStr) -> Option<String> {
        let name = name.to_str()?;
        (!self.composes || name.is_ascii()).then(|| name.to_string())
    }

    fn ignored(&self, path: &str) -> bool {
        self.repo
            .status_should_ignore(Path::new(path))
            .unwrap_or(false)
    }

    /// The files under `top` from the listings kept, each folder whose
    /// time moved read again. None when a folder was never listed, its own
    /// rules changed, or a name in it cannot be read here.
    fn expand(
        &self,
        top: &str,
        kept: &HashMap<String, Listing>,
        fresh: &mut HashMap<String, Listing>,
    ) -> Option<Vec<String>> {
        let mut files = Vec::new();
        let mut queue = VecDeque::from([top.to_string()]);
        let mut listed = Vec::new();
        while let Some(folder) = queue.pop_front() {
            let full = self.workdir.join(&folder);
            let before = kept.get(&folder)?;
            if before.rules != Rules::now(&full.join(".gitignore")) {
                return None;
            }
            let now = Stamp::of(&full)?;
            let listing = if before.stamp == Some(now) {
                before.clone()
            } else {
                self.relist(&folder, before, now)?
            };
            for name in &listing.files {
                files.push(join(&folder, name));
            }
            for name in &listing.folders {
                queue.push_back(join(&folder, name));
            }
            listed.push((folder, listing));
        }
        fresh.extend(listed);
        Some(files)
    }

    /// `folder` read again, the names it held before taken as they were.
    fn relist(&self, folder: &str, before: &Listing, stamp: Stamp) -> Option<Listing> {
        let files: HashSet<&str> = before.files.iter().map(String::as_str).collect();
        let folders: HashSet<&str> = before.folders.iter().map(String::as_str).collect();
        let full = self.workdir.join(folder);
        let mut listing = Listing {
            stamp: trusted(stamp),
            rules: before.rules,
            files: Vec::new(),
            folders: Vec::new(),
        };
        for entry in std::fs::read_dir(&full).ok()?.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = self.named(&entry.file_name())?;
            let path = join(folder, &name);
            if kind.is_dir() {
                if full.join(&name).join(".git").exists() {
                    continue;
                }
                if folders.contains(name.as_str()) || !self.ignored(&path) {
                    listing.folders.push(name);
                }
            } else if (kind.is_file() || kind.is_symlink())
                && (files.contains(name.as_str()) || !self.ignored(&path))
            {
                listing.files.push(name);
            }
        }
        Some(listing)
    }

    /// The files under `tops` as git lists them, and a listing of each
    /// folder under them. A top any of whose files is in no folder listed
    /// here, because a name in it cannot be read here, gets no listing.
    fn walk(&self, tops: &[&str]) -> Option<(Vec<String>, HashMap<String, Listing>)> {
        // The folders and their times first, so that a folder changing
        // while git walks it is listed again on the next read.
        let mut listed: HashMap<String, Listing> = HashMap::new();
        let mut unreadable: HashSet<String> = HashSet::new();
        for top in tops {
            let mut queue = VecDeque::from([top.to_string()]);
            while let Some(folder) = queue.pop_front() {
                let full = self.workdir.join(&folder);
                let Some(now) = Stamp::of(&full) else {
                    continue;
                };
                let mut listing = Listing {
                    stamp: trusted(now),
                    rules: Rules::kept(&full.join(".gitignore")),
                    files: Vec::new(),
                    folders: Vec::new(),
                };
                let Ok(entries) = std::fs::read_dir(&full) else {
                    continue;
                };
                for entry in entries.flatten() {
                    if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                        continue;
                    }
                    let Some(name) = self.named(&entry.file_name()) else {
                        unreadable.insert(top.to_string());
                        continue;
                    };
                    let path = join(&folder, &name);
                    if full.join(&name).join(".git").exists() || self.ignored(&path) {
                        continue;
                    }
                    listing.folders.push(name);
                    queue.push_back(path);
                }
                listed.insert(folder, listing);
            }
        }

        let mut options = crate::git::read_status_options();
        options
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .include_ignored(false)
            .exclude_submodules(true)
            .disable_pathspec_match(true);
        for top in tops {
            options.pathspec(format!("{top}/")).ok()?;
        }
        let statuses = self.repo.statuses(Some(&mut options)).ok()?;
        let mut files = Vec::new();
        for entry in statuses.iter() {
            if !entry.status().is_wt_new() {
                continue;
            }
            let Ok(path) = entry.path() else { continue };
            if path.ends_with('/') {
                continue;
            }
            files.push(path.to_string());
            // Every top is listed above, so a file directly in one has its
            // folder here too.
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            match listed.get_mut(folder) {
                Some(listing) => listing.files.push(name.to_string()),
                None => {
                    if let Some(top) = tops.iter().find(|top| path.starts_with(&format!("{top}/")))
                    {
                        unreadable.insert(top.to_string());
                    }
                }
            }
        }
        listed.retain(|folder, _| {
            !unreadable
                .iter()
                .any(|top| folder == top || folder.starts_with(&format!("{top}/")))
        });
        Some((files, listed))
    }
}

/// Git's own place for the global excludes file when none is named.
fn default_excludes() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::api::home_directory().map(|home| home.join(".config")))?;
    Some(config.join("git").join("ignore"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn write(dir: &Path, name: &str) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "a\n").unwrap();
    }

    /// The untracked files as git lists them walking everything.
    fn walked(repo: &Repository) -> Vec<String> {
        let mut options = crate::git::read_status_options();
        options.include_untracked(true).recurse_untracked_dirs(true);
        let mut files: Vec<String> = repo
            .statuses(Some(&mut options))
            .unwrap()
            .iter()
            .filter(|entry| entry.status().is_wt_new())
            .filter_map(|entry| entry.path().ok().map(str::to_string))
            .filter(|path| !path.ends_with('/'))
            .collect();
        files.sort();
        files
    }

    /// The untracked files from the listings, git asked only for the
    /// untracked folders at the top.
    fn listed(repo: &Repository) -> Vec<String> {
        let mut options = crate::git::read_status_options();
        options
            .include_untracked(true)
            .recurse_untracked_dirs(false);
        let statuses = repo.statuses(Some(&mut options)).unwrap();
        let mut files = Vec::new();
        let mut tops = Vec::new();
        for entry in statuses.iter().filter(|entry| entry.status().is_wt_new()) {
            let path = entry.path().unwrap().to_string();
            if path.ends_with('/') {
                tops.push(path);
            } else {
                files.push(path);
            }
        }
        let tops: Vec<&str> = tops.iter().map(String::as_str).collect();
        files.extend(files_under(repo, &tops).unwrap());
        files.sort();
        files
    }

    /// Reads as if everything written so far were old enough to trust.
    fn ahead() {
        AHEAD.with(|ahead| ahead.set(std::time::Duration::from_secs(60)));
    }

    fn kept_tops(workdir: &Path) -> usize {
        let kept = KEPT.lock().unwrap();
        kept.iter()
            .find(|(tree, _)| tree == workdir)
            .map_or(0, |(_, kept)| kept.tops.len())
    }

    fn kept_folders(workdir: &Path) -> usize {
        let kept = KEPT.lock().unwrap();
        kept.iter()
            .find(|(tree, _)| tree == workdir)
            .map_or(0, |(_, kept)| kept.folders.len())
    }

    /// Every folder under `dir` set to one time long ago.
    #[cfg(unix)]
    fn age(dir: &Path) {
        let then = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let mut queue = VecDeque::from([dir.to_path_buf()]);
        while let Some(folder) = queue.pop_front() {
            for entry in std::fs::read_dir(&folder).unwrap().flatten() {
                if entry.file_type().unwrap().is_dir() && entry.file_name() != ".git" {
                    queue.push_back(entry.path());
                }
            }
            std::fs::File::open(&folder)
                .unwrap()
                .set_modified(then)
                .unwrap();
        }
    }

    fn tree(name: &str) -> (Scratch, Repository) {
        let dir = Scratch::new(&format!("untracked-{name}"));
        let repo = Repository::init(&dir).unwrap();
        std::fs::write(dir.join(".gitignore"), "node_modules/\n").unwrap();
        for name in [
            "v2/a/one.md",
            "v2/a/deep/two.md",
            "v2/b/three.md",
            "v2/b/skip.log",
            "v2/node_modules/x/y.js",
            "v2/empty-of-all-but-ignored/z.log",
            "solo/file.txt",
            "[id]/sub/page.tsx",
        ] {
            write(&dir, name);
        }
        #[cfg(unix)]
        write(&dir, "a*b/sub/f.txt");
        std::fs::write(dir.join("v2/.gitignore"), "*.log\n").unwrap();
        Repository::init(dir.join("v2/clone")).unwrap();
        write(&dir, "v2/clone/inside.txt");
        #[cfg(unix)]
        std::os::unix::fs::symlink("a", dir.join("v2/link")).unwrap();
        (dir, repo)
    }

    // Listed from scratch, the files are git's, ignored ones, a repository
    // of its own and its files left out as git leaves them.
    #[test]
    fn a_folder_listed_afresh_holds_what_git_walks() {
        let (dir, repo) = tree("afresh");
        assert_eq!(listed(&repo), walked(&repo));
        assert!(!walked(&repo).iter().any(|path| path.contains("clone")));
        // Folder names are names, not patterns.
        assert!(listed(&repo).contains(&"[id]/sub/page.tsx".to_string()));
        #[cfg(unix)]
        assert!(listed(&repo).contains(&"a*b/sub/f.txt".to_string()));
        assert!(kept_folders(repo.workdir().unwrap()) > 0);
        drop(dir);
    }

    // A folder that changed is read again, its new entries asked about
    // and its old ones kept; one that did not is taken as listed.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_changed_is_read_again() {
        let (dir, repo) = tree("changed");
        ahead();
        listed(&repo);
        age(&dir);
        assert_eq!(listed(&repo), walked(&repo));

        write(&dir, "v2/a/deep/new.md");
        write(&dir, "v2/a/deep/new.log");
        assert_eq!(listed(&repo), walked(&repo));
        assert!(listed(&repo).contains(&"v2/a/deep/new.md".to_string()));

        std::fs::remove_file(dir.join("v2/a/one.md")).unwrap();
        assert_eq!(listed(&repo), walked(&repo));

        // A new folder, a new repository in a folder, and a link.
        write(&dir, "v2/b/fresh/four.md");
        Repository::init(dir.join("v2/a/deep/sub")).unwrap();
        std::os::unix::fs::symlink("b", dir.join("v2/a/link")).unwrap();
        assert_eq!(listed(&repo), walked(&repo));

        // A file made with the folder's time set back after it is still
        // seen: setting the time moves the change time.
        age(&dir);
        listed(&repo);
        write(&dir, "v2/b/hidden.md");
        age(&dir);
        assert!(listed(&repo).contains(&"v2/b/hidden.md".to_string()));
        assert_eq!(listed(&repo), walked(&repo));
    }

    // A folder replaced by another of the same time is another folder.
    #[cfg(unix)]
    #[test]
    fn a_folder_replaced_by_one_of_the_same_time_is_read_again() {
        let (dir, repo) = tree("replaced");
        ahead();
        write(&dir, "elsewhere/b/other.md");
        age(&dir);
        listed(&repo);
        std::fs::remove_dir_all(dir.join("v2/b")).unwrap();
        std::fs::rename(dir.join("elsewhere/b"), dir.join("v2/b")).unwrap();
        age(&dir);
        assert_eq!(listed(&repo), walked(&repo));
        assert!(listed(&repo).contains(&"v2/b/other.md".to_string()));
    }

    // A listing made under a rule file changed a moment ago is not kept,
    // since a second change within the same tick would look the same.
    #[test]
    fn a_listing_under_rules_just_changed_is_not_kept() {
        let (dir, repo) = tree("young-rules");
        std::fs::write(dir.join(".gitignore"), "node_modules/\n").unwrap();
        assert_eq!(listed(&repo), walked(&repo));
        assert_eq!(kept_tops(repo.workdir().unwrap()), 0);
        ahead();
        assert_eq!(listed(&repo), walked(&repo));
        assert!(kept_tops(repo.workdir().unwrap()) > 0);
    }

    // A change to any rule a listing was made under has git walk the
    // folder again.
    #[cfg(unix)]
    #[test]
    fn a_change_to_the_rules_walks_again() {
        let (dir, repo) = tree("rules");
        ahead();
        listed(&repo);
        age(&dir);
        std::fs::write(dir.join(".gitignore"), "node_modules/\n*.md\n").unwrap();
        assert_eq!(listed(&repo), walked(&repo));
        assert!(!listed(&repo).iter().any(|path| path.ends_with(".md")));

        age(&dir);
        std::fs::write(dir.join("v2/.gitignore"), "").unwrap();
        age(&dir);
        assert_eq!(listed(&repo), walked(&repo));
        assert!(listed(&repo).contains(&"v2/b/skip.log".to_string()));

        std::fs::write(dir.join(".git/info/exclude"), "b/\n").unwrap();
        assert_eq!(listed(&repo), walked(&repo));
        assert!(!listed(&repo).iter().any(|path| path.starts_with("v2/b/")));
    }
}
