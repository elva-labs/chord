//! A project request names a listed parent and one child. A job pins
//! the directory that can be trusted and started.
#[path = "phone_folders.rs"]
mod folders;
use super::{device, Core, Receipts, Request, LIFETIME, LIMIT};
use crate::{cloning, project, session_store, Sink};
pub(super) use folders::Listings;
use folders::{Private, Probe, WAIT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum Call {
    Choices,
    Folders {
        path: String,
    },
    Folder {
        path: String,
        name: String,
    },
    Open(folders::Open),
    Target {
        path: String,
        name: String,
    },
    Check {
        path: String,
        address: String,
    },
    TrustKey {
        path: String,
        url: String,
        host: String,
        port: u16,
        fingerprint: String,
    },
    Make {
        id: String,
        path: String,
        name: String,
    },
    Clone {
        id: String,
        path: String,
        name: String,
        url: String,
    },
    Start {
        id: String,
        agent: String,
        text: String,
        trust: bool,
    },
    Cancel {
        id: String,
    },
    Remove {
        id: String,
    },
}

fn error(kind: &str) -> Value {
    json!({"state":"error","kind":kind})
}

fn address(raw: &str, complete: bool) -> bool {
    if raw
        .strip_prefix("https://")
        .and_then(|s| s.split('/').next())
        .is_some_and(|s| s.contains('@'))
    {
        return false;
    }
    cloning::address::parse(raw).is_ok_and(|a| {
        (!complete || a.first.is_some()) && !a.path.contains('%') && !a.path.starts_with('-')
    })
}

fn repository(path: &Path) -> Option<Value> {
    let id = project::identify(path).ok()?;
    let remote = id.remote();
    let a = cloning::address::known(remote).ok()?;
    let url = if remote.contains('@') { a.ssh } else { a.https };
    let name = path.file_name()?.to_str()?;
    address(&url, true).then(|| json!({"name":name,"remote":remote,"address":url}))
}

fn child(path: &str, name: &str) -> Option<PathBuf> {
    project::folder_name(name).ok()?;
    #[cfg(windows)]
    if name.encode_utf16().count() > 255 {
        return None;
    }
    #[cfg(unix)]
    if name.len() > 255 {
        return None;
    }
    if name.trim() != name || name.starts_with('.') || name.contains(':') {
        return None;
    }
    Some(Path::new(path).join(name))
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub(in crate::api) struct Identity {
    created: Option<std::time::SystemTime>,
    file: (u64, u64),
}

pub(in crate::api) fn identity(path: &Path) -> Option<Identity> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_dir() || dunce::canonicalize(path).ok()?.as_os_str() != path.as_os_str() {
        return None;
    }
    Some(Identity {
        created: meta.created().ok(),
        #[cfg(unix)]
        file: {
            use std::os::unix::fs::MetadataExt;
            (meta.dev(), meta.ino())
        },
        #[cfg(windows)]
        file: {
            use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
            use windows_sys::Win32::Storage::FileSystem::{
                GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
                FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
                FILE_FLAG_OPEN_REPARSE_POINT,
            };
            let dir = File::options()
                .read(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)
                .ok()?;
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            // SAFETY: the directory handle stays open and info is writable.
            if unsafe { GetFileInformationByHandle(dir.as_raw_handle(), &mut info) } == 0
                || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            {
                return None;
            }
            (
                u64::from(info.dwVolumeSerialNumber),
                u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
            )
        },
    })
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum State {
    Making,
    Cloning,
    Ready,
    Starting,
    Started,
    Failed,
    Cancelled,
    Removed,
}

// Earlier versions read an installed directory as a bare identity. They
// preserve an existing-folder job as an unknown record instead of retrying
// it as an empty folder they made.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum JobFolder {
    Installed(Identity),
    Existing {
        identity: Identity,
        seen: Vec<String>,
        trust: bool,
    },
}

#[derive(Serialize, Deserialize)]
pub(super) struct Job {
    device: String,
    id: String,
    at: u64,
    path: String,
    name: String,
    url: Option<String>,
    worker: Option<String>,
    lease: Option<PathBuf>,
    folder: Option<JobFolder>,
    #[serde(skip)]
    pub(super) confirmed: bool,
    state: State,
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    has: Option<Vec<String>>,
    agent: Option<String>,
    text: Option<String>,
    #[serde(default)]
    digest: Option<String>,
    start: String,
    token: Option<String>,
    agents: Value,
    signed_out: bool,
}

fn digest(text: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(text.as_bytes()))
}
fn millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
impl Job {
    fn new(device: String, id: String, path: String, name: String, offered: &Value) -> Self {
        Self {
            device,
            id,
            at: millis(),
            path,
            name,
            url: None,
            worker: None,
            lease: None,
            folder: None,
            confirmed: false,
            state: State::Making,
            kind: None,
            has: None,
            agent: None,
            text: None,
            digest: None,
            start: uuid::Uuid::new_v4().to_string(),
            token: None,
            agents: offered["agents"].clone(),
            signed_out: offered["signedOut"] == true,
        }
    }

    fn project(&self) -> PathBuf {
        Path::new(&self.path).join(&self.name)
    }
    pub(super) fn matches_folder(&self, project: &Path) -> bool {
        let Some(
            JobFolder::Installed(saved)
            | JobFolder::Existing {
                identity: saved, ..
            },
        ) = &self.folder
        else {
            return false;
        };
        self.project().as_os_str() == project.as_os_str()
            && identity(project).as_ref() == Some(saved)
    }

    fn replay_start(&self, core: &Core, agent: &str, text: &str) -> Value {
        if self.agent.as_deref() == Some(agent)
            && (self.text.as_deref() == Some(text) || self.digest.as_ref() == Some(&digest(text)))
        {
            self.view(core)
        } else {
            error("conflict")
        }
    }

    fn unused(&self) -> bool {
        self.state == State::Ready && self.agent.is_none()
    }

    pub(super) fn made_with_settings(&self, core: &Core) -> bool {
        self.url.is_none()
            && core.home().is_none_or(|home| {
                !crate::chats::foreign_in(
                    &core.registry.snapshot(),
                    home,
                    &self.project(),
                    &crate::env::environment().vars,
                )
                .is_empty()
            })
    }

    fn view(&self, core: &Core) -> Value {
        let percent = if self.state == State::Cloning {
            core.clones
                .percent(self.worker.as_deref().unwrap_or_default())
        } else if self.folder.is_some() {
            100
        } else {
            0
        };
        let mut answer = json!({"id":self.id,"at":self.at,"path":self.path,"name":self.name,"project":self.project(),
            "url":self.url,"state":self.state,"percent":percent,"agent":self.agent,
            "text":self.text,"token":self.token,"kind":self.kind,"agents":self.agents,"signedOut":self.signed_out});
        if let Some(names) = &self.has {
            answer["has"] = json!(names);
        }
        answer
    }
    fn fail(&mut self, kind: &str) {
        self.state = State::Failed;
        self.kind = Some(kind.into());
    }
    fn installed(&mut self, core: &Core, id: Identity) {
        let _ = core.save_open(&self.project(), &id);
        self.folder = Some(JobFolder::Installed(id));
        self.state = State::Ready;
    }
    fn recover(&mut self, home: &Path) -> Result<(), String> {
        match self.state {
            State::Making | State::Cloning | State::Starting
                if self.lease.as_ref().is_some_and(|path| {
                    File::options()
                        .read(true)
                        .write(true)
                        .open(path)
                        .is_ok_and(|f| {
                            matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock))
                        })
                }) => {}
            State::Cloning | State::Making => self.fail("interrupted"),
            State::Starting => {
                let receipts = Receipts::snapshot(home, super::super::now_secs())?;
                if let Ok(Some(answer)) = receipts.lookup(&self.device, &self.start) {
                    self.sent(answer);
                } else {
                    self.fail("interrupted");
                }
            }
            _ => (),
        }
        Ok(())
    }
    fn sent(&mut self, answer: Value) {
        self.token = answer["token"].as_str().map(str::to_owned);
        self.digest = self.text.take().as_deref().map(digest);
        self.state = State::Started;
    }
}

// Atomic replacement lets readers take a snapshot during any mutation.
// A live worker owns a separate lease while Git or the agent starts.
struct Book {
    _lock: Option<File>,
    path: PathBuf,
    jobs: Vec<Job>,
    unknown: Vec<Value>,
}
impl Book {
    fn open(core: &Core) -> Result<Self, String> {
        Self::read(core, true)
    }
    fn read(core: &Core, write: bool) -> Result<Self, String> {
        let home = core.home().ok_or("Missing home")?;
        let path = session_store::store_path(home).with_file_name("phone-projects.json");
        let lock = write
            .then(|| session_store::lock_resolved(&path))
            .transpose()?;
        let records: Vec<Value> = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.to_string()),
        };
        let mut jobs = vec![];
        let mut unknown = vec![];
        let now = millis();
        let mut recovered = false;
        for value in records {
            let Ok(mut job) = serde_json::from_value::<Job>(value.clone()) else {
                unknown.push(value);
                continue;
            };
            if job.at < 1_000_000_000_000 {
                job.at *= 1000;
            }
            if now.saturating_sub(job.at) >= LIFETIME * 1000 {
                continue;
            }
            if job.unused() && now.saturating_sub(job.at) > 86_400_000 {
                job.state = State::Removed;
                recovered = true;
            }
            if job.state == State::Started && job.text.is_some() {
                job.digest = job.text.take().as_deref().map(digest);
                recovered = true;
            }
            let state = job.state;
            if (write || state != State::Making) && job.recover(home).is_err() {
                unknown.push(value);
                continue;
            }
            recovered |= state != job.state;
            jobs.push(job);
        }
        let book = Self {
            _lock: lock,
            path,
            jobs,
            unknown,
        };
        if write && recovered {
            book.save()?;
        }
        Ok(book)
    }
    fn save(&self) -> Result<(), String> {
        assert!(self._lock.is_some());
        let data: Vec<_> = self
            .jobs
            .iter()
            .map(|j| json!(j))
            .chain(self.unknown.iter().cloned())
            .collect();
        session_store::write_atomic_resolved(
            &self.path,
            &serde_json::to_string(&data).map_err(|e| e.to_string())?,
        )
    }

    fn find(&self, owner: &str, id: &str) -> Option<usize> {
        self.jobs
            .iter()
            .position(|j| j.device == owner && j.id == id && j.state != State::Removed)
    }

    fn finish(mut self, core: &Core, i: usize) -> Result<Value, String> {
        let job = &mut self.jobs[i];
        if job.state != State::Ready || job.agent.is_none() {
            self.save()?;
            let result = self.jobs[i].view(core);
            drop(self);
            core.jobs_changed();
            return Ok(result);
        }
        let lease = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())
            .map_err(|e| e.to_string())?;
        lease.as_file().try_lock().map_err(|e| e.to_string())?;
        job.lease = Some(lease.path().into());
        job.state = State::Starting;
        self.save()?;
        let mut job = self.jobs.swap_remove(i);
        drop(self);
        if job.existing() {
            crate::served::folder_job_saved();
        }
        core.jobs_changed();
        let project = job.project();
        let result = job.prepare_start(core, &project).and_then(|()| {
            let request = Request {
                id: job.start.clone(),
                project: project.to_string_lossy().into_owned(),
                agent: job.agent.clone().unwrap(),
                text: job.text.clone().unwrap(),
            };
            core.launch_phone(job.device.clone(), request, Some(&mut job))
                .map_err(|why| match why.as_str() {
                    "gone" => "gone",
                    "refused" => "refused",
                    "trustRequired" => "trustRequired",
                    _ => "startFailed",
                })
        });
        let mut book = Self::open(core)?;
        let i = book.find(&job.device, &job.id).ok_or("Missing job")?;
        let row = &mut book.jobs[i];
        if row.state == State::Starting && row.start == job.start {
            match result {
                Ok(answer) => row.sent(answer),
                Err(kind) => {
                    row.fail(kind);
                    row.has = job.has;
                }
            }
            book.save()?;
        }
        let result = book.jobs[i].view(core);
        drop(book);
        core.jobs_changed();
        Ok(result)
    }
}

fn installed_folder(path: &Path) -> Option<Identity> {
    let stamp = identity(path)?;
    (identity(path).as_ref() == Some(&stamp)).then_some(stamp)
}

struct Progress {
    core: Arc<Core>,
    device: String,
    id: String,
    _lease: tempfile::NamedTempFile,
}

impl Sink for Progress {
    fn emit(&self, _: &str, update: Value) {
        if update["state"] == "running" {
            self.core.jobs_changed();
            return;
        }
        // Git has already installed the checkout. Its worker owns the
        // lease and can wait for the disk without holding the job lock.
        let installed = if update["state"] == "complete" {
            update["path"]
                .as_str()
                .map(Path::new)
                .and_then(|path| installed_folder(path).map(|id| (path, id)))
        } else {
            None
        };
        if let Ok(mut book) = Book::open(&self.core) {
            if let Some(i) = book.find(&self.device, &self.id) {
                let job = &mut book.jobs[i];
                if job.state != State::Cloning || job.worker.as_deref() != update["id"].as_str() {
                    return;
                }
                match update["state"].as_str() {
                    Some("complete") => match installed {
                        Some((path, id)) if path == job.project() => job.installed(&self.core, id),
                        _ => job.fail("invalidPlace"),
                    },
                    Some("cancelled") if self.core.clones.stopping() => job.fail("interrupted"),
                    Some("cancelled") => job.state = State::Cancelled,
                    _ if update["message"].as_str().is_some_and(cloning::unreachable) => {
                        job.fail("unreachable")
                    }
                    _ => job.fail("cloneFailed"),
                }
                let _ = book.finish(&self.core, i);
            }
        }
    }
}

impl Core {
    pub(crate) fn phone_allowed(&self, owner: &str) -> bool {
        if self.phone_starts.removed.lock().unwrap().contains(owner) {
            return false;
        }
        self.phone_starts
            .peers
            .lock()
            .unwrap()
            .as_ref()
            .is_none_or(|peers| {
                owner.parse().is_ok_and(|id| {
                    matches!(
                        peers.platform(&id),
                        Some(
                            crate::account_crypto::wire::Platform::Android
                                | crate::account_crypto::wire::Platform::Ios
                        )
                    )
                })
            })
    }

    pub fn phone_host_closed(&self) {
        self.phone_peers(&crate::relay_host::Peers::default());
    }
    pub(crate) fn phone_peers(&self, peers: &crate::relay_host::Peers) {
        let previous = self
            .phone_starts
            .peers
            .lock()
            .unwrap()
            .replace(peers.clone());
        let log = peers.removals();
        if log.removed().any(|id| {
            log.removes_verified(id)
                && previous
                    .as_ref()
                    .is_none_or(|old| !old.removals().removes_verified(id))
        }) {
            self.remove_command_lookups(|device| {
                device.parse().is_ok_and(|id| log.removes_verified(&id))
            });
        }
        self.prune_phone_jobs();
    }

    pub fn phone_removed(&self, owner: &str) {
        self.phone_starts
            .removed
            .lock()
            .unwrap()
            .insert(owner.to_owned());
        self.remove_command_lookups(|device| device == owner);
        self.prune_phone_jobs();
    }

    fn prune_phone_jobs(&self) {
        let Ok(mut book) = Book::open(self) else {
            return;
        };
        let mut changed = false;
        for job in &mut book.jobs {
            if self.phone_allowed(&job.device)
                || matches!(job.state, State::Removed | State::Started)
            {
                continue;
            }
            if job.state == State::Cloning {
                if let Some(worker) = &job.worker {
                    let _ = self.clones.cancel(worker);
                }
            }
            if matches!(
                job.state,
                State::Cloning | State::Making | State::Starting | State::Ready
            ) || job.text.is_some()
            {
                job.fail("refused");
                job.text = None;
                changed = true;
            }
        }
        if changed {
            let _ = book.save();
            drop(book);
            self.jobs_changed();
        }
    }

    pub(in crate::api) fn retire_phone_project(&self, project: &Path) {
        let Some(home) = self.home() else { return };
        if !session_store::store_path(home)
            .with_file_name("phone-projects.json")
            .exists()
        {
            return;
        }
        let Ok(mut book) = Book::open(self) else {
            return;
        };
        let mut changed = false;
        for job in &mut book.jobs {
            if job.unused() && job.project() == project {
                job.state = State::Removed;
                changed = true;
            }
        }
        if changed && book.save().is_ok() {
            drop(book);
            self.jobs_changed();
        }
    }

    fn opened_path(&self) -> Result<PathBuf, String> {
        Ok(
            session_store::store_path(self.home().ok_or("Missing home")?)
                .with_file_name("phone-opened.json"),
        )
    }
    fn opened(&self, repair: bool) -> Result<std::collections::BTreeMap<String, Identity>, String> {
        match fs::read(self.opened_path()?) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(opened) => Ok(opened),
                Err(_) if repair => {
                    let path = self.opened_path()?;
                    let mut aside = path.with_extension("damaged");
                    if aside.exists() {
                        aside = path.with_extension(format!("{}.damaged", uuid::Uuid::new_v4()));
                    }
                    fs::rename(path, aside).map_err(|e| e.to_string())?;
                    Ok(Default::default())
                }
                Err(e) => Err(e.to_string()),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn phone_opened_projects(&self) -> Result<Vec<String>, String> {
        let paths = self
            .opened(false)?
            .into_iter()
            .map(|(p, id)| (PathBuf::from(p), Some(id)))
            .collect();
        Ok(self
            .project_reads(paths, folders::ProjectQuery::List)?
            .rows
            .into_iter()
            .map(|(p, _)| p.to_string_lossy().into_owned())
            .collect())
    }

    pub(super) fn phone_folders(&self) -> Result<Vec<PathBuf>, String> {
        Ok(self
            .available_projects(None, false)?
            .rows
            .into_iter()
            .map(|(p, _)| p)
            .collect())
    }
    pub(crate) fn phone_adopted(&self, paths: &[String]) {
        if self.daemon || paths.is_empty() {
            return;
        }
        let Ok(file) = self.opened_path() else { return };
        if !file.exists() {
            return;
        }
        let Ok(_lock) = session_store::lock_resolved(&file) else {
            return;
        };
        if let Ok(mut opened) = self.opened(false) {
            let before = opened.len();
            opened.retain(|p, _| !paths.contains(p));
            if before != opened.len() {
                let _ = session_store::write_atomic_resolved(&file, &json!(opened).to_string());
            }
        }
    }
    fn record_open(&self, path: &Path, id: &Identity) -> Result<(), String> {
        if identity(path).as_ref() != Some(id) {
            return Err("gone".into());
        }
        self.save_open(path, id)
    }

    fn save_open(&self, path: &Path, id: &Identity) -> Result<(), String> {
        let file = self.opened_path()?;
        let _lock = session_store::lock_resolved(&file)?;
        let mut opened = self.opened(true)?;
        let key = path.to_string_lossy().into_owned();
        if opened.get(&key) != Some(id) {
            opened.insert(key, id.clone());
            session_store::write_atomic_resolved(&file, &json!(opened).to_string())?;
            drop(_lock);
            self.sink.emit("phone_project_opened", json!(path));
        }
        Ok(())
    }

    pub(crate) fn serve_phone_projects(self: &Arc<Self>) {
        let _ = self.phone_starts.host.set(Arc::downgrade(self));
    }

    fn jobs_changed(&self) {
        self.sink.emit(
            crate::sessions_held::SESSIONS_HELD,
            json!({"rows":[],"gone":[],"projectJobsChanged":true}),
        );
    }

    pub(crate) fn phone_jobs(&self) -> Result<Value, String> {
        let owner = device()?;
        let book = Book::read(self, false)?;
        Ok(Value::Array(
            book.jobs
                .iter()
                .filter(|j| {
                    j.device == owner
                        && !matches!(j.state, State::Started | State::Removed | State::Making)
                })
                .map(|j| j.view(self))
                .collect(),
        ))
    }

    fn choices(&self, owner: &str) -> Result<Value, String> {
        let home =
            dunce::canonicalize(self.home().ok_or("Missing home")?).map_err(|e| e.to_string())?;
        let private = Private::new(&home);
        let folders::Projects {
            rows: mut folders,
            cut,
        } = self.available_projects(None, true)?;
        if !self.phone_allowed(owner) {
            return Ok(error("refused"));
        }
        let mut recent = std::collections::HashMap::new();
        for (project, time) in self.sessions_held.recent_projects() {
            let latest = recent.entry(PathBuf::from(project)).or_insert(0);
            *latest = time.max(*latest);
        }
        for run in self.runs_here() {
            if let (Some(project), Some(time)) = (run.project, run.started) {
                let latest = recent.entry(PathBuf::from(project)).or_insert(0);
                *latest = time.max(*latest);
            }
        }
        folders.sort_by_key(|(p, _)| std::cmp::Reverse(recent.get(p).copied().unwrap_or_default()));
        let mut places: Vec<Value> = Vec::new();
        let mut repositories = vec![];
        for (folder, details) in folders {
            if !details["repository"].is_null() {
                repositories.push(details["repository"].clone());
            }
            let Some(parent) = folder.parent().filter(|_| details["place"] == true) else {
                continue;
            };
            if let Some(place) = places
                .iter_mut()
                .find(|p| p["path"].as_str() == parent.to_str())
            {
                place["count"] = json!(place["count"].as_u64().unwrap() + 1);
            } else {
                let label = match parent.strip_prefix(&home) {
                    Ok(p) if p.as_os_str().is_empty() => PathBuf::from("~"),
                    Ok(p) => Path::new("~").join(p),
                    Err(_) => parent.to_owned(),
                };
                places.push(json!({"path":parent,"label":label,"count":1,"home":parent==home}));
            }
        }
        if !places.iter().any(|p| p["home"] == true) && private.place(&home, &home) {
            places.push(json!({"path":home,"label":"~","count":0,"home":true}));
        }
        let mut answer =
            json!({"places":places,"repositories":repositories,"jobs":self.phone_jobs()?});
        if cut {
            answer["cut"] = json!(true);
        }
        Ok(answer)
    }

    pub(crate) fn phone_project(&self, params: Value) -> Result<Value, String> {
        let owner = device()?;
        if !self.phone_allowed(&owner) {
            return Ok(error("refused"));
        }
        let call: Call =
            serde_json::from_value(params).map_err(|_| "Invalid phone project request")?;
        Ok(self
            .project_call(owner, call)
            .unwrap_or_else(|_| error("failed")))
    }

    fn project_call(&self, owner: String, call: Call) -> Result<Value, String> {
        match call {
            Call::Folders { path } => self.list_place(&owner, path),
            Call::Folder { path, name } => Ok(self
                .inspect_folder(&owner, &path, &name)
                .map(|(answer, _)| answer)
                .unwrap_or_else(|e| e)),
            Call::Open(open) => self.open_folder(owner, open),
            Call::Choices => self.choices(&owner),
            Call::Target { path, name } => {
                let target = self.target(&path, Some(&name), false);
                if !self.phone_allowed(&owner) {
                    return Ok(error("refused"));
                }
                Ok(target.map(|(answer, _)| answer).unwrap_or_else(|e| e))
            }
            Call::Check { path, address: raw } => {
                if !address(&raw, false) {
                    return Ok(error("invalidAddress"));
                }
                if let Err(why) = self.target(&path, None, false) {
                    return Ok(why);
                }
                if !self.phone_allowed(&owner) {
                    return Ok(error("refused"));
                }
                let mut answer = cloning::with_sink(
                    self,
                    json!({"op":"check","path":path,"address":raw}),
                    self.sink.clone(),
                    Some(&owner),
                )?;
                if answer["state"] == "unknownKey" {
                    let host = answer["host"]
                        .as_str()
                        .unwrap_or_default()
                        .trim_end_matches('.')
                        .to_ascii_lowercase();
                    let fingerprint = answer["fingerprint"].as_str().unwrap_or_default();
                    answer["published"] = json!(cloning::ssh::published(&host, fingerprint));
                }
                if !matches!(answer["state"].as_str(), Some("readable" | "unknownKey")) {
                    answer["kind"] = answer["state"].take();
                    answer["state"] = json!("error");
                }
                Ok(answer)
            }
            Call::TrustKey {
                path,
                url,
                host,
                port,
                fingerprint,
            } => {
                if !address(&url, true) {
                    return Ok(error("invalidAddress"));
                }
                if let Err(why) = self.target(&path, None, false) {
                    return Ok(why);
                }
                if !self.phone_allowed(&owner) {
                    return Ok(error("refused"));
                }
                if cloning::ssh::published(
                    host.trim_end_matches('.').to_ascii_lowercase().as_str(),
                    &fingerprint,
                ) == Some(false)
                {
                    return Ok(error("wrongKey"));
                }
                let input = json!({"op":"trust","path":path,"url":url,"host":host,"port":port,"fingerprint":fingerprint});
                let receipt = digest(&json!([owner, input]).to_string());
                let accepted = session_store::store_path(self.home().ok_or("Missing home")?)
                    .with_file_name("phone-host-keys.json");
                let keys = || -> Result<Vec<String>, String> {
                    match fs::read(&accepted) {
                        Ok(data) => serde_json::from_slice(&data).map_err(|e| e.to_string()),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
                        Err(e) => Err(e.to_string()),
                    }
                };
                if !keys()?.contains(&receipt) {
                    if let Err(why) =
                        cloning::with_sink(self, input, self.sink.clone(), Some(&owner))
                    {
                        return Ok(error(match why.as_str() {
                            "unreachable" | "Could not read the server key" => "unreachable",
                            "Server key no longer matches the check" | "The server key changed" => {
                                "changedKey"
                            }
                            _ => "refused",
                        }));
                    }
                    let _lock = session_store::lock_resolved(&accepted)?;
                    let mut keys = keys()?;
                    if !keys.contains(&receipt) {
                        keys.push(receipt);
                    }
                    session_store::write_atomic_resolved(&accepted, &json!(keys).to_string())?;
                }
                Ok(json!({"state":"trusted"}))
            }
            Call::Make { id, path, name } => self.make_job(owner, id, path, name, None),
            Call::Clone {
                id,
                path,
                name,
                url,
            } => self.make_job(owner, id, path, name, Some(url)),
            Call::Start { ref id, .. } | Call::Cancel { ref id } | Call::Remove { ref id } => {
                let mut book = Book::open(self)?;
                if !self.phone_allowed(&owner) {
                    return Ok(error("refused"));
                }
                let Some(mut i) = book.find(&owner, id) else {
                    return Ok(error("unknownJob"));
                };
                let mut job = &mut book.jobs[i];
                match call {
                    Call::Start {
                        agent, text, trust, ..
                    } => {
                        if job.existing() {
                            return Ok(error("conflict"));
                        }
                        if job.url.is_some() && !trust {
                            return Ok(error("trustRequired"));
                        }
                        let retry = job.state == State::Failed
                            && job.folder.is_some()
                            && matches!(job.kind.as_deref(), Some("interrupted" | "startFailed"));
                        if retry || (!trust && job.state == State::Ready && job.agent.is_none()) {
                            let start = job.start.clone();
                            let state = job.state;
                            let snapshot = book.jobs.swap_remove(i);
                            drop(book);
                            let path = snapshot.path.clone();
                            let check =
                                self.probe(&path, Probe::Start(start.clone()), WAIT, move |core| {
                                    if !snapshot.matches_folder(&snapshot.project()) {
                                        return Err(error("invalidPlace"));
                                    }
                                    Ok((json!(snapshot.made_with_settings(core)), None))
                                });
                            book = Book::open(self)?;
                            if !self.phone_allowed(&owner) {
                                return Ok(error("refused"));
                            }
                            let Some(row) = book.find(&owner, id) else {
                                return Ok(error("unknownJob"));
                            };
                            i = row;
                            job = &mut book.jobs[i];
                            if job.start != start || job.state != state {
                                return Ok(job.replay_start(self, &agent, &text));
                            }
                            match check {
                                Err(e) => return Ok(e),
                                Ok((foreign, _)) if !trust && foreign == true => {
                                    return Ok(error("trustRequired"))
                                }
                                _ => (),
                            }
                        }
                        if retry {
                            job.start = uuid::Uuid::new_v4().to_string();
                            job.state = State::Ready;
                            job.agent = None;
                            job.kind = None;
                        }
                        if job.agent.is_some() {
                            return Ok(job.replay_start(self, &agent, &text));
                        }
                        if !matches!(job.state, State::Cloning | State::Ready)
                            || text.trim().is_empty()
                            || text.len() > 65536
                        {
                            return Ok(error("conflict"));
                        }
                        if !job
                            .agents
                            .as_array()
                            .is_some_and(|agents| agents.iter().any(|a| a["value"] == agent))
                        {
                            return Ok(error("agentUnavailable"));
                        }
                        job.confirmed = trust;
                        job.agent = Some(agent);
                        job.text = Some(text);
                    }
                    Call::Cancel { .. } => {
                        if job.state == State::Cloning {
                            let answer = self
                                .clones
                                .cancel(job.worker.as_deref().ok_or("Missing worker")?)?;
                            if answer["state"] == "cancelling" {
                                job.state = State::Cancelled;
                            } else {
                                return Ok(error("conflict"));
                            }
                        } else if job.state != State::Cancelled {
                            return Ok(error("conflict"));
                        }
                    }
                    Call::Remove { .. } => {
                        if !matches!(job.state, State::Failed | State::Cancelled) {
                            return Ok(error("conflict"));
                        }
                        job.state = State::Removed;
                        job.text = None;
                        book.save()?;
                        drop(book);
                        self.jobs_changed();
                        return Ok(json!({"state":"removed"}));
                    }
                    _ => unreachable!(),
                }
                book.finish(self, i)
            }
        }
    }

    fn make_job(
        &self,
        owner: String,
        id: String,
        path: String,
        name: String,
        url: Option<String>,
    ) -> Result<Value, String> {
        if uuid::Uuid::parse_str(&id).is_err() {
            return Ok(error("conflict"));
        }
        let prior = |book: &Book| {
            if !self.phone_allowed(&owner) {
                return Some(error("refused"));
            }
            if let Some(j) = book.jobs.iter().find(|j| j.id == id) {
                return Some(if j.device != owner {
                    error("unknownJob")
                } else if j.existing()
                    || j.path != path
                    || j.name != name
                    || j.url != url
                    || j.state == State::Removed
                {
                    error("conflict")
                } else if j.state == State::Making {
                    error("noAnswer")
                } else {
                    j.view(self)
                });
            }
            let own = book
                .jobs
                .iter()
                .filter(|j| j.device == owner && j.state != State::Removed);
            if own.clone().count() >= LIMIT
                || (url.is_some()
                    && own
                        .filter(|j| {
                            j.state == State::Cloning
                                || (j.state == State::Making && j.url.is_some())
                        })
                        .count()
                        >= 3)
            {
                return Some(error("tooMany"));
            }
            None
        };
        if let Some(reply) = prior(&Book::open(self)?) {
            return Ok(reply);
        }
        if url.as_ref().is_some_and(|s| !address(s, true)) {
            return Ok(error("invalidAddress"));
        }
        let deadline = std::time::Instant::now() + WAIT;
        let target = self.target(&path, Some(&name), true);
        let mut book = Book::open(self)?;
        if let Some(reply) = prior(&book) {
            return Ok(reply);
        }
        let (offered, parent) = match target {
            Ok((offered, Some(parent))) => (offered, parent),
            Ok(_) => return Ok(error("invalidPlace")),
            Err(e) => return Ok(e),
        };
        let lease = tempfile::NamedTempFile::new_in(book.path.parent().unwrap())
            .map_err(|e| e.to_string())?;
        lease.as_file().try_lock().map_err(|e| e.to_string())?;
        let mut job = Job::new(
            owner.clone(),
            id.clone(),
            path.clone(),
            name.clone(),
            &offered,
        );
        job.url = url.clone();
        job.lease = Some(lease.path().to_owned());
        let start = job.start.clone();
        book.jobs.push(job);
        book.save()?;
        let job = book.jobs.pop().unwrap();
        drop(book);

        let result = self.install(&job, parent, deadline);
        let mut book = Book::open(self)?;
        let i = book.find(&owner, &id).ok_or("Missing job")?;
        let job = &mut book.jobs[i];
        if job.state != State::Making || job.start != start {
            return Ok(job.view(self));
        }
        if !self.phone_allowed(&owner) {
            job.fail("refused");
        } else if let Err(why) = result {
            job.fail(why["kind"].as_str().unwrap_or("failed"));
        } else if url.is_some() && std::time::Instant::now() >= deadline {
            job.fail("noAnswer");
        } else if let Some(url) = url {
            let core = self
                .phone_starts
                .host
                .get()
                .and_then(|w| w.upgrade())
                .ok_or("Missing host")?;
            let sink = Arc::new(Progress {
                core,
                device: owner.clone(),
                id,
                _lease: lease,
            });
            match cloning::with_sink(
                self,
                json!({"op":"start","path":path,"name":name,"url":url}),
                sink,
                Some(&owner),
            ) {
                Ok(started) => {
                    job.worker = started["id"].as_str().map(str::to_owned);
                    job.state = State::Cloning;
                }
                Err(_) => job.fail("cloneFailed"),
            }
        } else if let Ok((_, Some(stamp))) = result {
            job.installed(self, stamp);
        } else {
            job.fail("invalidPlace");
        }
        book.finish(self, i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        account_crypto::wire::Platform,
        caller::{from_device, RelayDevice},
        scratch::Scratch,
    };

    pub(super) fn host(home: &Path) -> Arc<Core> {
        let core = Arc::new(Core::with_store(
            crate::hub::Hub::new(Default::default()),
            Some(dunce::canonicalize(home).unwrap()),
            crate::adapter::Registry::for_test(vec![]),
            true,
        ));
        core.serve_phone_projects();
        core
    }

    pub(super) fn call(core: &Core, phone: u8, params: Value) -> Value {
        from_device(
            Some(RelayDevice {
                id: [phone; 16].into(),
                platform: Some(Platform::Android),
            }),
            || {
                crate::protocol::dispatch(core, "phone_project", params, |_| Box::new(|_| true))
                    .unwrap()
            },
        )
    }

    #[test]
    fn only_a_paired_phone_can_use_the_narrow_surface() {
        let home = Scratch::new("phone-scope");
        let core = host(&home);
        assert!(core.phone_project(json!({"op":"choices"})).is_err());
        let hello = crate::protocol::dispatch(
            &core,
            "hello",
            json!({"protocol":[1,1],"phoneList":true}),
            |_| Box::new(|_| true),
        )
        .unwrap();
        assert!(chord_link::protocol::can(&hello, "phoneMakeProjects"));
        assert!(chord_link::protocol::can(&hello, "phoneOpenFolders"));
        let peer = Some(RelayDevice {
            id: [1; 16].into(),
            platform: Some(Platform::Ios),
        });
        assert!(crate::caller::may_call(peer, "phone_project"));
        for method in [
            "list_dirs",
            "create_project",
            "clone_repository",
            "integrated_trust",
            "open_project",
        ] {
            assert!(!crate::caller::may_call(peer, method));
        }
        for request in [
            json!({"op":"publicKey"}),
            json!({"op":"makeKey"}),
            json!({"op":"inventory"}),
            json!({"op":"check","path":"p","address":"team/repo","login":"secret"}),
            json!({"op":"start","id":"i","agent":"x","text":"go","trust":true,"project":"elsewhere"}),
            json!({"op":"clone","path":"p","id":"i","name":"n","url":"u","subpath":"dir"}),
        ] {
            assert!(serde_json::from_value::<Call>(request).is_err());
        }
    }

    #[test]
    fn only_exact_listed_places_and_one_new_child() {
        let home = Scratch::new("phone-places");
        let core = host(&home);
        let root = core.home().unwrap();
        let parent = root.join("Work");
        let known = parent.join("known");
        fs::create_dir_all(&known).unwrap();
        core.plugin_projects(vec![known.to_str().unwrap().into()])
            .unwrap();
        let ask = |request| call(&core, 1, request);
        let places = ask(json!({"op":"choices"}));
        assert_eq!(places["places"][0]["path"], json!(parent));
        assert_eq!(places["places"][1]["home"], true);
        assert_eq!(
            ask(json!({"op":"target","path":parent,"name":"known"}))["project"],
            json!(known)
        );
        let id = uuid::Uuid::new_v4().to_string();
        let make =
            |path: &Path, name: &str| ask(json!({"op":"make","id":id,"path":path,"name":name}));
        for p in [
            known.clone(),
            parent.join(".."),
            root.join("work"),
            root.join("unknown"),
        ] {
            assert_eq!(make(&p, "new")["kind"], "invalidPlace");
        }
        for name in ["..", ".", "a/b", "a\\b", ".git", ".ssh", "", "C:temp"] {
            assert_eq!(make(&parent, name)["kind"], "invalidName");
        }
        assert_eq!(make(&parent, "known")["kind"], "taken");
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(&known, parent.join("link")).unwrap();
            assert_eq!(make(&parent, "link")["kind"], "taken");
            symlink(&parent, root.join("alias")).unwrap();
            assert_eq!(make(&root.join("alias"), "outside")["kind"], "invalidPlace");
        }
        let made = make(&parent, "fresh");
        assert_eq!(made["state"], "ready", "{made}");
        assert_eq!(make(&parent, "fresh"), made);
        assert_eq!(make(&parent, "other")["kind"], "conflict");
        assert_eq!(parent.join("fresh").read_dir().unwrap().count(), 0);
        let reopened = host(&home);
        assert_eq!(
            call(
                &reopened,
                1,
                json!({"op":"make","id":id,"path":parent,"name":"fresh"})
            ),
            made
        );
        assert_eq!(call(&core, 2, json!({"op":"choices"}))["jobs"], json!([]));
        for request in [
            json!({"op":"make","id":id,"path":parent,"name":"different"}),
            json!({"op":"cancel","id":id}),
            json!({"op":"remove","id":id}),
            json!({"op":"start","id":id,"agent":"x","text":"go","trust":true}),
        ] {
            assert_eq!(call(&core, 2, request)["kind"], "unknownJob");
        }
    }

    #[test]
    fn check_and_clone_refuse_paths_helpers_logins_and_options_before_git() {
        let home = Scratch::new("phone-url");
        let core = host(&home);
        let path = core.home().unwrap();
        for url in [
            "ext::sh",
            "file:/tmp/x",
            "FILE:///tmp/x",
            "/tmp/x",
            "../x",
            "./x",
            "C:/x",
            "-x/y",
            "-oProxyCommand=x:repo",
            "ssh://-p/dir",
            "git@-o:repo",
            "ssh://-o@host/repo",
            "ssh://host/%2Doption",
            "https://secret@host/repo",
            "https://u:p@host/repo",
            "https://host/x?token=login",
            "git@host:x\n",
        ] {
            assert_eq!(
                call(&core, 1, json!({"op":"check","address":url,"path":path}))["kind"],
                "invalidAddress",
                "{url}"
            );
            assert_eq!(
                call(
                    &core,
                    1,
                    json!({"op":"clone","id":uuid::Uuid::new_v4().to_string(),"path":path,"name":"new","url":url})
                )["kind"],
                "invalidAddress",
                "{url}"
            );
        }
        for url in [
            "team/repo",
            "git@forge.test:team/repo",
            "https://forge.test/team/repo",
            "ssh://git@forge.test:2222/team/repo",
        ] {
            assert!(address(url, false));
        }
        for (host, kind) in [("github.com", "wrongKey"), ("forge.test", "refused")] {
            let url = format!("git@{host}:team/repo");
            core.clone_keys.remember(&url, host, 22, "SHA256:different");
            assert_eq!(
                call(
                    &core,
                    1,
                    json!({"op":"trustKey","path":path,"url":url,"host":host,"port":22,"fingerprint":"SHA256:different"})
                )["kind"],
                kind
            );
            assert!(core.clone_keys.take(&url, host, 22, "SHA256:different"));
        }
    }

    #[test]
    fn an_interrupted_clone_keeps_its_queued_message_and_cannot_restart_by_replay() {
        let home = Scratch::new("phone-interrupt");
        let core = host(&home);
        let id = uuid::Uuid::new_v4().to_string();
        let path = core.home().unwrap();
        let make = json!({"op":"make","id":id,"name":"new","path":path});
        assert_eq!(call(&core, 1, make)["state"], "ready");
        let lease = tempfile::NamedTempFile::new_in(path).unwrap();
        lease.as_file().try_lock().unwrap();
        let url = "git@forge.test:team/repo";
        {
            let mut book = Book::open(&core).unwrap();
            let job = &mut book.jobs[0];
            job.state = State::Cloning;
            job.url = Some(url.into());
            job.folder = None;
            job.lease = Some(lease.path().to_owned());
            job.agents = json!([{"value":"agent"}]);
            book.save().unwrap();
        }
        let clone = json!({"op":"clone","id":id,"name":"new","path":path,"url":url});
        assert_eq!(call(&core, 1, clone.clone())["state"], "cloning");
        let start = |trust: bool, text: &str| {
            call(
                &core,
                1,
                json!({"op":"start","id":id,"agent":"agent","trust":trust,"text":text}),
            )
        };
        assert_eq!(start(false, "go")["kind"], "trustRequired");
        let queued = start(true, "go");
        assert_eq!(queued["state"], "cloning");
        assert_eq!(start(true, "go"), queued);
        assert_eq!(start(true, "different")["kind"], "conflict");
        drop(lease);
        let reopened = host(&home);
        let failed = call(&reopened, 1, clone.clone());
        assert_eq!(failed["kind"], "interrupted");
        assert_eq!(failed["text"], "go");
        assert_eq!(
            call(&reopened, 1, json!({"op":"remove","id":id}))["state"],
            "removed"
        );
        assert_eq!(call(&reopened, 1, clone)["kind"], "conflict");
    }
}

#[cfg(all(test, unix))]
mod worker_tests {
    use super::*;
    use std::{
        io::Write,
        os::unix::{ffi::OsStrExt, fs::PermissionsExt},
        sync::mpsc,
        time::Duration,
    };

    struct Updates(mpsc::Sender<()>);
    impl Sink for Updates {
        fn emit(&self, _: &str, payload: Value) {
            if payload["projectJobsChanged"] == true {
                let _ = self.0.send(());
            }
        }
    }

    #[test]
    fn phone_clone_finishes_once_without_a_link_or_cancels_without_trusting() {
        let scratch = crate::scratch::Scratch::new("phone-worker");
        let home = dunce::canonicalize(scratch.path()).unwrap();
        let git = home.join("git");
        fs::write(
            &git,
            r#"#!/bin/sh
set -eu
case "$*" in
  *"config --get"*) exit 1;;
  *--get-url*) for last do :; done; echo "$last";exit 0;;
esac
mkdir checkout
printf 'Receiving objects:  64%%\r' >&2
read -r action < "$HOME/gate"
if test "$action" = network; then echo "fatal: connection reset by peer" >&2; exit 1; fi
test "$action" = finish
"#,
        )
        .unwrap();
        fs::set_permissions(&git, fs::Permissions::from_mode(0o700)).unwrap();
        let gate = home.join("gate");
        let name = std::ffi::CString::new(gate.as_os_str().as_bytes()).unwrap();
        // SAFETY: name is a live NUL-terminated path in this test's private home.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let mut writer = File::options().read(true).write(true).open(gate).unwrap();
        let (tx, rx) = mpsc::channel();
        let core = Arc::new(Core::with_store(
            Arc::new(Updates(tx)),
            Some(home.clone()),
            crate::api::tests::phone_test_registry(),
            true,
        ));
        core.serve_phone_projects();
        core.clones
            .test_env
            .set(std::collections::HashMap::from([(
                "PATH".into(),
                format!("{}:/bin:/usr/bin", home.display()),
            )]))
            .unwrap();
        let ask = |params| super::tests::call(&core, 1, params);
        for action in ["network", "finish", "fail", "cancel", "remove"] {
            let id = uuid::Uuid::new_v4().to_string();
            let clone = json!({"op":"clone","path":home,"name":action,"url":"https://forge.test/team/repo","id":id});
            let start =
                json!({"op":"start","id":id,"agent":"reforking","text":"First","trust":true});
            let job = || ask(clone.clone());
            assert_eq!(job()["state"], "cloning");
            let wait = || rx.recv_timeout(Duration::from_secs(60)).unwrap();
            while job()["percent"] == 0 {
                wait();
            }
            assert_eq!(
                super::tests::call(&core, 2, json!({"op":"cancel","id":id}))["kind"],
                "unknownJob"
            );
            assert_eq!(ask(start.clone())["state"], "cloning");
            if action == "cancel" {
                assert_eq!(ask(json!({"op":"cancel","id":id}))["state"], "cancelled");
            } else if action == "remove" {
                let owner = Book::open(&core).unwrap().jobs[0].device.clone();
                core.phone_removed(&owner);
                core.stop_clones();
                core.wait_clones();
                let book = Book::open(&core).unwrap();
                let row = &book.jobs[book.find(&owner, &id).unwrap()];
                assert_eq!(row.kind.as_deref(), Some("refused"));
                assert!(row.text.is_none());
                assert!(!home.join(action).exists());
                break;
            } else {
                writeln!(writer, "{action}").unwrap();
            }
            while matches!(job()["state"].as_str(), Some("cloning" | "starting")) {
                wait();
            }
            let done = job();
            if action == "network" {
                assert_eq!(done["kind"], "unreachable");
            }
            assert_eq!(
                crate::cloning::request(&core, json!({"op":"jobs"})).unwrap(),
                json!([])
            );
            if action == "finish" {
                assert!(done["text"].is_null());
            } else {
                assert_eq!(done["text"], "First");
            }
            if action == "finish" {
                assert_eq!(done["state"], "started", "{done}");
                assert_eq!(ask(start), done);
                assert_eq!(
                    fs::read_to_string(home.join(action).join("launched"))
                        .unwrap()
                        .lines()
                        .count(),
                    1
                );
                let row = core
                    .sessions_held()
                    .into_iter()
                    .find(|r| r.token == done["token"])
                    .unwrap();
                core.integrated_stop(row.run.as_deref().unwrap()).unwrap();
            } else {
                assert_eq!(
                    done["state"],
                    if action != "cancel" {
                        "failed"
                    } else {
                        "cancelled"
                    }
                );
                assert!(!home.join(action).exists());
            }
        }
    }
}

#[cfg(test)]
mod job_tests {
    use super::tests::{call, host};
    use super::*;
    use crate::{
        account_crypto::wire::Platform,
        caller::{from_device, RelayDevice},
        scratch::Scratch,
    };
    fn made() -> (Scratch, Arc<Core>, Value) {
        let home = Scratch::new("review-project");
        let core = host(&home);
        let job = call(
            &core,
            1,
            json!({"op":"make","id":uuid::Uuid::new_v4().to_string(),"path":core.home(),"name":"made"}),
        );
        (home, core, job)
    }
    fn list(core: &Core) -> Value {
        from_device(
            Some(RelayDevice {
                id: [1; 16].into(),
                platform: Some(Platform::Android),
            }),
            || {
                crate::protocol::dispatch(core, "sessions_held", json!({}), |_| unreachable!())
                    .unwrap()
            },
        )
    }
    #[test]
    fn damaged_open_list_is_kept_aside_without_failing_creation() {
        let (_h, c, _) = made();
        let file = c.opened_path().unwrap();
        fs::write(&file, b"{").unwrap();
        let job = call(
            &c,
            1,
            json!({"op":"make","id":uuid::Uuid::new_v4().to_string(),"path":c.home(),"name":"next"}),
        );
        assert_eq!(job["state"], "ready");
        assert_eq!(fs::read(file.with_extension("damaged")).unwrap(), b"{");
        assert_eq!(
            json!(c.phone_opened_projects().unwrap()),
            json!([job["project"]])
        );
    }

    #[test]
    fn unused_ready_job_expires_after_one_day() {
        let (_h, c, j) = made();
        let mut b = Book::open(&c).unwrap();
        b.jobs[0].at -= 86_400_001;
        b.save().unwrap();
        drop(b);
        assert_eq!(list(&c)["projectJobs"], json!([]));
        assert_eq!(
            call(
                &c,
                1,
                json!({"op":"start","id":j["id"],"agent":"agent","trust":false,"text":"go"})
            )["kind"],
            "unknownJob"
        );
        assert!(c
            .phone_folders()
            .unwrap()
            .contains(&PathBuf::from(j["project"].as_str().unwrap())));
    }

    #[cfg(unix)]
    fn with_agent() -> (Scratch, Arc<Core>, Value) {
        let home = Scratch::new("phone-made");
        let core = Arc::new(Core::with_store(
            crate::hub::Hub::new(Default::default()),
            Some(dunce::canonicalize(&home).unwrap()),
            crate::api::tests::phone_test_registry(),
            true,
        ));
        core.serve_phone_projects();
        let job = call(
            &core,
            1,
            json!({"op":"make","id":uuid::Uuid::new_v4().to_string(),"path":core.home(),"name":"made"}),
        );
        (home, core, job)
    }

    #[cfg(unix)]
    #[test]
    fn access_lost_during_launch_stops_before_delivery() {
        let (home, c, j) = with_agent();
        c.phone_starts
            .before_send
            .set(Core::phone_host_closed)
            .unwrap();
        let reply = call(
            &c,
            1,
            json!({"op":"start","id":j["id"],"agent":"reforking","trust":false,"text":"go"}),
        );
        assert!(home.join("made/launched").exists());
        assert_eq!(reply["kind"], "refused");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !c.integrated_standings().is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "revoked session still running"
            );
            std::thread::park_timeout(std::time::Duration::from_millis(5));
        }
        assert!(
            Receipts::snapshot(c.home().unwrap(), crate::api::now_secs())
                .unwrap()
                .entries
                .is_empty()
        );
    }

    #[cfg(unix)]
    #[test]
    fn ordinary_start_retires_the_unused_job() {
        let (_home, c, j) = with_agent();
        let answer = from_device(
            Some(RelayDevice {
                id: [2; 16].into(),
                platform: Some(Platform::Android),
            }),
            || {
                c.phone_start(Request {
                    id: uuid::Uuid::new_v4().to_string(),
                    project: j["project"].as_str().unwrap().to_string(),
                    agent: "reforking".into(),
                    text: "message".into(),
                })
            },
        )
        .unwrap();
        let row = c
            .sessions_held()
            .into_iter()
            .find(|row| row.token == answer["token"])
            .unwrap();
        crate::integrated::stop_for_takeover(&c.integrated, row.run.as_deref().unwrap()).unwrap();
        assert_eq!(
            call(
                &c,
                1,
                json!({"op":"start","id":j["id"],"agent":"reforking","trust":false,"text":"go"})
            )["kind"],
            "unknownJob"
        );
        assert_eq!(list(&c)["projectJobs"], json!([]));
    }

    #[cfg(unix)]
    #[test]
    fn made_folder_allows_ordinary_files_and_asks_for_instructions() {
        for (instructions, retry) in [(true, false), (false, false), (false, true)] {
            let (home, c, j) = with_agent();
            if retry {
                let mut book = Book::open(&c).unwrap();
                let job = &mut book.jobs[0];
                job.agent = Some("reforking".into());
                job.text = Some("first try".into());
                job.fail("startFailed");
                book.save().unwrap();
            }
            fs::write(home.join("made/.DS_Store"), "ordinary").unwrap();
            let start = |trust: bool| {
                call(
                    &c,
                    1,
                    json!({"op":"start","id":j["id"],"agent":"reforking","trust":trust,"text":"go"}),
                )
            };
            if instructions {
                fs::write(home.join("made/GEMINI.md"), "instructions").unwrap();
                assert_eq!(start(false)["kind"], "trustRequired");
                assert!(!home.join("made/launched").exists());
            }
            let done = start(instructions);
            assert_eq!(done["state"], "started", "{done}");
            let row = c
                .sessions_held()
                .into_iter()
                .find(|row| row.token == done["token"])
                .unwrap();
            crate::integrated::stop_for_takeover(&c.integrated, row.run.as_deref().unwrap())
                .unwrap();
        }
    }

    #[test]
    fn opened_project_survives_restart() {
        let (home, _, job) = made();
        assert!(host(&home)
            .phone_folders()
            .unwrap()
            .contains(&PathBuf::from(job["project"].as_str().unwrap())));
    }
    #[test]
    fn job_begins_at_unix_milliseconds() {
        let (_, _, job) = made();
        assert!(job["at"].as_u64().unwrap_or_default() > 1_000_000_000_000);
    }
    #[test]
    fn rejects_overlong_names() {
        let (_h, c, _) = made();
        assert_eq!(
            call(
                &c,
                1,
                json!({"op":"target","path":c.home(),"name":"x".repeat(256)})
            )["kind"],
            "invalidName"
        );
    }
    #[test]
    fn list_does_not_wait_for_a_writer() {
        let (_h, c, _) = made();
        let held = Book::open(&c).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let run = std::thread::spawn(move || tx.send(list(&c)).unwrap());
        let reply = rx.recv_timeout(std::time::Duration::from_secs(3));
        drop(held);
        run.join().unwrap();
        assert_eq!(reply.unwrap()["projectJobs"].as_array().unwrap().len(), 1);
    }
    #[test]
    fn list_preserves_unknown_records_and_survives_an_unreadable_book() {
        let (_h, c, _) = made();
        let path = Book::open(&c).unwrap().path.clone();
        let mut data: Vec<Value> = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let future = json!({"state":"future","other":42});
        data.push(future.clone());
        fs::write(&path, json!(data).to_string()).unwrap();
        assert_eq!(list(&c)["projectJobs"].as_array().unwrap().len(), 1);
        Book::open(&c).unwrap().save().unwrap();
        assert!(
            serde_json::from_slice::<Vec<Value>>(&fs::read(&path).unwrap())
                .unwrap()
                .contains(&future)
        );
        fs::write(path, "{").unwrap();
        assert!(list(&c).get("projectJobs").is_none());
    }
    #[test]
    fn removed_jobs_do_not_use_the_allowance() {
        let (_h, c, _) = made();
        let mut b = Book::open(&c).unwrap();
        b.jobs[0].state = State::Removed;
        let row = json!(b.jobs[0]);
        b.jobs = (0..LIMIT)
            .map(|_| serde_json::from_value(row.clone()).unwrap())
            .collect();
        b.save().unwrap();
        drop(b);
        assert_eq!(
            call(
                &c,
                1,
                json!({"op":"make","path":c.home(),"name":"more","id":uuid::Uuid::new_v4().to_string()})
            )["state"],
            "ready"
        );
    }
    #[test]
    fn failed_start_accepts_an_edited_message() {
        let (_h, c, j) = made();
        let mut b = Book::open(&c).unwrap();
        let job = &mut b.jobs[0];
        job.url = Some("git@forge.test:x".into());
        job.agent = Some("missing".into());
        job.text = Some("old".into());
        job.agents = json!([{"value":"missing"}]);
        job.fail("startFailed");
        b.save().unwrap();
        drop(b);
        let reply = call(
            &c,
            1,
            json!({"op":"start","id":j["id"],"trust":true,"text":"edited","agent":"missing"}),
        );
        assert_eq!(reply["text"], "edited");
    }
    #[test]
    fn sent_jobs_forget_the_message() {
        let (_h, c, _) = made();
        let mut b = Book::open(&c).unwrap();
        let job = &mut b.jobs[0];
        job.text = Some("private message here".into());
        job.sent(json!({"token":"done"}));
        assert!(!json!(job).to_string().contains("private message here"));
    }
    #[test]
    fn key_without_offer_is_not_changed() {
        let (_h, c, _) = made();
        assert_eq!(
            call(
                &c,
                1,
                json!({"op":"trustKey","path":c.home(),"url":"git@forge.test:x","host":"forge.test","port":22,"fingerprint":"unknown"})
            )["kind"],
            "refused"
        );
    }
    #[test]
    fn closing_access_discards_waiting_messages() {
        let (_h, c, _) = made();
        let mut b = Book::open(&c).unwrap();
        b.jobs[0].text = Some("secret".into());
        b.jobs[0].state = State::Starting;
        b.save().unwrap();
        drop(b);
        c.phone_host_closed();
        assert!(Book::open(&c).unwrap().jobs[0].text.is_none());
    }
    #[test]
    fn shutdown_interrupts_a_clone() {
        let (_h, c, j) = made();
        let lease = tempfile::NamedTempFile::new_in(c.home().unwrap()).unwrap();
        lease.as_file().try_lock().unwrap();
        let mut b = Book::open(&c).unwrap();
        let job = &mut b.jobs[0];
        job.lease = Some(lease.path().into());
        job.state = State::Cloning;
        job.worker = Some("w".into());
        let sink = Progress {
            core: c.clone(),
            device: job.device.clone(),
            id: job.id.clone(),
            _lease: lease,
        };
        b.save().unwrap();
        drop(b);
        c.stop_clones();
        sink.emit("clone_progress", json!({"state":"cancelled","id":"w"}));
        assert_eq!(list(&c)["projectJobs"][0]["kind"], "interrupted", "{j}");
    }
    #[test]
    fn three_clones_per_phone() {
        let (_h, c, _) = made();
        let lease = tempfile::NamedTempFile::new_in(c.home().unwrap()).unwrap();
        lease.as_file().try_lock().unwrap();
        let mut b = Book::open(&c).unwrap();
        b.jobs[0].state = State::Cloning;
        b.jobs[0].lease = Some(lease.path().into());
        let row = json!(b.jobs[0]);
        for _ in 0..2 {
            b.jobs.push(serde_json::from_value(row.clone()).unwrap());
        }
        b.save().unwrap();
        drop(b);
        assert_eq!(
            call(
                &c,
                1,
                json!({"op":"clone","path":c.home(),"name":"made","url":"git@forge.test:x","id":uuid::Uuid::new_v4().to_string()})
            )["kind"],
            "tooMany"
        );
    }
}

#[cfg(all(test, unix))]
#[test]
fn key_acceptance_replays_and_reports_network_failure() {
    use base64::{
        engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
        Engine,
    };
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    let home = crate::scratch::Scratch::new("phone-key");
    let core = tests::host(&home);
    let path = core.home().unwrap();
    core.clones
        .test_env
        .set(std::collections::HashMap::from([(
            "PATH".into(),
            format!("{}:/bin:/usr/bin", path.display()),
        )]))
        .unwrap();
    let mut blob = b"\0\0\0\x0bssh-ed25519\0\0\0\x20".to_vec();
    blob.extend([7; 32]);
    let fp = format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&blob)));
    fs::write(
        home.join("line"),
        format!("forge.test ssh-ed25519 {}\n", STANDARD.encode(blob)),
    )
    .unwrap();
    fs::write(home.join("fp"), &fp).unwrap();
    fs::create_dir(home.join(".ssh")).unwrap();
    for (name, body) in [
        (
            "git",
            r#"case "$*" in
*--get-url*) for last do :; done; echo "$last";exit 0;;
*"config --get"*) exit 1;;
esac
if test -f "$HOME/offline"; then echo 'connection refused' >&2; exit 1;fi
echo "debug1: Server host key: ssh-ed25519 $(cat "$HOME/fp")" >&2
echo 'No ED25519 host key is known for forge.test and you have requested strict checking.' >&2
exit 1"#,
        ),
        (
            "ssh",
            r#"case "$*" in *-G*) echo 'hostname forge.test'; echo 'userknownhostsfile ~/.ssh/known_hosts';exit 0;;esac
for arg do
case "$arg" in UserKnownHostsFile=*) cat "$HOME/line" > "$(printf '%s' "$arg" | cut -d '"' -f 2)";; esac
done"#,
        ),
        ("ssh-keygen", r#"cat "$HOME/.ssh/known_hosts""#),
    ] {
        let file = home.join(name);
        fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let url = "git@forge.test:team/demo";
    let check = || tests::call(&core, 1, json!({"op":"check","path":path,"address":url}));
    let trust = || {
        tests::call(
            &core,
            1,
            json!({"op":"trustKey","path":path,"url":url,"host":"forge.test","port":22,"fingerprint":fp}),
        )
    };
    assert_eq!(check()["state"], "unknownKey");
    fs::write(home.join("offline"), "").unwrap();
    let failure = trust();
    fs::remove_file(home.join("offline")).unwrap();
    check();
    assert_eq!(trust()["state"], "trusted");
    assert_eq!(trust()["state"], "trusted");
    assert_eq!(failure["kind"], "unreachable");
}
