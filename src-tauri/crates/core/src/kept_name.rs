//! The name this computer last had in an account, kept on its disk apart
//! from the account's items, which a sign-out deletes. A later sign-in on
//! the same computer to the same account registers it under that name
//! rather than the one the operating system gives; a sign-in to another
//! account does not take it.
//!
//! The app keeps it in `machine-name` in its folder, and `chord-remote` in
//! `remote/machine-name` there, since the two register as devices of their
//! own. The file, the user's alone, holds the account's id on its first
//! line and the name on its second. One that is missing, cannot be read,
//! is of another account or holds a name no label takes reads as none.

use std::path::{Path, PathBuf};

use crate::account_crypto::wire::Id;

/// Which device of this computer the name is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    App,
    Remote,
}

/// The file the name is kept in, under `folder`, the app's folder.
pub fn path(folder: &Path, of: Of) -> PathBuf {
    match of {
        Of::App => folder.join("machine-name"),
        Of::Remote => folder.join("remote").join("machine-name"),
    }
}

/// The name kept under `folder` for `account`, where one is.
pub fn read(folder: &Path, of: Of, account: &Id) -> Option<String> {
    let text = std::fs::read_to_string(path(folder, of)).ok()?;
    let (kept_for, name) = text.split_once('\n')?;
    if kept_for.trim().parse::<Id>().ok()? != *account {
        return None;
    }
    let name = name.trim();
    name_refused(name).is_none().then(|| name.to_string())
}

/// Keeps `name` under `folder` for `account`, in place of what was kept
/// for any account, through a file beside it that is renamed into place.
/// A name no label takes is not kept, and one already kept is not written
/// again.
pub fn keep(folder: &Path, of: Of, account: &Id, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name_refused(name).is_some() || read(folder, of, account).as_deref() == Some(name) {
        return Ok(());
    }
    let file = path(folder, of);
    let dir = file.parent().unwrap_or(folder);
    let beside = dir.join(format!("machine-name.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&beside);
    std::fs::create_dir_all(dir)
        .and_then(|()| write_own(&beside, &format!("{account}\n{name}\n")))
        .and_then(|()| std::fs::rename(&beside, &file))
        .map_err(|error| {
            let _ = std::fs::remove_file(&beside);
            format!("could not write {}: {error}", file.display())
        })
}

/// Why a machine's name, without the space around it, is refused, where
/// it is: an account label holds a name of up to 63 bytes. Here, rather
/// than with the account's machinery, since the daemon built without that
/// keeps a name too.
pub fn name_refused(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("a machine needs a name")
    } else if name.len() >= crate::account_crypto::envelope::LABEL_SIZE {
        Some("that name is too long")
    } else if name.chars().any(char::is_control) {
        Some("a name can't hold line breaks or tabs")
    } else {
        None
    }
}

/// Writes `text` to `file` anew, readable by the user alone.
fn write_own(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut opened = options.open(file)?;
    opened.write_all(text.as_bytes())?;
    opened.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_api::fake::machine::id;
    use crate::scratch::Scratch;

    #[test]
    fn a_kept_name_reads_back_for_its_own_device_alone() {
        let home = Scratch::new("kept-name");
        let account = id(1);
        assert_eq!(read(home.path(), Of::App, &account), None);
        keep(home.path(), Of::App, &account, "  Studio Mac ").unwrap();
        assert_eq!(
            read(home.path(), Of::App, &account).as_deref(),
            Some("Studio Mac")
        );
        assert_eq!(read(home.path(), Of::Remote, &account), None);
        keep(home.path(), Of::Remote, &account, "build-box").unwrap();
        assert_eq!(
            read(home.path(), Of::Remote, &account).as_deref(),
            Some("build-box")
        );
        assert_eq!(
            read(home.path(), Of::App, &account).as_deref(),
            Some("Studio Mac")
        );
    }

    #[test]
    fn a_name_kept_in_one_account_is_not_read_in_another() {
        let home = Scratch::new("kept-name-account");
        keep(home.path(), Of::App, &id(1), "Studio Mac").unwrap();
        assert_eq!(read(home.path(), Of::App, &id(2)), None);
        keep(home.path(), Of::App, &id(2), "Work Mac").unwrap();
        assert_eq!(read(home.path(), Of::App, &id(1)), None);
        assert_eq!(
            read(home.path(), Of::App, &id(2)).as_deref(),
            Some("Work Mac")
        );
    }

    #[test]
    fn a_name_no_label_takes_is_neither_kept_nor_read() {
        let home = Scratch::new("kept-name-refused");
        let account = id(1);
        keep(home.path(), Of::App, &account, "Studio Mac").unwrap();
        keep(home.path(), Of::App, &account, "two\nlines").unwrap();
        keep(home.path(), Of::App, &account, "   ").unwrap();
        assert_eq!(
            read(home.path(), Of::App, &account).as_deref(),
            Some("Studio Mac")
        );
        std::fs::write(
            path(home.path(), Of::App),
            format!("{account}\n{}", "x".repeat(200)),
        )
        .unwrap();
        assert_eq!(read(home.path(), Of::App, &account), None);
        std::fs::write(path(home.path(), Of::App), "Studio Mac").unwrap();
        assert_eq!(read(home.path(), Of::App, &account), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_kept_name_is_the_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let home = Scratch::new("kept-name-mode");
        for of in [Of::App, Of::Remote] {
            keep(home.path(), of, &id(1), "Studio Mac").unwrap();
            let mode = std::fs::metadata(path(home.path(), of))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
