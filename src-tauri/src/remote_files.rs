//! What the app keeps of the machines it reaches, in its folder under the
//! user's home: the id it goes by there, and the hosts it was told to let
//! go of.

use std::path::{Path, PathBuf};

use chord_core::remote_path::machine_of;

pub struct Files {
    dir: PathBuf,
}

impl Files {
    pub fn new(home: &Path) -> Self {
        Self {
            dir: chord_core::home::dir(home),
        }
    }

    /// This app's id as a client of the machines it reaches, made once and
    /// kept, so a daemon knows the same computer across the app's runs.
    /// One that cannot be kept lasts for this run.
    pub fn client_id(&self) -> String {
        let file = self.dir.join("client-id");
        if let Some(kept) = std::fs::read_to_string(&file)
            .ok()
            .map(|text| text.trim().to_string())
            .filter(|id| uuid::Uuid::parse_str(id).is_ok())
        {
            return kept;
        }
        let made = uuid::Uuid::new_v4().to_string();
        let fresh = file.with_extension("tmp");
        let _ = std::fs::create_dir_all(&self.dir)
            .and_then(|()| std::fs::write(&fresh, &made))
            .and_then(|()| std::fs::rename(&fresh, &file));
        made
    }

    fn let_go_file(&self) -> PathBuf {
        self.dir.join("disconnected.json")
    }

    /// The hosts the user disconnected from and has not connected to
    /// since, kept across runs so none is dialled before they ask. Only the
    /// account's machines count: the file may name a host from when Chord
    /// reached machines over ssh.
    pub fn let_go(&self) -> Vec<String> {
        let kept: Vec<String> = std::fs::read_to_string(self.let_go_file())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        kept.into_iter()
            .filter(|host| machine_of(host).is_some())
            .collect()
    }

    /// Counts a host as disconnected from, or no longer.
    pub fn keep_let_go(&self, host: &str, let_go: bool) -> Result<(), String> {
        let mut all: Vec<String> = self
            .let_go()
            .into_iter()
            .filter(|known| known != host)
            .collect();
        if let_go {
            all.push(host.to_string());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
        // Written beside it and renamed over it, so a write cut short
        // leaves the list as it was.
        let file = self.let_go_file();
        let fresh = file.with_extension("json.tmp");
        std::fs::write(&fresh, text).map_err(|e| e.to_string())?;
        std::fs::rename(&fresh, &file).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chord_core::scratch::Scratch;

    #[test]
    fn the_hosts_let_go_of_are_kept_and_read_back_empty_when_missing_or_unreadable() {
        let home = Scratch::absent("remote-let-go");
        let files = Files::new(&home);
        assert!(files.let_go().is_empty());
        files.keep_let_go("chord://lab", true).unwrap();
        files.keep_let_go("chord://box", true).unwrap();
        files.keep_let_go("chord://lab", true).unwrap();
        assert_eq!(files.let_go(), ["chord://box", "chord://lab"]);
        files.keep_let_go("chord://box", false).unwrap();
        assert_eq!(files.let_go(), ["chord://lab"]);
        assert!(!files.let_go_file().with_extension("json.tmp").exists());
        std::fs::write(files.let_go_file(), "{ not a list").unwrap();
        assert!(files.let_go().is_empty());
        files.keep_let_go("chord://box", true).unwrap();
        assert_eq!(files.let_go(), ["chord://box"]);
    }

    #[test]
    fn the_client_id_is_made_once_and_kept_and_made_again_when_unreadable() {
        let home = Scratch::absent("remote-client-id");
        let files = Files::new(&home);
        let first = files.client_id();
        assert!(uuid::Uuid::parse_str(&first).is_ok());
        assert_eq!(files.client_id(), first);
        std::fs::write(files.dir.join("client-id"), "not an id").unwrap();
        let again = files.client_id();
        assert_ne!(again, first);
        assert_eq!(files.client_id(), again);
    }

    #[test]
    fn a_host_kept_from_ssh_is_not_one_to_reach() {
        let home = Scratch::absent("remote-let-go-ssh");
        let files = Files::new(&home);
        std::fs::create_dir_all(&files.dir).unwrap();
        std::fs::write(files.let_go_file(), r#"["ada@lab", "chord://box"]"#).unwrap();
        assert_eq!(files.let_go(), ["chord://box"]);
    }
}
