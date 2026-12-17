//! The name this computer last had in the account, kept on its disk apart
//! from the account's items, which a sign-out deletes. A later sign-in on
//! the same computer registers it under that name rather than the one the
//! operating system gives.
//!
//! The app keeps it in `machine-name` in its folder, and `chord-remote` in
//! `remote/machine-name` there, since the two register as devices of their
//! own. The file holds the name alone, as text. One that is missing, cannot
//! be read or holds a name no label takes reads as none.

use std::path::{Path, PathBuf};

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

/// The name kept under `folder`, where one is.
pub fn read(folder: &Path, of: Of) -> Option<String> {
    let text = std::fs::read_to_string(path(folder, of)).ok()?;
    let name = text.trim();
    crate::account_here::name_refused(name)
        .is_none()
        .then(|| name.to_string())
}

/// Keeps `name` under `folder`, through a file beside the one kept that is
/// renamed into place. A name no label takes is not kept, and one already
/// kept is not written again.
pub fn keep(folder: &Path, of: Of, name: &str) -> Result<(), String> {
    let name = name.trim();
    if crate::account_here::name_refused(name).is_some()
        || read(folder, of).as_deref() == Some(name)
    {
        return Ok(());
    }
    let file = path(folder, of);
    let dir = file.parent().unwrap_or(folder);
    let beside = dir.join(format!("machine-name.{}.tmp", std::process::id()));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&beside, name))
        .and_then(|()| std::fs::rename(&beside, &file))
        .map_err(|error| {
            let _ = std::fs::remove_file(&beside);
            format!("could not write {}: {error}", file.display())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_kept_name_reads_back_for_its_own_device_alone() {
        let home = Scratch::new("kept-name");
        assert_eq!(read(home.path(), Of::App), None);
        keep(home.path(), Of::App, "  Studio Mac ").unwrap();
        assert_eq!(read(home.path(), Of::App).as_deref(), Some("Studio Mac"));
        assert_eq!(read(home.path(), Of::Remote), None);
        keep(home.path(), Of::Remote, "build-box").unwrap();
        assert_eq!(read(home.path(), Of::Remote).as_deref(), Some("build-box"));
        assert_eq!(read(home.path(), Of::App).as_deref(), Some("Studio Mac"));
    }

    #[test]
    fn a_name_no_label_takes_is_neither_kept_nor_read() {
        let home = Scratch::new("kept-name-refused");
        keep(home.path(), Of::App, "Studio Mac").unwrap();
        keep(home.path(), Of::App, "two\nlines").unwrap();
        keep(home.path(), Of::App, "   ").unwrap();
        assert_eq!(read(home.path(), Of::App).as_deref(), Some("Studio Mac"));
        std::fs::write(path(home.path(), Of::App), "x".repeat(200)).unwrap();
        assert_eq!(read(home.path(), Of::App), None);
    }
}
