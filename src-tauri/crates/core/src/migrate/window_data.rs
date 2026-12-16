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
//! takes its name only once it is whole. It holds a marker, [`DONE`], and a
//! folder with the marker is never copied over again: what an older build
//! writes later stays with the older build. A folder that is there without
//! the marker was made by a build that does not move anything, a
//! development one, and is set aside beside the new one, not removed.

use std::fs::File;
use std::path::{Path, PathBuf};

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
    if !needed(new) {
        return Ok(false);
    }
    let _lock = lock(&crate::home::dir(home))?;
    if !needed(new) {
        return Ok(false);
    }
    match std::fs::metadata(old) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            settle(new)?;
            return Ok(false);
        }
        Err(error) => return Err(format!("could not read {}: {error}", old.display())),
    }
    let partial = beside(new, "moving")?;
    if std::fs::symlink_metadata(&partial).is_ok() {
        std::fs::remove_dir_all(&partial)
            .map_err(|e| format!("could not remove {}: {e}", partial.display()))?;
    }
    if let Err(error) = copy_folder(old, &partial).and_then(|()| settle(&partial)) {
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

/// Copies a folder and what is in it, each with the permissions it had. A
/// link to a file is copied as the file. A link to a folder, which no web
/// view makes, is passed over, as it may lead back to where it is.
fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    let read = |e: std::io::Error| format!("could not read {}: {e}", from.display());
    let permissions = std::fs::metadata(from).map_err(read)?.permissions();
    std::fs::create_dir_all(to)
        .and_then(|()| std::fs::set_permissions(to, permissions))
        .map_err(|e| format!("could not create {}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(read)? {
        let entry = entry.map_err(read)?;
        let name = entry.file_name();
        if LEFT_BEHIND.iter().any(|left| name == *left) {
            continue;
        }
        let (source, target) = (entry.path(), to.join(&name));
        let kind = entry.file_type().map_err(read)?;
        if kind.is_dir() {
            copy_folder(&source, &target)?;
        } else if source.is_file() {
            std::fs::copy(&source, &target)
                .map_err(|e| format!("could not copy {}: {e}", source.display()))?;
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
        assert!(place.run().is_err());
        assert!(needed(&place.new));
        assert_eq!(read(&place.new.join(STORAGE)), "here already");
        assert_eq!(place.names(), [EARLIER_IDENTIFIER, "com.elvalabs.chord"]);
        std::fs::remove_file(&place.old).unwrap();
        write(&place.old.join(STORAGE), "projects");
        assert_eq!(place.run(), Ok(true));
        assert_eq!(read(&place.new.join(STORAGE)), "projects");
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
