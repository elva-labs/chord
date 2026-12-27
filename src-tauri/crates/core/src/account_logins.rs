//! Resolved harness logins kept on the machine that runs the session.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use crate::{account, api::Core};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Login {
    #[serde(default = "recorded_folder_existed")]
    pub existed: bool,
    pub harness: String,
    /// The chosen launch directory, with no override for Default.
    pub directory: Option<String>,
    /// The canonical folder containing the harness's configuration and history.
    pub folder: String,
    pub default_folder: String,
    pub account: Option<String>,
}

fn recorded_folder_existed() -> bool {
    true
}

impl Core {
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    pub fn approve_account_change(
        &self,
        kind: &str,
        id: &str,
        digest: &str,
    ) -> Result<crate::account_here::Approved, String> {
        if kind == "harness-accounts" {
            let home = self.home().ok_or("no home directory")?;
            let accounts = crate::settings::read_from(&self.registry(), home)
                .accounts
                .list
                .into_iter()
                .map(|(name, account)| (name, account.directories))
                .collect();
            self.capture_session_logins(&accounts)?;
        }
        self.account()?.approve(kind, id, digest)
    }

    pub fn resolve_login(
        &self,
        harness: &str,
        directory: Option<&str>,
        account: Option<&str>,
    ) -> Result<Login, String> {
        resolve_at(
            &self.registry(),
            self.home().ok_or("no home directory")?,
            harness,
            directory,
            account,
        )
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
        let data = match store.get() {
            Ok(data) if !data.unreadable => data,
            _ => return self.resolve_login(harness, directory, account),
        };
        let id_key = id.map(|id| format!("{harness}:{id}"));
        let kept_token = id
            .and_then(|id| data.data.tokens.get(id))
            .map(|kept| kept.token.as_str());
        let token_key = token.or(kept_token).map(|token| format!("token:{token}"));
        let logins = data.data.extra.get("sessionLogins");
        let named = id_key.as_ref().and_then(|key| logins?.get(key));
        let bound = token_key.as_ref().and_then(|key| logins?.get(key));
        let kept = named
            .into_iter()
            .chain(bound)
            .find(|value| value["harness"] == harness);
        let decode = |value: &serde_json::Value| {
            serde_json::from_value::<Login>(value.clone())
                .map_err(|e| format!("The saved login cannot be read: {e}"))
        };
        let login = match kept {
            Some(value) => decode(value)?,
            None => {
                // A switched chat with no named login can have the other
                // harness's token login. Its launch override, including
                // Default, is the one the conversation actually ran with.
                let legacy = bound
                    .filter(|_| id.is_some() && named.is_none())
                    .map(decode)
                    .transpose()?;
                let directory = legacy
                    .as_ref()
                    .map_or(directory, |saved| saved.directory.as_deref());
                self.resolve_login(harness, directory, account)?
            }
        };
        if resume && kept.is_some() && login.existed && !Path::new(&login.folder).is_dir() {
            return Err(format!("The saved {} login folder {} is missing. Restore that folder to resume this conversation.", login.harness, login.folder));
        }
        let key = id_key
            .as_ref()
            .or(token_key.as_ref())
            .cloned()
            .ok_or("a session id or token is required")?;
        let mut proposed = vec![(key.clone(), login.clone())];
        if let Some(token_key) = token_key {
            proposed.push((token_key, login.clone()));
        }
        // A store that cannot be written costs the record, never the start.
        Ok(store
            .keep_logins(&proposed)
            .ok()
            .and_then(|mut kept| kept.remove(&key))
            .unwrap_or(login))
    }

    /// Captures every known old conversation before account directories change.
    pub fn capture_session_logins(
        &self,
        accounts: &BTreeMap<String, account::Dirs>,
    ) -> Result<(), String> {
        capture_at(
            self.home().ok_or("no home directory")?,
            &self.registry(),
            self.session_store()?,
            accounts,
        )
    }
}

pub(crate) fn resolve_at(
    registry: &crate::adapter::Registry,
    home: &Path,
    harness: &str,
    directory: Option<&str>,
    account: Option<&str>,
) -> Result<Login, String> {
    let adapter = registry.adapter_for(harness).ok_or("unknown harness")?;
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
    let directory = directory
        .filter(|directory| described.takes_account_dir() && !directory.trim().is_empty())
        .map(str::to_string);
    Ok(Login {
        existed: folder.is_dir(),
        harness: harness.into(),
        directory,
        folder: folder.to_string_lossy().into_owned(),
        default_folder: default_folder.to_string_lossy().into_owned(),
        account: account.map(str::to_string),
    })
}

pub(crate) fn has_nondefault(
    home: &Path,
    registry: &crate::adapter::Registry,
    dirs: &account::Dirs,
) -> bool {
    dirs.0.iter().any(|(harness, directory)| {
        !directory.is_empty()
            && resolve_at(registry, home, harness, Some(directory), None)
                .map_or(true, |login| login.folder != login.default_folder)
    })
}

/// Captures old logins under the settings writer's lock, including synced changes.
pub(crate) fn capture_at(
    home: &Path,
    registry: &crate::adapter::Registry,
    store: &crate::session_store::SessionStore,
    accounts: &BTreeMap<String, account::Dirs>,
) -> Result<(), String> {
    let stored = store.get()?;
    if stored.unreadable {
        return Err("The session store cannot be read; accounts cannot be changed.".into());
    }
    if stored.data.mine.is_empty() && stored.data.tokens.is_empty() {
        return Ok(());
    }
    let projects: Vec<_> = stored
        .data
        .mine
        .keys()
        .cloned()
        .chain(
            stored
                .data
                .tokens
                .values()
                .map(|token| token.project.clone()),
        )
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(std::path::PathBuf::from)
        .collect();
    let environment = crate::env::environment();
    let held = crate::rewind::Held::new(Some(home));
    let mut proposed = BTreeMap::new();
    for harness in registry.harnesses_at(Some(home)) {
        let Some(adapter) = registry.adapter_for(&harness.id) else {
            continue;
        };
        let Some(records) = adapter.records() else {
            continue;
        };
        let mut seen = std::collections::BTreeSet::new();
        for (name, dirs) in std::iter::once((None, account::Dirs::default())).chain(
            accounts
                .iter()
                .map(|(name, dirs)| (Some(name.as_str()), dirs.clone())),
        ) {
            let directory = dirs.of(&harness.id);
            let login = resolve_at(registry, home, &harness.id, directory, name)?;
            if !seen.insert(login.folder.clone()) {
                continue;
            }
            let ctx = crate::records::RecordsCtx::new(
                registry,
                adapter.describe(),
                home,
                directory,
                &environment.vars,
                &held,
            );
            for entries in records.list_many(&ctx, &projects) {
                for entry in entries {
                    let key = format!("{}:{}", harness.id, entry.id);
                    let token = stored
                        .data
                        .tokens
                        .get(&entry.id)
                        .map(|token| format!("token:{}", token.token));
                    let kept = token
                        .as_ref()
                        .and_then(|token| {
                            stored
                                .data
                                .extra
                                .get("sessionLogins")
                                .and_then(|logins| logins.get(token))
                        })
                        .and_then(|value| serde_json::from_value::<Login>(value.clone()).ok())
                        .filter(|saved| saved.harness == login.harness);
                    proposed
                        .entry(key)
                        .or_insert_with(|| kept.unwrap_or_else(|| login.clone()));
                }
            }
        }
    }
    store.keep_logins(&proposed.into_iter().collect::<Vec<_>>())?;
    Ok(())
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
mod tests {
    use super::*;
    use crate::{events::testing::Recorder, scratch::Scratch, session_store::SessionStore};
    use std::sync::Arc;

    #[test]
    fn switching_a_chat_before_its_first_message_rebinds_the_token_login() {
        let home = Scratch::new("login-switch");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let start = |agent, id, directory| {
            core.session_login(agent, id, Some("chat"), directory, None, false)
                .unwrap()
        };
        let first = start("claude-code", None, Some("~/first"));
        let second = start("codex", None, Some("~/second"));
        assert_eq!(second.harness, "codex");
        assert_ne!(second.folder, first.folder);
        assert_eq!(second.directory.as_deref(), Some("~/second"));
        assert_eq!(start("codex", Some("x"), None), second);
        let data = core.session_store().unwrap().get().unwrap().data;
        for key in ["token:chat", "codex:x"] {
            assert_eq!(data.extra["sessionLogins"][key], serde_json::json!(second));
        }
    }

    #[test]
    fn a_switched_chat_resumes_with_the_token_launch_directory_under_its_own_harness() {
        for directory in [None, Some("~/original")] {
            let home = Scratch::new("login-switched-resume");
            let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
            core.session_login("claude-code", None, Some("chat"), directory, None, false)
                .unwrap();
            let expected = core
                .resolve_login("codex", directory, Some("Work"))
                .unwrap();
            let resume = |sent| {
                core.session_login(
                    "codex",
                    Some("x"),
                    Some("chat"),
                    Some(sent),
                    Some("Work"),
                    true,
                )
                .unwrap()
            };
            assert_eq!(resume("~/codex-work"), expected);
            let data = core.session_store().unwrap().get().unwrap().data;
            for key in ["token:chat", "codex:x"] {
                assert_eq!(
                    data.extra["sessionLogins"][key],
                    serde_json::json!(expected)
                );
            }
            assert_eq!(resume("~/elsewhere"), expected);
        }
    }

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
    fn an_account_change_leaves_out_conversations_without_records() {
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
        core.settings_set(
            &serde_json::json!({"accounts":{"list":{"Work":{"directories":{"codex":"~/second"}}}}}),
        )
        .unwrap();
        assert!(!core
            .session_store()
            .unwrap()
            .get()
            .unwrap()
            .data
            .extra
            .contains_key("sessionLogins"));
        assert_eq!(
            crate::settings::read_from(&core.registry(), &home)
                .accounts
                .list["Work"]
                .directories
                .of("codex"),
            Some("~/second")
        );
    }

    #[test]
    fn an_unreadable_store_refuses_an_account_change() {
        let home = Scratch::new("login-unreadable");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        core.settings_set(
            &serde_json::json!({"accounts":{"list":{"Work":{"directories":{"codex":"~/first"}}}}}),
        )
        .unwrap();
        std::fs::write(core.session_store().unwrap().path(), "{").unwrap();
        let error = core.settings_set(&serde_json::json!({"accounts":{"list":{"Work":{"directories":{"codex":"~/second"}}}}})).unwrap_err();
        assert!(error.contains("cannot be read"), "{error}");
        assert_eq!(
            crate::settings::read_from(&core.registry(), &home)
                .accounts
                .list["Work"]
                .directories
                .of("codex"),
            Some("~/first")
        );
    }

    #[test]
    fn an_unreadable_store_starts_with_the_given_directory() {
        let home = Scratch::new("login-unreadable-start");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        std::fs::create_dir_all(crate::home::dir(&home)).unwrap();
        std::fs::write(core.session_store().unwrap().path(), "{").unwrap();
        let login = core
            .session_login(
                "codex",
                Some("conversation"),
                Some("run"),
                Some("~/chosen"),
                Some("Work"),
                true,
            )
            .unwrap();
        assert_eq!(login.directory.as_deref(), Some("~/chosen"));
        assert_eq!(
            std::fs::read_to_string(core.session_store().unwrap().path()).unwrap(),
            "{"
        );
    }

    #[test]
    fn a_legacy_missing_folder_is_captured_without_refusing_its_first_resume() {
        let home = Scratch::new("login-legacy-missing");
        let folder = home.join("login");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let first = core
            .session_login(
                "codex",
                Some("legacy"),
                None,
                folder.to_str(),
                Some("Work"),
                true,
            )
            .unwrap();
        assert!(!first.existed);
        assert!(core
            .session_login("codex", Some("legacy"), None, None, None, true)
            .is_ok());
        std::fs::create_dir_all(&folder).unwrap();
        assert!(
            core.session_login("codex", Some("legacy"), None, None, None, true)
                .unwrap()
                .existed
        );
        std::fs::remove_dir(&folder).unwrap();
        assert!(core
            .session_login("codex", Some("legacy"), None, None, None, true)
            .unwrap_err()
            .contains("Restore that folder"));
    }

    #[test]
    fn beta27_round_trip_keeps_named_and_default_launch_choices() {
        let fixture: serde_json::Value = serde_json::from_str(
            include_str!("../fixtures/accounts/beta27-sessions.txt")
                .split_once("\n\n")
                .unwrap()
                .1,
        )
        .unwrap();
        let expected = &fixture["written"]["sessionLogins"];
        for key in ["written", "beta27"] {
            let home = Scratch::new("login-beta27");
            let store = SessionStore::new(&home, Arc::new(Recorder::default()));
            std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
            std::fs::write(store.path(), serde_json::to_string(&fixture[key]).unwrap()).unwrap();
            let saved = store.get().unwrap();
            assert!(!saved.unreadable);
            assert_eq!(&saved.data.extra["sessionLogins"], expected);
            let named: Login =
                serde_json::from_value(expected["codex:conversation"].clone()).unwrap();
            let default: Login = serde_json::from_value(expected["codex:default"].clone()).unwrap();
            assert_eq!(named.directory.as_deref(), Some("/scratch/home/login"));
            assert_eq!(default.directory, None);
            assert_eq!(default.folder, default.default_folder);
        }
    }

    #[test]
    fn a_login_snapshot_cannot_be_moved_by_a_later_choice() {
        let home = Scratch::new("login-immutable");
        let store = SessionStore::new(&home, Arc::new(Recorder::default()));
        let login = Login {
            existed: false,
            harness: "codex".into(),
            directory: Some("first".into()),
            folder: "first".into(),
            default_folder: "default".into(),
            account: Some("Work".into()),
        };
        store.keep_login("codex:conversation", &login).unwrap();
        let moved = Login {
            directory: Some("second".into()),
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
