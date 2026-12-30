//! A phone chooses an open project or a job it owns. The host sets launch options.
#[path = "phone_project.rs"]
mod project_jobs;
pub(super) use project_jobs::identity;

use super::{Core, LastChosen};
use crate::{account, caller, settings::Settings};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct Starts {
    pub(super) offers: super::phone_command_run::Offers,
    #[cfg(all(test, unix))]
    before_send: std::sync::OnceLock<fn(&Core)>,
    removed: Mutex<std::collections::HashSet<String>>,
    peers: Mutex<Option<crate::relay_host::Peers>>,
    listings: project_jobs::Listings,
    pub(super) host: std::sync::OnceLock<std::sync::Weak<Core>>,
    picks: Mutex<Picks>,
    awaiting_window: Mutex<std::collections::HashSet<String>>,
}

#[derive(Default)]
struct Picks {
    accounts: HashMap<String, Option<String>>,
    profiles: HashMap<String, HashMap<String, String>>,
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

enum Availability {
    Missing,
    SignedOut,
    Offered { unverified: bool },
}

fn availability(
    harness: &dyn crate::adapter::Harness,
    home: &Path,
    dirs: &account::Dirs,
) -> Availability {
    if harness.integrated().is_none() {
        return Availability::Missing;
    }
    let mut vars = crate::env::environment().vars.clone();
    let description = harness.describe();
    if let Some(dir) = description.account_dir(dirs.of(harness.id())) {
        let path = account::expand(home, dir);
        if !path.is_dir() {
            return Availability::Missing;
        }
        vars.insert(
            description.dir_var.to_string(),
            path.to_string_lossy().into_owned(),
        );
    }
    if harness.detect(&vars).is_none() {
        return Availability::Missing;
    }
    match harness.signed_in(&crate::adapter::AccountCtx {
        home,
        vars: &vars,
        keychain: &crate::setup::keychain_holds,
    }) {
        Some(false) => Availability::SignedOut,
        signed_in => Availability::Offered {
            unverified: signed_in.is_none(),
        },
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

// The lock protects each reservation or acknowledgement, never the launch.
// An interrupted launch leaves the reservation in place.
struct Receipts {
    _lock: Option<std::fs::File>,
    path: PathBuf,
    entries: Vec<Receipt>,
}

impl Receipts {
    fn open(home: &Path, now: u64) -> Result<Self, String> {
        let path = crate::session_store::store_path(home).with_file_name("phone-starts.json");
        let lock = crate::session_store::lock_resolved(&path)?;
        let mut receipts = Self::snapshot(home, now)?;
        receipts._lock = Some(lock);
        Ok(receipts)
    }

    fn snapshot(home: &Path, now: u64) -> Result<Self, String> {
        let path = crate::session_store::store_path(home).with_file_name("phone-starts.json");
        let mut entries: Vec<Receipt> = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| "Cannot read the record of phone starts.")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.to_string()),
        };
        entries.retain(|entry| now.saturating_sub(entry.at) < LIFETIME);
        Ok(Self {
            _lock: None,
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
        if self
            .entries
            .iter()
            .filter(|r| r.device == entry.device)
            .count()
            >= LIMIT
        {
            return Err("The computer's phone start record is full. Try again later.".into());
        }
        self.entries.push(entry);
        self.save()
    }
}

impl Core {
    // A window adopts runs only in projects it has open. Until it reports
    // this token, the core supplies the same row a server would supply.
    pub(super) fn include_phone_projects(&self, rows: &mut Vec<crate::sessions_held::HeldRow>) {
        let pending = {
            let mut pending = self
                .phone_starts
                .awaiting_window
                .lock()
                .expect("project starts");
            if pending.is_empty() {
                return;
            }
            for row in rows.iter() {
                pending.remove(&row.token);
            }
            pending.clone()
        };
        if !pending.is_empty() {
            rows.extend(
                self.sessions_held_headless()
                    .into_iter()
                    .filter(|row| pending.contains(&row.token)),
            );
        }
    }

    /// Last account and profile choices known only to the window.
    pub fn phone_picks(
        &self,
        accounts: HashMap<String, Option<String>>,
        profiles: HashMap<String, HashMap<String, String>>,
    ) {
        *self.phone_starts.picks.lock().expect("project picks") = Picks { accounts, profiles };
    }

    // Keep reports separate from disk checks. Listing one place must not
    // probe projects inside another place that needs permission.
    fn reported_folders(&self) -> Result<Vec<PathBuf>, String> {
        // A window can report sessions even when its plugin report failed.
        let mut folders = if !self.daemon && self.sessions_held.window_tells() {
            self.projects_held()
                .into_iter()
                .map(|project| PathBuf::from(project.path))
                .collect()
        } else {
            self.open_projects()
        };
        if self.daemon {
            let data = self.session_store_get()?.data;
            folders.extend(data.mine.into_keys().map(PathBuf::from));
            folders.extend(data.tokens.values().map(|t| PathBuf::from(&t.project)));
            // Reading transcripts to reconstruct held rows can resolve
            // unrelated projects. The store already covers past sessions.
            folders.extend(
                self.runs_here()
                    .into_iter()
                    .filter(|run| {
                        run.token.is_some()
                            || run
                                .conversation
                                .as_ref()
                                .is_some_and(|id| data.tokens.contains_key(id))
                    })
                    .filter_map(|run| run.project.map(PathBuf::from)),
            );
            folders.sort();
            folders.dedup();
        }
        folders.retain(|p| p.is_absolute());
        Ok(folders)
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
        let picked = self.phone_starts.picks.lock().expect("project picks");
        let name = accounts
            .overrides
            .get(project)
            .or_else(|| {
                picked.accounts.get(project).filter(|pick| {
                    pick.as_ref()
                        .is_none_or(|name| accounts.list.contains_key(name))
                })
            })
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
        Ok(Value::Array(self.project_choices(self.phone_folders()?)?))
    }

    fn project_choices(&self, folders: Vec<PathBuf>) -> Result<Vec<Value>, String> {
        let settings = self.phone_defaults()?;
        let registry = self.registry.snapshot();
        let home = self.home().ok_or("No home directory.")?;
        let mut projects = Vec::new();
        let mut by_account = HashMap::new();
        for folder in folders {
            let path = folder.to_string_lossy();
            let (name, dirs) = self.phone_account(&settings, &path)?;
            let (agents, signed_out) = by_account.entry(name).or_insert_with(|| {
                let mut agents = Vec::new();
                let mut signed_out = false;
                for h in registry.adapters() {
                    match availability(h, home, &dirs) {
                        Availability::Missing => (),
                        Availability::SignedOut => signed_out = true,
                        Availability::Offered { unverified } => agents.push(json!({
                            "value":h.id(),"name":h.describe().product,"unverified":unverified
                        })),
                    }
                }
                (agents, signed_out)
            });
            projects.push(json!({
                "value": path,
                "name": folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy(),
                "agents": agents, "signedOut": signed_out
            }));
        }
        Ok(projects)
    }

    pub(crate) fn phone_start(&self, request: Request) -> Result<Value, String> {
        self.launch_phone(device()?, request, None)
    }

    fn launch_phone(
        &self,
        device: String,
        request: Request,
        mut created: Option<&mut project_jobs::Job>,
    ) -> Result<Value, String> {
        let Request {
            id,
            project,
            agent,
            text,
        } = request;

        if uuid::Uuid::parse_str(&id).is_err() || text.trim().is_empty() {
            return Err("Give the session a message and a valid start id.".into());
        }
        let now = super::now_secs();
        let home = self.home().ok_or("No home directory.")?;
        if let Some(answer) = Receipts::snapshot(home, now)?.lookup(&device, &id)? {
            return Ok(answer);
        }
        let folder = if created.is_some() {
            PathBuf::from(&project)
        } else {
            let projects = self.available_projects(Some(&project), false)?;
            if projects.cut {
                return Err("The project folder did not answer. Try again.".into());
            }
            projects
                .rows
                .into_iter()
                .map(|(path, _)| path)
                .next()
                .ok_or("Open this project on the computer first.")?
        };
        let settings = self.phone_defaults()?;
        let (name, dirs) = self.phone_account(&settings, &project)?;
        let registry = self.registry.snapshot();
        let missing = "Install the agent on this computer first.";
        let harness = registry.adapter_for(&agent).ok_or(missing)?;
        match availability(harness, self.home().ok_or("No home directory.")?, &dirs) {
            Availability::Missing => return Err(missing.into()),
            Availability::SignedOut => {
                return Err("Sign in to this agent on this computer first.".into())
            }
            Availability::Offered { .. } => (),
        }
        let config = dirs.of(&agent).map(str::to_owned);
        let needs_trust =
            self.integrated_trust_status(&agent, &folder, config.as_deref())?["trusted"] != true;
        if needs_trust && created.is_none() {
            return Err("Review folder trust on this computer first.".into());
        }
        let mut chosen = settings
            .last_chosen
            .get(&agent)
            .cloned()
            .unwrap_or_default();
        let description = harness.describe();
        let compact_at = match settings.own_compact_at {
            Some(crate::settings::CompactAt::Tokens(n)) if description.caps.compacts_at_figure => {
                Some(n)
            }
            _ => None,
        };
        let picked = self
            .phone_starts
            .picks
            .lock()
            .expect("project picks")
            .profiles
            .get(&project)
            .and_then(|p| p.get(&agent))
            .cloned();
        let profile = picked.filter(|name| {
            description.caps.has_profiles
                && self
                    .harness_profiles(&agent, config.as_deref())
                    .iter()
                    .any(|p| p.name == *name)
        });
        if profile.is_some() {
            chosen.model = None;
            chosen.effort = None;
            chosen.agent_settings.clear();
        }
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
        // Another start may have reserved this id during the folder checks.
        let mut receipts = Receipts::open(home, now)?;
        if let Some(answer) = receipts.lookup(&device, &id)? {
            return Ok(answer);
        }
        receipts.reserve(Receipt {
            device: device.clone(),
            id: id.clone(),
            token: token.clone(),
            at: now,
            sent: false,
        })?;
        drop(receipts);
        let release = || {
            if let Ok(mut receipts) = Receipts::open(home, now) {
                receipts.entries.retain(|entry| entry.token != token);
                let _ = receipts.save();
            }
        };
        let access = || {
            if self.phone_allowed(&device) {
                Ok(())
            } else {
                release();
                Err("Phone access ended".to_string())
            }
        };
        let mut publish = false;
        if let Some(job) = created.as_deref_mut() {
            if !job.matches_folder(&folder) {
                release();
                return Err("gone".into());
            }
            if needs_trust {
                if !job.existing() && !job.confirmed && job.made_with_settings(self) {
                    release();
                    return Err("Review folder trust on this computer first.".into());
                }
                access()?;
                if job.existing() {
                    let expanded = description
                        .account_dir(config.as_deref())
                        .map(|dir| account::expand(home, dir));
                    harness
                        .integrated()
                        .ok_or_else(|| {
                            release();
                            missing
                        })?
                        .trust_exact(
                            home,
                            expanded.as_deref(),
                            &crate::env::environment().vars,
                            &folder,
                            &mut || job.review(self, harness, true).map(|_| ()),
                        )
                } else {
                    self.integrated_trust(&agent, &folder, config.as_deref(), Some(&folder))
                }
                .inspect_err(|_| release())?;
            }
            publish = job
                .review(self, harness, false)
                .inspect_err(|_| release())?;
        }
        access()?;
        let started = self
            .integrated_start(
                None,
                &agent,
                &folder,
                None,
                None,
                Some(&token),
                chosen.model.as_deref(),
                mode,
                chosen.effort.as_deref(),
                config.as_deref(),
                profile.as_deref(),
                None,
                false,
                false,
                compact_at,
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
                Default::default(),
            )
            .inspect_err(|_| release())?;
        #[cfg(all(test, unix))]
        if let Some(hook) = self.phone_starts.before_send.get() {
            hook(self);
        }
        let sent = if self.phone_allowed(&device) {
            created
                .as_deref()
                .filter(|_| publish)
                .map_or(Ok(()), |job| job.publish(self))
                .and_then(|()| self.integrated_send(&started.id, &id, &text, &[], &[]))
        } else {
            Err("Phone access ended".into())
        };
        if let Err(error) = sent {
            if self.integrated_stop(&started.id).is_ok() {
                release();
            }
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
        if created.is_some() && !self.daemon {
            self.phone_starts
                .awaiting_window
                .lock()
                .expect("project starts")
                .insert(token.clone());
        }
        self.tell_sessions_held();
        let mut receipts = Receipts::open(home, now)?;
        receipts
            .entries
            .iter_mut()
            .find(|r| r.token == token)
            .ok_or("Missing reservation")?
            .sent = true;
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
    fn phone_projects_follow_the_window_even_after_a_remote_plugin_report() {
        use crate::account_crypto::wire::Platform;
        use crate::caller::{from_device, RelayDevice};
        use crate::sessions_held::HeldProject;

        let home = crate::scratch::Scratch::new("phone-window");
        let core = Core::at_home_with_registry(
            crate::hub::Hub::new(Default::default()),
            Some(home.to_path_buf()),
            crate::adapter::Registry::for_test(vec![]),
        );
        let [one, two, idle, gone, other] =
            ["one", "two", "idle", "gone", "other"].map(|name| home.join(name));
        for path in [&one, &two, &idle, &other] {
            std::fs::create_dir_all(path).unwrap();
        }
        let projects = [&one, &two, &idle, &gone].map(|path| HeldProject {
            path: path.to_string_lossy().into_owned(),
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            identity: None,
            inactive: path == &idle,
        });
        core.plugin_projects(projects.iter().map(|p| p.path.clone()).collect())
            .unwrap();
        core.sessions_held_here(vec![]);
        core.projects_held_here(projects.to_vec());
        let call = |platform, method: &str, params| {
            from_device(
                Some(RelayDevice {
                    id: [4; 16].into(),
                    platform: Some(platform),
                }),
                || {
                    crate::caller::connected(1, || {
                        crate::protocol::dispatch(&core, method, params, |_| Box::new(|_| true))
                    })
                },
            )
        };
        call(
            Platform::Macos,
            "plugin_projects",
            json!({"paths":[one,two]}),
        )
        .unwrap();
        let listed = call(Platform::Ios, "phone_projects", json!({})).unwrap();
        let paths: Vec<_> = listed
            .as_array()
            .unwrap()
            .iter()
            .map(|p| &p["value"])
            .collect();
        assert_eq!(json!(paths), json!([one, two, idle]));

        call(Platform::Macos, "plugin_projects", json!({"paths":[other]})).unwrap();
        let refusal = |path| {
            call(
                Platform::Ios,
                "phone_start",
                json!({"id":uuid::Uuid::new_v4().to_string(),"project":path,"agent":"missing","text":"Hello"}),
            )
            .unwrap_err()
        };
        assert!(refusal(&idle).contains("Install"));
        assert!(refusal(&other).contains("Open this project"));
        assert!(refusal(&gone).contains("Open this project"));

        core.projects_held_here(vec![]);
        assert!(core.phone_folders().unwrap().is_empty());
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
