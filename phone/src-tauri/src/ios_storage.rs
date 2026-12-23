//! The iPhone's private folder and the keychain shared by the account and saved words.

use std::fs;
use std::path::Path;

use chord_link::account_store::Keychain;

use crate::platform::PlatformError;

const MARKER: &str = ".installed";

fn refused(error: impl std::fmt::Display) -> PlatformError {
    PlatformError::Refused(error.to_string())
}

fn prepare(folder: &Path, chain: &dyn Keychain) -> Result<(), PlatformError> {
    let marker = folder.join(MARKER);
    let installed = match fs::symlink_metadata(&marker) {
        Ok(meta) if meta.is_file() => true,
        Ok(_) => return Err(PlatformError::Unavailable),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(refused(error)),
    };
    if !installed {
        chain
            .clear_service(&[])
            .ok_or(PlatformError::Unavailable)?
            .map_err(refused)?;
    }

    // Deletion can succeed while the phone is locked. Check that the
    // device-only class is writable before allowing any account reads.
    chain.set("phone-opened", b"1").map_err(refused)?;
    chain.delete("phone-opened").map_err(refused)?;
    // A previous launch may have created the marker but failed to flush it.
    // Make both the file and its directory entry durable before handing out
    // a store that can accept new keys.
    fs::File::options()
        .write(true)
        .create_new(!installed)
        .open(marker)
        .and_then(|file| file.sync_all())
        .map_err(refused)?;
    #[cfg(unix)]
    fs::File::open(folder)
        .and_then(|dir| dir.sync_all())
        .map_err(refused)?;
    Ok(())
}

/// Opens the stores once the phone is unlocked. `unlocked` answers when it
/// is, with whether that took waiting. The phone can lock between that
/// answer and the opening, so one failure is tried again, and only a
/// failure on a phone that was unlocked all along is final.
pub fn open_unlocked<T>(
    mut unlocked: impl FnMut() -> Result<bool, PlatformError>,
    mut open: impl FnMut() -> Result<T, PlatformError>,
) -> Result<T, PlatformError> {
    let mut failed = false;
    loop {
        let waited = unlocked()?;
        match open() {
            Err(error) if failed && !waited => return Err(error),
            Err(_) => failed = true,
            opened => return opened,
        }
    }
}

#[cfg(target_os = "ios")]
pub fn keychain() -> Result<std::sync::Arc<dyn Keychain>, PlatformError> {
    use chord_link::account_store::keychain::SystemKeychain;
    use parking_lot::Mutex;
    use std::sync::Arc;

    // Concurrent callers must never start a second wipe after the first
    // caller has been given a usable store.
    static OPEN: Mutex<Option<Arc<dyn Keychain>>> = Mutex::new(None);
    let mut opened = OPEN.lock();
    if let Some(chain) = &*opened {
        return Ok(chain.clone());
    }
    let folder = no_backup_folder()?;
    let chain = Arc::new(SystemKeychain::new().map_err(refused)?);
    prepare(&folder, chain.as_ref())?;
    *opened = Some(chain.clone());
    Ok(chain)
}

#[cfg(target_os = "ios")]
pub fn no_backup_folder() -> Result<std::path::PathBuf, PlatformError> {
    use objc2_foundation::{NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask};

    let support = NSFileManager::defaultManager()
        .URLForDirectory_inDomain_appropriateForURL_create_error(
            NSSearchPathDirectory::ApplicationSupportDirectory,
            NSSearchPathDomainMask::UserDomainMask,
            None,
            true,
        )
        .map_err(refused)?
        .to_file_path()
        .ok_or(PlatformError::Unavailable)?;
    let folder = support.join("Chord");
    exclude(&folder)?;
    Ok(folder)
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn exclude(folder: &Path) -> Result<(), PlatformError> {
    use objc2_foundation::{NSNumber, NSURLIsExcludedFromBackupKey, NSURL};

    fs::create_dir_all(folder).map_err(refused)?;
    let url = NSURL::from_directory_path(folder).ok_or(PlatformError::Unavailable)?;
    // SAFETY: Foundation's backup exclusion resource takes a boolean NSNumber.
    unsafe {
        url.setResourceValue_forKey_error(
            Some(&NSNumber::numberWithBool(true)),
            NSURLIsExcludedFromBackupKey,
        )
    }
    .map_err(refused)?;
    if !excluded(folder)? {
        return Err(PlatformError::Refused(
            "The data folder is still included in backups.".into(),
        ));
    }
    Ok(())
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn excluded(folder: &Path) -> Result<bool, PlatformError> {
    use objc2_foundation::{NSNumber, NSURLIsExcludedFromBackupKey, NSURL};

    // A fresh URL reads the folder's value without a cached result.
    let url = NSURL::from_directory_path(folder).ok_or(PlatformError::Unavailable)?;
    let mut value = None;
    // SAFETY: The out parameter receives Foundation's resource value.
    unsafe { url.getResourceValue_forKey_error(&mut value, NSURLIsExcludedFromBackupKey) }
        .map_err(refused)?;
    Ok(value
        .and_then(|number| number.downcast::<NSNumber>().ok())
        .is_some_and(|number| number.boolValue()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chord_link::account_store::{keychain::MemoryKeychain, KeychainError};
    use chord_link::scratch::Scratch;

    #[cfg(all(target_os = "ios", target_env = "sim"))]
    #[test]
    fn opening_the_keychain_clears_a_previous_installation() {
        use chord_link::account_store::keychain::SystemKeychain;

        // The simulator test app has a fresh container and its own access group.
        let folder = no_backup_folder().unwrap();
        assert!(!folder.join(MARKER).exists());
        SystemKeychain::new()
            .unwrap()
            .set("leftover", b"old")
            .unwrap();

        let chain = keychain().unwrap();
        assert!(chain.get("leftover").unwrap().is_none());
        assert!(folder.join(MARKER).is_file());
        assert!(excluded(&folder).unwrap());
    }

    #[test]
    fn only_a_marker_spares_the_current_installation() {
        let home = Scratch::new("install");
        fs::write(home.join("unrelated"), []).unwrap();
        let chain = MemoryKeychain::service_owner();
        chain.set("phone-unwiped", b"old").unwrap();
        chain.set("unindexed", b"old").unwrap();
        prepare(&home, &chain).unwrap();
        assert_eq!(chain.reads(), 0);
        assert!(chain.items().is_empty());
        assert!(home.join(MARKER).is_file());

        chain.set("account", b"current").unwrap();
        prepare(&home, &chain).unwrap();
        assert_eq!(chain.items()["account"], b"current");
    }

    #[test]
    fn a_partial_wipe_or_a_crash_before_the_marker_restarts_from_scratch() {
        for changes in 0..=3 {
            let home = Scratch::new("interrupted");
            let chain = MemoryKeychain::service_owner();
            chain.set("one", b"old").unwrap();
            chain.set("two", b"old").unwrap();
            chain.stop_after(Some(changes));
            assert!(prepare(&home, &chain).is_err());
            assert!(!home.join(MARKER).exists());
            assert_eq!(chain.reads(), 0);
            chain.stop_after(None);
            prepare(&home, &chain).unwrap();
            assert!(chain.items().is_empty());
            assert!(home.join(MARKER).is_file());
        }
    }

    #[test]
    fn unsupported_or_locked_storage_keeps_the_app_closed() {
        let home = Scratch::new("locked");
        let chain = MemoryKeychain::default();
        chain.set("leftover", b"old").unwrap();
        assert_eq!(prepare(&home, &chain), Err(PlatformError::Unavailable));
        chain.set_service_owner(true);
        chain.refuse(Some(KeychainError::Locked("locked".into())));
        assert!(prepare(&home, &chain).is_err());
        assert_eq!(chain.reads(), 0);
        assert!(!home.join(MARKER).exists());
        chain.refuse(None);
        prepare(&home, &chain).unwrap();
        assert!(chain.items().is_empty());
    }

    /// Opens with these answers to whether it waited for the phone to
    /// unlock and to each opening, and counts the openings.
    fn opened(
        waits: &[Result<bool, PlatformError>],
        openings: &[Result<u8, PlatformError>],
    ) -> (Result<u8, PlatformError>, usize) {
        let (mut waits, mut left) = (waits.iter().cloned(), openings.iter().cloned());
        let end = open_unlocked(|| waits.next().unwrap(), || left.next().unwrap());
        (end, openings.len() - left.len())
    }

    #[test]
    fn a_phone_that_locks_while_the_stores_open_is_waited_for_again() {
        let locked = || Err(PlatformError::Refused("locked".into()));
        assert_eq!(opened(&[Ok(true)], &[Ok(1)]), (Ok(1), 1));
        assert_eq!(
            opened(
                &[Ok(false), Ok(true), Ok(true)],
                &[locked(), locked(), Ok(1)]
            ),
            (Ok(1), 3)
        );
    }

    #[test]
    fn stores_that_fail_on_an_unlocked_phone_stay_closed() {
        let broken = || Err(PlatformError::Refused("broken".into()));
        assert_eq!(
            opened(&[Ok(true), Ok(false)], &[broken(), broken()]),
            (broken(), 2)
        );
        assert_eq!(
            opened(&[Err(PlatformError::Unavailable)], &[]),
            (Err(PlatformError::Unavailable), 0)
        );
    }

    #[test]
    fn a_directory_in_place_of_the_marker_is_an_error() {
        let home = Scratch::new("bad-marker");
        fs::create_dir(home.join(MARKER)).unwrap();
        let chain = MemoryKeychain::service_owner();
        chain.set("account", b"current").unwrap();
        assert!(prepare(&home, &chain).is_err());
        assert_eq!(chain.items()["account"], b"current");
    }

    #[cfg(any(target_os = "ios", target_os = "macos"))]
    #[test]
    fn replacing_saved_words_preserves_the_folders_backup_exclusion() {
        let home = Scratch::absent("backup");
        exclude(&home).unwrap();
        let words = crate::outgoing::Words::new(
            1,
            [1; 16].into(),
            home.path().to_owned(),
            std::sync::Arc::new(MemoryKeychain::default()),
        );
        for _ in 0..2 {
            words.write(r#"{"version":1,"boxes":[]}"#).unwrap();
            assert!(excluded(&home).unwrap());
        }
    }
}
