//! A phone chooses among open projects. All launch settings belong to the host.
use super::{Core, LastChosen};
use crate::{account, caller, settings::Settings};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct Starts {
    // Shared by successive connections to this core. Hold the lock through
    // admission so simultaneous retries cannot both launch.
    accepted: Mutex<HashMap<(String, String), String>>,
    picked: Mutex<HashMap<String, Option<String>>>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    id: String,
    project: String,
    agent: String,
    text: String,
}

fn device() -> Result<String, String> {
    caller::device()
        .filter(|_| caller::phone())
        .ok_or_else(|| "Only a paired phone can start a session here.".into())
}

fn available(harness: &dyn crate::adapter::Harness, home: &Path, dirs: &account::Dirs) -> bool {
    if harness.integrated().is_none() {
        return false;
    }
    let mut vars = crate::env::environment().vars.clone();
    let description = harness.describe();
    if let Some(dir) = description.account_dir(dirs.of(harness.id())) {
        let path = account::expand(home, dir);
        if !path.is_dir() {
            return false;
        }
        vars.insert(
            description.dir_var.to_string(),
            path.to_string_lossy().into_owned(),
        );
    }
    harness.detect(&vars).is_some()
        && harness.signed_in(&crate::adapter::AccountCtx {
            home,
            vars: &vars,
            keychain: &crate::setup::keychain_holds,
        }) == Some(true)
}

impl Starts {
    fn once(
        &self,
        device: String,
        id: String,
        start: impl FnOnce() -> Result<String, String>,
    ) -> Result<Value, String> {
        let mut accepted = self.accepted.lock().expect("phone starts");
        let key = (device, id);
        if let Some(token) = accepted.get(&key) {
            return Ok(json!({"token":token}));
        }
        let token = start()?;
        accepted.insert(key, token.clone());
        Ok(json!({"token":token}))
    }
}

impl Core {
    /// Last account choices known only to the window.
    pub fn phone_accounts(&self, picked: HashMap<String, Option<String>>) {
        *self.phone_starts.picked.lock().expect("picked accounts") = picked;
    }

    fn phone_folders(&self) -> Result<Vec<PathBuf>, String> {
        let home = self.home().ok_or("No home directory.")?;
        let chats = dunce::canonicalize(crate::chats::path(home)).ok();
        Ok(self
            .plugins()?
            .open_projects()
            .into_iter()
            .filter(|folder| {
                !folder.starts_with(crate::chats::path(home))
                    && folder.is_dir()
                    && dunce::canonicalize(folder).is_ok_and(|path| {
                        !chats.as_ref().is_some_and(|root| path.starts_with(root))
                    })
            })
            .collect())
    }

    fn phone_defaults(&self) -> Result<Settings, String> {
        let stored = self.settings_get()?;
        if stored.unreadable {
            return Err("Check Chord settings on this computer.".into());
        }
        Ok(stored.settings)
    }

    fn phone_account(
        &self,
        settings: &Settings,
        project: &str,
    ) -> Result<(Option<String>, account::Dirs), String> {
        let accounts = &settings.accounts;
        let picked = self.phone_starts.picked.lock().expect("picked accounts");
        let name = accounts
            .overrides
            .get(project)
            .or_else(|| picked.get(project))
            .unwrap_or(&accounts.everywhere);
        let dirs = match name {
            Some(name) => accounts
                .list
                .get(name)
                .ok_or("Check the project account on this computer.")?
                .directories
                .clone(),
            None => Default::default(),
        };
        Ok((name.clone(), dirs))
    }

    pub(crate) fn phone_projects(&self) -> Result<Value, String> {
        device()?;
        let settings = self.phone_defaults()?;
        let registry = self.registry.snapshot();
        let home = self.home().ok_or("No home directory.")?;
        let mut projects = Vec::new();
        let mut by_account = HashMap::new();
        for folder in self.phone_folders()? {
            let path = folder.to_string_lossy();
            let (name, dirs) = self.phone_account(&settings, &path)?;
            let agents = by_account.entry(name).or_insert_with(|| {
                registry
                    .adapters()
                    .filter(|h| available(*h, home, &dirs))
                    .map(|h| json!({"value":h.id(),"name":h.describe().product}))
                    .collect::<Vec<_>>()
            });
            projects.push(json!({
                "value": path,
                "name": folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy(),
                "agents": agents
            }));
        }
        Ok(json!(projects))
    }

    pub(crate) fn phone_start(&self, request: Request) -> Result<Value, String> {
        let Request {
            id,
            project,
            agent,
            text,
        } = request;
        let device = device()?;
        if uuid::Uuid::parse_str(&id).is_err() || text.trim().is_empty() {
            return Err("Give the session a message and a valid start id.".into());
        }
        self.phone_starts.once(device, id.clone(), || {
            let folder = self
                .phone_folders()?
                .into_iter()
                .find(|p| p.to_str() == Some(&project))
                .ok_or("Open this project on the computer first.")?;
            let settings = self.phone_defaults()?;
            let (name, dirs) = self.phone_account(&settings, &project)?;
            let registry = self.registry.snapshot();
            let harness = registry
                .adapter_for(&agent)
                .filter(|h| self.home().is_some_and(|home| available(*h, home, &dirs)))
                .ok_or("Install the agent and sign in on this computer first.")?;
            let config = dirs.of(&agent).map(str::to_owned);
            if self.integrated_trust_status(&agent, &folder, config.as_deref())?["trusted"] != true
            {
                return Err("Review folder trust on this computer first.".into());
            }
            let chosen = settings
                .last_chosen
                .get(&agent)
                .cloned()
                .unwrap_or_default();
            let description = harness.describe();
            let policy = description
                .conversation_policies
                .as_ref()
                .map(|_| Default::default());
            let mode = chosen
                .mode
                .as_deref()
                .filter(|mode| policy.is_none() && description.keeps(mode))
                .map(|mode| {
                    description
                        .startable_modes()
                        .find(|m| {
                            m.stored_as.as_ref().is_some_and(|s| {
                                m.kept
                                    && s.mode == mode
                                    && Some(s.reviewer.as_ref()) == chosen.reviewer.as_deref()
                            })
                        })
                        .map_or(mode, |m| m.id.as_ref())
                });
            let token = super::new_session_id();
            let started = self.integrated_start(
                &agent,
                &folder,
                None,
                None,
                Some(&token),
                chosen.model.as_deref(),
                mode,
                chosen.effort.as_deref(),
                config.as_deref(),
                None,
                None,
                false,
                false,
                None,
                None,
                None,
                None,
                false,
                None,
                None,
                None,
                None,
                false,
                false,
                LastChosen::default(),
                None,
                None,
                Some(dirs),
                None,
                None,
                chosen.agent_settings,
                policy,
            )?;
            if let Err(error) = self.integrated_send(&started.id, &id, &text, &[], &[]) {
                let _ = self.integrated_stop(&started.id);
                return Err(error);
            }
            let by = caller::current()
                .filter(|by| !by.client.is_empty())
                .unwrap_or_else(|| caller::By {
                    client: super::ANOTHER_DEVICE.into(),
                    label: String::new(),
                });
            caller::acting(Some(by), || {
                self.started(
                    "integrated",
                    &started.id,
                    json!({
                        "kind":"integrated","phoneStart":true,"agent":agent,"id":started.session_id,
                        "token":token,"project":project,"model":chosen.model,"account":name
                    }),
                )
            });
            self.tell_sessions_held();
            Ok(token)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phone_start_replays_only_success_for_the_same_device() {
        let starts = Starts::default();
        let ask = |device: &str, result: Result<String, String>| {
            starts.once(device.into(), "id".into(), || result)
        };
        assert!(ask("one", Err("away".into())).is_err());
        let first = ask("one", Ok("token".into())).unwrap();
        assert_eq!(
            starts
                .once("one".into(), "id".into(), || panic!("duplicate run"))
                .unwrap(),
            first
        );
        assert_ne!(ask("two", Ok("other".into())).unwrap(), first);
    }
    #[test]
    fn phone_start_accepts_no_launch_options_or_unverified_caller() {
        assert!(device().is_err());
        for key in [
            "cwd",
            "mode",
            "account",
            "model",
            "readsOnly",
            "instructions",
        ] {
            assert!(serde_json::from_value::<Request>(
                json!({"id":"id","project":"p","agent":"a","text":"go", (key):"extra"})
            )
            .is_err());
        }
    }
}
