//! The machine id a signed-in `chord-remote` names itself by.

use std::path::{Path, PathBuf};

/// Where `chord-remote` keeps its machine id.
pub fn machine_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("remote").join("machine")
}

/// The machine id `chord-remote` names itself by in `hello`, made and
/// kept the first time it is asked for. It is never sent to the account.
pub fn machine_id(home: &Path) -> std::io::Result<String> {
    let path = machine_path(home);
    if let Ok(kept) = std::fs::read_to_string(&path) {
        let kept = kept.trim();
        if !kept.is_empty() {
            return Ok(kept.to_string());
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("partial");
    std::fs::write(&partial, &id)?;
    std::fs::rename(partial, &path)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_id_is_made_once_and_kept() {
        let home = crate::scratch::Scratch::new("relay-machine-id");
        let first = machine_id(home.path()).unwrap();
        assert!(!first.is_empty());
        assert_eq!(machine_id(home.path()).unwrap(), first);
    }
}
