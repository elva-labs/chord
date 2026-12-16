//! Brings what the window keeps over from the desktop app's earlier
//! identifier, once, on the first start under the one it has now.
//!
//! The system's web view keeps the window's storage, and the embedded
//! browser's cookies and sites, in a folder named by the app's identifier.
//! To the system a new identifier is a new app with an empty folder, so the
//! earlier one's is copied before the web view opens its own.
//!
//! The earlier folder is read and never changed, so an older build finds
//! its storage as it left it. The copy is made beside the new folder and
//! takes its name only once it is whole. The web view's own processes may
//! outlive the earlier app for a moment, holding its files or still writing
//! them, so a copy that could not read a file, or whose files changed while
//! it was made, is thrown away and made again for up to [`PATIENCE`], and
//! at least once however long the first took. The copy holds a marker,
//! [`DONE`], and a folder with the marker is never copied over again: what
//! an older build writes later stays with the older build. A folder that is
//! there without the marker was made by a build that does not move
//! anything, a development one, and is set aside beside the new one, not
//! removed.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// The desktop app's earlier identifier.
pub const EARLIER_IDENTIFIER: &str = "com.elva-labs.agent-workbench";

/// The marker in the window's folder that says nothing is left to bring.
const DONE: &str = ".from-earlier-identifier";
const DONE_TEXT: &str =
    "Chord has brought over what its window kept under its earlier identifier. Without this file it does so again at its next start.\n";

/// Held in the app's folder while a copy is made, so that two starts at
/// once make one copy.
const LOCK: &str = "window-data.lock";

/// What the web views keep only to be faster, by folder name, and a file
/// WebView2 holds while it runs. They are made again when missing.
const LEFT_BEHIND: [&str; 12] = [
    "NetworkCache",
    "MediaCache",
    "WebKitCache",
    "Cache",
    "Code Cache",
    "GPUCache",
    "ShaderCache",
    "GrShaderCache",
    "GraphiteDawnCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "lockfile",
];

/// How long a copy is tried again for, past the second try, which is always
/// made, and how long after one the next is.
const PATIENCE: Duration = Duration::from_secs(5);
const BETWEEN: Duration = Duration::from_millis(200);

/// Whether the window's folder at `new` has yet to take over the earlier
/// identifier's.
pub fn needed(new: &Path) -> bool {
    !new.join(DONE).exists()
}

/// Copies the earlier identifier's folder, `old`, to `new`, and says
/// whether there was one. `home` is the user's, whose app folder holds the
/// lock. After an error `old` is as it was, nothing half copied is at
/// `new`, and the next run starts over.
pub fn run(home: &Path, old: &Path, new: &Path) -> Result<bool, String> {
    run_for(PATIENCE, home, old, new, &mut || {})
}

/// [`run`], trying for `patience`. `copied` is called after each copy,
/// before it is looked at for changes made meanwhile.
fn run_for(
    patience: Duration,
    home: &Path,
    old: &Path,
    new: &Path,
    copied: &mut dyn FnMut(),
) -> Result<bool, String> {
    if !needed(new) {
        return Ok(false);
    }
    let _lock = lock(&crate::home::dir(home))?;
    if !needed(new) {
        return Ok(false);
    }
    match std::fs::metadata(old) {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {
            settle(new)?;
            return Ok(false);
        }
        Err(error) => return Err(format!("could not read {}: {error}", old.display())),
    }
    let partial = beside(new, "moving")?;
    let started = Instant::now();
    let mut tried_again = false;
    while let Err(failed) = copy_whole(old, &partial, copied) {
        let _ = std::fs::remove_dir_all(&partial);
        // A large folder can take longer than the patience to copy once.
        if failed.lasting || (tried_again && started.elapsed() >= patience) {
            return Err(failed.why);
        }
        tried_again = true;
        std::thread::sleep(BETWEEN);
    }
    if let Err(error) = settle(&partial) {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(error);
    }
    let aside = set_aside(new)?;
    if let Err(error) = super::move_entry(&partial, new) {
        if let Some(aside) = aside {
            let _ = std::fs::rename(aside, new);
        }
        let _ = std::fs::remove_dir_all(&partial);
        return Err(error);
    }
    Ok(true)
}

/// Marks `new` as having nothing left to bring, making it when it is not
/// there: where there was nothing, or the user goes on without it.
pub fn settle(new: &Path) -> Result<(), String> {
    std::fs::create_dir_all(new).map_err(|e| format!("could not create {}: {e}", new.display()))?;
    let marker = new.join(DONE);
    std::fs::write(&marker, DONE_TEXT)
        .map_err(|e| format!("could not write {}: {e}", marker.display()))
}

fn lock(dir: &Path) -> Result<File, String> {
    let path = dir.join(LOCK);
    std::fs::create_dir_all(dir)
        .and_then(|()| {
            File::options()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
        })
        .and_then(|file| file.lock().map(|()| file))
        .map_err(|e| format!("could not lock {}: {e}", path.display()))
}

/// The path beside `folder` with `.word` after its name. An identifier has
/// dots of its own, which `with_extension` would cut at.
fn beside(folder: &Path, word: &str) -> Result<PathBuf, String> {
    let name = folder
        .file_name()
        .ok_or_else(|| format!("{} names no folder", folder.display()))?;
    let mut name = name.to_os_string();
    name.push(format!(".{word}"));
    Ok(folder.with_file_name(name))
}

/// Renames a folder already at `new` to a free name beside it.
fn set_aside(new: &Path) -> Result<Option<PathBuf>, String> {
    if std::fs::symlink_metadata(new).is_err() {
        return Ok(None);
    }
    let mut aside = beside(new, "set-aside")?;
    let mut n = 1;
    while std::fs::symlink_metadata(&aside).is_ok() {
        n += 1;
        aside = beside(new, &format!("set-aside-{n}"))?;
    }
    super::move_entry(new, &aside)?;
    Ok(Some(aside))
}

/// Why a copy was not made.
#[derive(Debug)]
struct Failed {
    why: String,
    /// Trying again in a moment would fail the same way.
    lasting: bool,
}

/// What was done to `path` when `error` came.
fn failed(what: &str, path: &Path, error: &std::io::Error) -> Failed {
    Failed {
        why: format!("could not {what} {}: {error}", path.display()),
        lasting: matches!(
            error.kind(),
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::ReadOnlyFilesystem
        ),
    }
}

/// Each file of a folder that is copied, with its size and when it was last
/// written, by which a write to any of them is told.
type Written = BTreeMap<PathBuf, (u64, SystemTime)>;

/// Copies `old` to `partial`, in place of what a copy cut off left there,
/// and fails when a file came, went or was written while it did: the files
/// of a database copied around a write do not belong together.
fn copy_whole(old: &Path, partial: &Path, copied: &mut dyn FnMut()) -> Result<(), Failed> {
    if std::fs::symlink_metadata(partial).is_ok() {
        std::fs::remove_dir_all(partial).map_err(|e| failed("remove", partial, &e))?;
    }
    let mut before = Written::new();
    written(old, &mut before)?;
    copy_folder(old, partial)?;
    copied();
    let mut after = Written::new();
    written(old, &mut after)?;
    let changed = before
        .iter()
        .find(|(path, was)| after.get(*path) != Some(was))
        .or_else(|| after.iter().find(|(path, _)| !before.contains_key(*path)));
    match changed {
        None => Ok(()),
        Some((path, _)) => Err(Failed {
            why: format!("{} was still being written", path.display()),
            lasting: false,
        }),
    }
}

/// Adds the files of `folder` that a copy of it takes.
fn written(folder: &Path, files: &mut Written) -> Result<(), Failed> {
    for (path, is_dir) in entries(folder)? {
        if is_dir {
            written(&path, files)?;
            continue;
        }
        let about = std::fs::metadata(&path).map_err(|e| failed("read", &path, &e))?;
        let when = about.modified().map_err(|e| failed("read", &path, &e))?;
        files.insert(path, (about.len(), when));
    }
    Ok(())
}

/// The folders and files in `folder` that are copied, and whether each is a
/// folder. A link to a file is taken as the file. A link to a folder, which
/// no web view makes, is passed over, as it may lead back to where it is.
fn entries(folder: &Path) -> Result<Vec<(PathBuf, bool)>, Failed> {
    let read = |e: std::io::Error| failed("read", folder, &e);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(read)? {
        let entry = entry.map_err(read)?;
        let name = entry.file_name();
        if LEFT_BEHIND.iter().any(|left| name == *left) {
            continue;
        }
        let path = entry.path();
        let is_dir = entry.file_type().map_err(read)?.is_dir();
        if is_dir || path.is_file() {
            found.push((path, is_dir));
        }
    }
    Ok(found)
}

/// Copies a folder and what is in it, each with the permissions it had.
fn copy_folder(from: &Path, to: &Path) -> Result<(), Failed> {
    let permissions = std::fs::metadata(from)
        .map_err(|e| failed("read", from, &e))?
        .permissions();
    std::fs::create_dir_all(to)
        .and_then(|()| std::fs::set_permissions(to, permissions))
        .map_err(|e| failed("create", to, &e))?;
    for (source, is_dir) in entries(from)? {
        let Some(name) = source.file_name() else {
            continue;
        };
        let target = to.join(name);
        if is_dir {
            copy_folder(&source, &target)?;
        } else {
            std::fs::copy(&source, &target).map_err(|e| failed("copy", &source, &e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// A home with the folders of both identifiers named, the earlier one
    /// holding the window's storage and a cache.
    struct Place {
        home: Scratch,
        old: PathBuf,
        new: PathBuf,
    }

    const STORAGE: &str = "WebsiteData/Default/salted/LocalStorage/localstorage.sqlite3";

    fn empty(label: &str) -> Place {
        let home = Scratch::new(label);
        let kept = home.join("kept");
        std::fs::create_dir_all(&kept).unwrap();
        Place {
            old: kept.join(EARLIER_IDENTIFIER),
            new: kept.join("com.elvalabs.chord"),
            home,
        }
    }

    fn with_old(label: &str) -> Place {
        let place = empty(label);
        write(&place.old.join(STORAGE), "projects");
        write(&place.old.join("WebsiteData/NetworkCache/blob"), "cached");
        place
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    impl Place {
        fn run(&self) -> Result<bool, String> {
            run(&self.home, &self.old, &self.new)
        }

        /// A run whose first copy takes all its patience, so that it gives
        /// up after the second.
        fn run_out(&self, copied: &mut dyn FnMut()) -> Result<bool, String> {
            run_for(Duration::ZERO, &self.home, &self.old, &self.new, copied)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.new.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    #[test]
    fn the_windows_storage_is_copied_and_the_old_folder_stays() {
        let place = with_old("window-data-copy");
        assert!(needed(&place.new));
        assert_eq!(place.run(), Ok(true));
        assert!(!needed(&place.new));
        assert_eq!(read(&place.new.join(STORAGE)), "projects");
        assert!(!place.new.join("WebsiteData/NetworkCache").exists());
        assert_eq!(read(&place.old.join(STORAGE)), "projects");
        assert!(place.old.join("WebsiteData/NetworkCache/blob").exists());
        assert!(!place.old.join(DONE).exists());
        assert_eq!(place.names(), [EARLIER_IDENTIFIER, "com.elvalabs.chord"]);
    }

    #[test]
    fn a_folder_brought_over_is_not_copied_over_again() {
        let place = with_old("window-data-once");
        place.run().unwrap();
        write(&place.new.join(STORAGE), "newer");
        write(&place.old.join(STORAGE), "an older build's");
        assert_eq!(place.run(), Ok(false));
        assert_eq!(read(&place.new.join(STORAGE)), "newer");
    }

    /// A first install has nothing to bring, and an older build installed
    /// after it does not become something to bring.
    #[test]
    fn a_first_install_takes_nothing_from_an_older_build_run_later() {
        let place = empty("window-data-first");
        assert_eq!(place.run(), Ok(false));
        assert!(!needed(&place.new));
        write(&place.old.join(STORAGE), "an older build's");
        assert_eq!(place.run(), Ok(false));
        assert!(!place.new.join(STORAGE).exists());
    }

    #[test]
    fn a_folder_a_development_build_made_is_set_aside() {
        let place = with_old("window-data-aside");
        write(&place.new.join(STORAGE), "a development build's");
        assert_eq!(place.run(), Ok(true));
        assert_eq!(read(&place.new.join(STORAGE)), "projects");
        let aside = beside(&place.new, "set-aside").unwrap();
        assert_eq!(read(&aside.join(STORAGE)), "a development build's");
    }

    #[test]
    fn a_copy_cut_off_is_made_again_from_the_start() {
        let place = with_old("window-data-cut-off");
        let partial = beside(&place.new, "moving").unwrap();
        write(&partial.join("half"), "of it");
        assert_eq!(place.run(), Ok(true));
        assert!(!place.new.join("half").exists());
        assert_eq!(read(&place.new.join(STORAGE)), "projects");
        assert_eq!(place.names(), [EARLIER_IDENTIFIER, "com.elvalabs.chord"]);
    }

    /// The earlier folder's place is a file here, so reading it fails on
    /// every system and for every user.
    #[test]
    fn a_copy_that_fails_leaves_both_places_and_is_tried_again() {
        let place = empty("window-data-fails");
        std::fs::write(&place.old, "not a folder").unwrap();
        write(&place.new.join(STORAGE), "here already");
        assert!(place.run_out(&mut || {}).is_err());
        assert!(needed(&place.new));
        assert_eq!(read(&place.new.join(STORAGE)), "here already");
        assert_eq!(place.names(), [EARLIER_IDENTIFIER, "com.elvalabs.chord"]);
        std::fs::remove_file(&place.old).unwrap();
        write(&place.old.join(STORAGE), "projects");
        assert_eq!(place.run(), Ok(true));
        assert_eq!(read(&place.new.join(STORAGE)), "projects");
    }

    /// A process of the earlier app writes its storage as each copy is
    /// made, and the copy taken is the first one nothing was written in.
    #[test]
    fn a_copy_written_into_meanwhile_is_made_again() {
        let place = with_old("window-data-written");
        let storage = place.old.join(STORAGE);
        let wal = place.old.join(format!("{STORAGE}-wal"));
        let mut copies = 0;
        let ran = run_for(
            Duration::from_secs(60 * 60),
            &place.home,
            &place.old,
            &place.new,
            &mut || {
                copies += 1;
                match copies {
                    1 => write(&storage, "projects and more"),
                    2 => write(&wal, "a log"),
                    3 => std::fs::remove_file(&wal).unwrap(),
                    _ => {}
                }
            },
        );
        assert_eq!((ran, copies), (Ok(true), 4));
        assert_eq!(read(&place.new.join(STORAGE)), "projects and more");
        assert!(!place.new.join(format!("{STORAGE}-wal")).exists());
        assert_eq!(place.names(), [EARLIER_IDENTIFIER, "com.elvalabs.chord"]);
    }

    #[test]
    fn a_copy_still_written_into_at_the_end_is_not_taken() {
        let place = with_old("window-data-torn");
        let storage = place.old.join(STORAGE);
        let mut copies = 0;
        let error = place
            .run_out(&mut || {
                copies += 1;
                write(&storage, "projects and more");
            })
            .unwrap_err();
        assert_eq!(copies, 2);
        assert!(error.contains("was still being written"), "{error}");
        assert!(needed(&place.new));
        assert_eq!(place.names(), [EARLIER_IDENTIFIER]);
        assert_eq!(place.run(), Ok(true));
        assert_eq!(read(&place.new.join(STORAGE)), "projects and more");
    }

    #[test]
    fn a_first_copy_slower_than_the_patience_is_made_again() {
        let place = with_old("window-data-slow");
        let storage = place.old.join(STORAGE);
        let mut copies = 0;
        let ran = place.run_out(&mut || {
            copies += 1;
            if copies == 1 {
                write(&storage, "projects and more");
            }
        });
        assert_eq!((ran, copies), (Ok(true), 2));
        assert_eq!(read(&place.new.join(STORAGE)), "projects and more");
    }

    /// Caches are not copied, so a write to one tears nothing.
    #[test]
    fn a_cache_written_meanwhile_does_not_matter() {
        let place = with_old("window-data-cache");
        let cache = place.old.join("WebsiteData/NetworkCache/blob");
        let ran = place.run_out(&mut || write(&cache, "cached and more"));
        assert_eq!(ran, Ok(true));
    }

    #[test]
    fn going_on_without_it_is_not_asked_again() {
        let place = with_old("window-data-without");
        settle(&place.new).unwrap();
        assert_eq!(place.run(), Ok(false));
        assert!(!place.new.join(STORAGE).exists());
        assert_eq!(read(&place.old.join(STORAGE)), "projects");
    }

    #[cfg(unix)]
    #[test]
    fn the_copy_is_as_private_as_the_folder_it_is_of() {
        use std::os::unix::fs::PermissionsExt;
        let place = with_old("window-data-private");
        let private = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(&place.old, private).unwrap();
        place.run().unwrap();
        let mode = std::fs::metadata(&place.new).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}
