//! A keychain in files, for a machine with no keychain of its own, such as a
//! Linux server without a Secret Service. It keeps the account's items the
//! way an ssh private key is kept: in a folder of the user's own that only
//! they can open, one file per item that only they can read.
//!
//! The folder is made 0700 and checked at every call: a folder that is a
//! symbolic link, or is another user's, is refused, and one that others can
//! open is made 0700 again. An item is written to a new file 0600 beside
//! it, synced, and renamed over the old one, and the folder is synced
//! after, so that an item is replaced whole or not at all. An item is read
//! without following a symbolic link, and only when it is a plain file of
//! the user's own; one that others may read or write is made 0600 again
//! before it is read. Item names are mapped to file names of letters, digits,
//! `-`, `_` and `%` escapes, so that no name reaches outside the folder; a
//! file being written begins with a dot, which no item's file does.
//!
//! The files keep the record from other users of the machine. Unlike a
//! system keychain they do not keep it from someone who reads the disk
//! while the machine is off, unless the disk is encrypted.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::{Keychain, KeychainError};

/// The account's items as files in one folder.
pub struct FileKeychain {
    folder: PathBuf,
}

impl FileKeychain {
    /// The items in `folder`, which is made, with the folders above it,
    /// when it is not there.
    pub fn new(folder: &Path) -> Result<Self, KeychainError> {
        let keychain = FileKeychain {
            folder: folder.to_path_buf(),
        };
        keychain.folder()?;
        Ok(keychain)
    }

    /// The folder, made when missing and checked.
    fn folder(&self) -> Result<&Path, KeychainError> {
        let folder = &self.folder;
        if !folder.exists() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)
                .map_err(|error| failed("could not be made", error))?;
        }
        let meta =
            fs::symlink_metadata(folder).map_err(|error| failed("could not be read", error))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(KeychainError::Files(format!(
                "the account's folder {} is not a folder",
                folder.display()
            )));
        }
        if meta.uid() != effective_user() {
            return Err(KeychainError::Files(format!(
                "the account's folder {} belongs to another user",
                folder.display()
            )));
        }
        if meta.mode() & 0o077 != 0 {
            fs::set_permissions(folder, Permissions::from_mode(0o700))
                .map_err(|error| failed("could not be made private", error))?;
        }
        Ok(folder)
    }

    fn path(&self, name: &str) -> Result<PathBuf, KeychainError> {
        Ok(self.folder()?.join(file_name(name)))
    }

    /// Syncs the folder, so that a rename or a removal in it lasts.
    fn sync_folder(&self) -> Result<(), KeychainError> {
        File::open(&self.folder)
            .and_then(|folder| folder.sync_all())
            .map_err(|error| failed("could not be synced", error))
    }
}

impl Keychain for FileKeychain {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
        let path = self.path(name)?;
        let mut file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed("holds an item that could not be opened", error)),
        };
        let meta = file
            .metadata()
            .map_err(|error| failed("holds an item that could not be read", error))?;
        if !meta.is_file() || meta.uid() != effective_user() {
            return Err(KeychainError::Files(format!(
                "the account's folder {} holds an item that is not a file of this user's",
                self.folder.display()
            )));
        }
        if meta.mode() & 0o077 != 0 {
            file.set_permissions(Permissions::from_mode(0o600))
                .map_err(|error| failed("holds an item that could not be made private", error))?;
        }
        let mut bytes = Zeroizing::new(Vec::with_capacity(meta.len() as usize));
        file.read_to_end(&mut bytes)
            .map_err(|error| failed("holds an item that could not be read", error))?;
        Ok(Some(bytes))
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
        let path = self.path(name)?;
        let temporary = self
            .folder
            .join(format!(".{}.{}", file_name(name), random()));
        let written = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&temporary)?;
            file.write_all(value)?;
            file.sync_all()?;
            fs::rename(&temporary, &path)
        })();
        if let Err(error) = written {
            let _ = fs::remove_file(&temporary);
            return Err(failed("could not be written", error));
        }
        self.sync_folder()
    }

    fn delete(&self, name: &str) -> Result<(), KeychainError> {
        match fs::remove_file(self.path(name)?) {
            Ok(()) => self.sync_folder(),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(failed("holds an item that could not be removed", error)),
        }
    }

    fn item_limit(&self) -> usize {
        usize::MAX
    }
}

/// An item's name as a file name: letters, digits, `-` and `_` as they
/// are, and every other byte as `%` and two hex digits.
pub(crate) fn file_name(name: &str) -> String {
    let mut file = String::with_capacity(name.len());
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_') {
            file.push(byte as char);
        } else {
            file.push_str(&format!("%{byte:02X}"));
        }
    }
    file
}

/// Eight random bytes in hex, which name a file being written.
fn random() -> String {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("the operating system's generator gives random bytes");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn effective_user() -> u32 {
    // SAFETY: geteuid takes nothing and cannot fail.
    unsafe { libc::geteuid() }
}

/// An error in words. The text names the folder and the system's reason,
/// never an item's bytes.
fn failed(what: &str, error: std::io::Error) -> KeychainError {
    KeychainError::Files(format!("the account's folder {what}: {error}"))
}

#[cfg(test)]
mod tests;
