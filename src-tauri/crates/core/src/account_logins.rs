//! Resolved harness logins kept on the machine that runs the session.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use crate::{account, api::Core};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Login {
    pub harness: String,
    /// The absolute configuration directory, or home for a harness moved by HOME.
    pub directory: String,
    /// The canonical folder containing the harness's configuration and history.
    pub folder: String,
    pub default_folder: String,
    pub account: Option<String>,
}

impl Core {
    pub fn resolve_login(
        &self,
        harness: &str,
        directory: Option<&str>,
        account: Option<&str>,
    ) -> Result<Login, String> {
        let home = self.home().ok_or("no home directory")?;
        let adapter = self
            .registry()
            .adapter_for(harness)
            .ok_or("unknown harness")?;
        let described = adapter.describe();
        let environment = crate::env::environment();
        let folder = account::directory_identity(&account::harness_dir(
            described,
            home,
            directory,
            &environment.vars,
        ));
        let default_folder = account::directory_identity(&account::harness_dir(
            described,
            home,
            None,
            &environment.vars,
        ));
        let directory = if described.moves_home() {
            account::directory_identity(&account::run_home(described, home, directory))
        } else {
            folder.clone()
        };
        Ok(Login {
            harness: harness.into(),
            directory: directory.to_string_lossy().into_owned(),
            folder: folder.to_string_lossy().into_owned(),
            default_folder: default_folder.to_string_lossy().into_owned(),
            account: account.map(str::to_string),
        })
    }

    pub fn session_login(
        &self,
        harness: &str,
        id: Option<&str>,
        token: Option<&str>,
        directory: Option<&str>,
        account: Option<&str>,
        resume: bool,
    ) -> Result<Login, String> {
        let store = self.session_store()?;
        let data = store.get()?;
        if data.unreadable {
            return Err("The session store cannot be read; the login has not changed.".into());
        }
        let id_key = id.map(|id| format!("{harness}:{id}"));
        let kept_token = id
            .and_then(|id| data.data.tokens.get(id))
            .map(|kept| kept.token.as_str());
        let token_key = token.or(kept_token).map(|token| format!("token:{token}"));
        let logins = data.data.extra.get("sessionLogins");
        let kept = id_key
            .as_ref()
            .and_then(|key| logins.and_then(|v| v.get(key)))
            .or_else(|| {
                token_key
                    .as_ref()
                    .and_then(|key| logins.and_then(|v| v.get(key)))
            });
        let login: Login = match kept {
            Some(value) => serde_json::from_value(value.clone())
                .map_err(|e| format!("The saved login cannot be read: {e}"))?,
            None => self.resolve_login(harness, directory, account)?,
        };
        if resume && !Path::new(&login.directory).is_dir() {
            return Err(format!("The saved {} login folder {} is missing. Restore that folder to resume this conversation.", login.harness, login.directory));
        }
        let key = id_key
            .as_ref()
            .or(token_key.as_ref())
            .ok_or("a session id or token is required")?;
        let login = store.keep_login(key, &login)?;
        if let Some(token_key) = token_key {
            store.keep_login(&token_key, &login)?;
        }
        Ok(login)
    }

    /// Captures every known old conversation before account directories change.
    pub fn capture_session_logins(
        &self,
        accounts: &BTreeMap<String, account::Dirs>,
    ) -> Result<(), String> {
        let stored = self.session_store()?.get()?;
        if stored.unreadable {
            return Err("The session store cannot be read; accounts cannot be changed.".into());
        }
        let projects: Vec<_> = stored
            .data
            .mine
            .keys()
            .map(std::path::PathBuf::from)
            .collect();
        for harness in self.harnesses() {
            let mut seen = std::collections::BTreeSet::new();
            for (name, dirs) in std::iter::once((None, account::Dirs::default())).chain(
                accounts
                    .iter()
                    .map(|(name, dirs)| (Some(name.as_str()), dirs.clone())),
            ) {
                let directory = dirs.of(&harness.id);
                let login = self.resolve_login(&harness.id, directory, name)?;
                if !seen.insert(login.folder.clone()) {
                    continue;
                }
                for entries in self.sessions_list_many(&projects, &harness.id, directory) {
                    for entry in entries {
                        self.session_login(
                            &harness.id,
                            Some(&entry.id),
                            None,
                            directory,
                            name,
                            false,
                        )?;
                    }
                }
            }
        }
        let after = self.session_store()?.get()?;
        for id in stored
            .data
            .mine
            .values()
            .flatten()
            .chain(stored.data.tokens.keys())
        {
            let found = after
                .data
                .extra
                .get("sessionLogins")
                .and_then(|v| v.as_object())
                .is_some_and(|logins| {
                    logins.keys().any(|key| {
                        key.strip_prefix("token:").is_none()
                            && key.split_once(':').is_some_and(|(_, saved)| saved == id)
                    })
                });
            if !found {
                return Err(format!("The login for conversation {id} cannot be recovered. Accounts have not changed."));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub harness: String,
    pub id: Option<String>,
    pub token: Option<String>,
    pub directory: Option<String>,
    pub account: Option<String>,
    #[serde(default)]
    pub resume: bool,
}

impl Request {
    pub fn run(&self, core: &Core) -> Result<Login, String> {
        if self.id.is_none() && self.token.is_none() {
            return core.resolve_login(
                &self.harness,
                self.directory.as_deref(),
                self.account.as_deref(),
            );
        }
        core.session_login(
            &self.harness,
            self.id.as_deref(),
            self.token.as_deref(),
            self.directory.as_deref(),
            self.account.as_deref(),
            self.resume,
        )
    }
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "account_logins_beta27.rs"]
mod beta27;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{events::testing::Recorder, scratch::Scratch, session_store::SessionStore};
    use std::sync::Arc;

    #[test]
    fn resume_uses_the_captured_folder_after_an_account_changes_or_leaves() {
        let home = Scratch::new("login-resume");
        let original = home.join("original");
        let changed = home.join("changed");
        std::fs::create_dir_all(&original).unwrap();
        std::fs::create_dir_all(&changed).unwrap();
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let before = core
            .session_login(
                "codex",
                Some("conversation"),
                Some("run"),
                original.to_str(),
                Some("Work"),
                false,
            )
            .unwrap();
        let resumed = core
            .session_login(
                "codex",
                Some("conversation"),
                Some("new-run"),
                changed.to_str(),
                None,
                true,
            )
            .unwrap();
        assert_eq!(resumed, before);
        let new_session = core
            .session_login(
                "codex",
                None,
                Some("next"),
                changed.to_str(),
                Some("Work"),
                false,
            )
            .unwrap();
        assert_ne!(new_session.folder, before.folder);
        std::fs::remove_dir(&original).unwrap();
        assert!(core
            .session_login(
                "codex",
                Some("conversation"),
                None,
                changed.to_str(),
                None,
                true
            )
            .unwrap_err()
            .contains("Restore that folder"));
    }

    #[test]
    fn an_account_change_is_refused_when_an_old_login_cannot_be_recovered() {
        let home = Scratch::new("login-unrecoverable");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        core.settings_set(
            &serde_json::json!({"accounts":{"list":{"Work":{"directories":{"codex":"~/first"}}}}}),
        )
        .unwrap();
        let mut data = crate::session_store::SessionData::default();
        data.mine.insert(
            "/scratch/project".into(),
            vec!["missing-conversation".into()],
        );
        core.session_store_hand_over(data).unwrap();
        let error = core.settings_set(&serde_json::json!({"accounts":{"list":{"Work":{"directories":{"codex":"~/second"}}}}})).unwrap_err();
        assert!(error.contains("cannot be recovered"), "{error}");
        assert_eq!(
            crate::settings::read_from(core.registry(), &home)
                .accounts
                .list["Work"]
                .directories
                .of("codex"),
            Some("~/first")
        );
    }

    #[test]
    fn released_beta27_reader_and_writer_preserve_resolved_logins() {
        let home = Scratch::new("login-beta27");
        let store = SessionStore::new(&home, Arc::new(Recorder::default()));
        let login = Login {
            harness: "codex".into(),
            directory: home.join("login").display().to_string(),
            folder: home.join("login").display().to_string(),
            default_folder: home.join("default").display().to_string(),
            account: Some("Work".into()),
        };
        store.keep_login("codex:conversation", &login).unwrap();
        let released = beta27::SessionStore::new(&home, Arc::new(Recorder::default()));
        assert!(released.get().unwrap().stored);
        released
            .update(
                &beta27::Change::Adopt {
                    project: "/scratch/project".into(),
                    id: "conversation".into(),
                },
                Some(0),
            )
            .unwrap();
        let saved = store.get().unwrap();
        assert_eq!(
            saved.data.extra["sessionLogins"]["codex:conversation"],
            serde_json::to_value(login).unwrap()
        );
    }

    #[test]
    fn a_login_snapshot_cannot_be_moved_by_a_later_choice() {
        let home = Scratch::new("login-immutable");
        let store = SessionStore::new(&home, Arc::new(Recorder::default()));
        let login = Login {
            harness: "codex".into(),
            directory: "first".into(),
            folder: "first".into(),
            default_folder: "default".into(),
            account: Some("Work".into()),
        };
        store.keep_login("codex:conversation", &login).unwrap();
        let moved = Login {
            directory: "second".into(),
            folder: "second".into(),
            account: None,
            ..login.clone()
        };
        assert_eq!(
            store.keep_login("codex:conversation", &moved).unwrap(),
            login
        );
    }
}
