//! A phone chooses among open projects. All launch settings belong to the host.
use super::{Core, LastChosen};
use crate::{account, caller, settings::Settings};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct Starts {
    daemon: bool,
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
    pub(super) fn new(daemon: bool) -> Self {
        Self {
            daemon,
            ..Default::default()
        }
    }
}

const LIFETIME: u64 = 30 * 86400;
const LIMIT: usize = 4096;

#[derive(serde::Serialize, serde::Deserialize)]
struct Receipt {
    device: String,
    id: String,
    token: String,
    at: u64,
    sent: bool,
}

// The lock covers the lookup, durable reservation, launch and acknowledgement.
// An interrupted launch leaves the reservation in place.
struct Receipts {
    _lock: std::fs::File,
    path: PathBuf,
    entries: Vec<Receipt>,
}

impl Receipts {
    fn open(home: &Path, now: u64) -> Result<Self, String> {
        let path = crate::session_store::store_path(home).with_file_name("phone-starts.json");
        let lock = crate::session_store::lock_resolved(&path)?;
        let mut entries: Vec<Receipt> = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| "Cannot read the record of phone starts.")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.to_string()),
        };
        entries.retain(|entry| now.saturating_sub(entry.at) < LIFETIME);
        Ok(Self {
            _lock: lock,
            path,
            entries,
        })
    }

    fn save(&self) -> Result<(), String> {
        crate::session_store::write_atomic_resolved(
            &self.path,
            &serde_json::to_string(&self.entries).map_err(|e| e.to_string())?,
        )
    }

    fn lookup(&self, device: &str, id: &str) -> Result<Option<Value>, String> {
        let Some(entry) = self
            .entries
            .iter()
            .find(|r| r.device == device && r.id == id)
        else {
            return Ok(None);
        };
        if !entry.sent {
            return Err("The computer reserved this session but cannot confirm the first message was sent. Check the session list before starting another.".into());
        }
        Ok(Some(json!({"token":entry.token})))
    }

    fn reserve(&mut self, entry: Receipt) -> Result<(), String> {
        if self.entries.len() >= LIMIT {
            return Err("The computer's phone start record is full. Try again later.".into());
        }
        self.entries.push(entry);
        self.save()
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
        let mut folders = self.plugins()?.open_projects();
        if self.phone_starts.daemon {
            let data = self.session_store_get()?.data;
            folders.extend(data.mine.into_keys().map(PathBuf::from));
            folders.extend(data.tokens.into_values().map(|t| PathBuf::from(t.project)));
            folders.extend(
                self.sessions_held()
                    .into_iter()
                    .map(|r| PathBuf::from(r.project)),
            );
            folders.sort();
            folders.dedup();
        }
        Ok(folders
            .into_iter()
            .filter(|folder| folder.is_absolute())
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
        let now = super::now_secs();
        let mut receipts = Receipts::open(self.home().ok_or("No home directory.")?, now)?;
        if let Some(answer) = receipts.lookup(&device, &id)? {
            return Ok(answer);
        }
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
        if self.integrated_trust_status(&agent, &folder, config.as_deref())?["trusted"] != true {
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
        receipts.reserve(Receipt {
            device,
            id: id.clone(),
            token: token.clone(),
            at: now,
            sent: false,
        })?;
        let started = self
            .integrated_start(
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
            )
            .inspect_err(|_| {
                receipts.entries.pop();
                let _ = receipts.save();
            })?;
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
        receipts.entries.last_mut().expect("reserved start").sent = true;
        receipts.save().map_err(|_| {
            "The message was sent but the computer could not save its receipt. Check the session list."
        })?;
        Ok(json!({"token":token}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phone_start_survives_restart_before_and_after_confirmation() {
        let home = crate::scratch::Scratch::new("phone-receipts");
        let open = |now| Receipts::open(&home, now).unwrap();
        open(10)
            .reserve(Receipt {
                device: "one".into(),
                id: "id".into(),
                token: "session".into(),
                at: 10,
                sent: false,
            })
            .unwrap();
        {
            let mut next = open(11);
            assert!(next
                .lookup("one", "id")
                .unwrap_err()
                .contains("cannot confirm"));
            assert!(next.lookup("other", "id").unwrap().is_none());
            next.entries[0].sent = true;
            next.save().unwrap();
        }
        assert_eq!(
            open(12).lookup("one", "id").unwrap(),
            Some(json!({"token":"session"}))
        );
        assert!(open(10 + LIFETIME).entries.is_empty());
    }

    #[test]
    fn phone_start_fresh_daemon_offers_a_past_project_without_a_window() {
        let home = crate::scratch::Scratch::new("phone-past");
        let project = home.join("past");
        std::fs::create_dir_all(&project).unwrap();
        let make = |daemon| {
            Core::with_store(
                crate::hub::Hub::new(Default::default()),
                Some(home.to_path_buf()),
                crate::adapter::Registry::for_test(vec![]),
                daemon,
            )
        };
        let mut data = crate::session_store::SessionData::default();
        data.mine.insert(
            project.to_string_lossy().into_owned(),
            vec!["past-session".into()],
        );
        let chats = crate::chats::path(&home);
        std::fs::create_dir_all(&chats).unwrap();
        for folder in [chats, home.join("missing")] {
            data.mine.insert(
                folder.to_string_lossy().into_owned(),
                vec!["excluded".into()],
            );
        }
        make(true).session_store_hand_over(data).unwrap();
        assert_eq!(make(true).phone_folders().unwrap(), vec![project]);
        assert!(make(false).phone_folders().unwrap().is_empty());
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
