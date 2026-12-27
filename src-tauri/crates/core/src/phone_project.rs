//! A project request names a listed parent and one child. Only its receipt
//! can authorize trust, and only for the directory installed by that job.
use super::{device, Core, Receipts, Request, LIFETIME, LIMIT};
use crate::{cloning, project, session_store, Sink};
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

fn child(path: &str, name: &str) -> Option<PathBuf> {
    project::folder_name(name).ok()?;
    if name.trim() != name || name.starts_with('.') || name.contains(':') {
        return None;
    }
    Some(Path::new(path).join(name))
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Identity {
    created: Option<std::time::SystemTime>,
    file: (u64, u64),
}

fn identity(path: &Path) -> Option<Identity> {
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
    folder: Option<Identity>,
    state: State,
    kind: Option<String>,
    agent: Option<String>,
    text: Option<String>,
    start: String,
    token: Option<String>,
    agents: Value,
    signed_out: bool,
}

impl Job {
    fn project(&self) -> PathBuf {
        Path::new(&self.path).join(&self.name)
    }
    pub(super) fn matches_folder(&self, project: &Path) -> bool {
        self.folder.is_some()
            && self.project().as_os_str() == project.as_os_str()
            && identity(project) == self.folder
            && (self.url.is_some()
                || project
                    .read_dir()
                    .is_ok_and(|mut entries| entries.next().is_none()))
    }

    fn view(&self, core: &Core) -> Value {
        let percent = if self.state == State::Cloning {
            core.clones
                .list()
                .as_array()
                .and_then(|list| {
                    list.iter()
                        .find(|j| j["id"].as_str() == self.worker.as_deref())
                })
                .and_then(|j| j["percent"].as_u64())
                .unwrap_or_default()
        } else if self.folder.is_some() {
            100
        } else {
            0
        };
        json!({"id":self.id,"path":self.path,"name":self.name,"project":self.project(),
            "url":self.url,"state":self.state,"percent":percent,"agent":self.agent,
            "text":self.text,"token":self.token,"kind":self.kind,"agents":self.agents,"signedOut":self.signed_out})
    }
    fn fail(&mut self, kind: &str) {
        self.state = State::Failed;
        self.kind = Some(kind.into());
    }
    fn installed(&mut self) {
        self.folder = identity(&self.project());
        if self.folder.is_some() {
            self.state = State::Ready;
        } else {
            self.fail("invalidPlace");
        }
    }
    fn recover(&mut self, home: &Path) -> Result<(), String> {
        match self.state {
            State::Cloning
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
                let receipts = Receipts::open(home, super::super::now_secs())?;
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
        self.state = State::Started;
    }
}

// Hold the same cross-process lock through reservation, installation or
// launch, and the final acknowledgement. A clone releases it while Git runs.
struct Book {
    _lock: File,
    path: PathBuf,
    jobs: Vec<Job>,
}

impl Book {
    fn open(core: &Core) -> Result<Self, String> {
        let home = core.home().ok_or("Missing home")?;
        let path = session_store::store_path(home).with_file_name("phone-projects.json");
        let lock = session_store::lock_resolved(&path)?;
        let mut jobs: Vec<Job> = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.to_string()),
        };
        let now = super::super::now_secs();
        jobs.retain(|j| now.saturating_sub(j.at) < LIFETIME);
        let mut recovered = false;
        for job in &mut jobs {
            let state = job.state;
            job.recover(home)?;
            recovered |= state != job.state;
        }
        let book = Self {
            _lock: lock,
            path,
            jobs,
        };
        if recovered {
            book.save()?;
        }
        Ok(book)
    }

    fn save(&self) -> Result<(), String> {
        session_store::write_atomic_resolved(
            &self.path,
            &serde_json::to_string(&self.jobs).map_err(|e| e.to_string())?,
        )
    }

    fn find(&self, owner: &str, id: &str) -> Option<usize> {
        self.jobs
            .iter()
            .position(|j| j.device == owner && j.id == id && j.state != State::Removed)
    }

    fn finish(&mut self, core: &Core, i: usize) -> Result<Value, String> {
        let job = &mut self.jobs[i];
        if job.state == State::Ready && job.agent.is_some() {
            job.state = State::Starting;
            self.save()?;
            let job = &mut self.jobs[i];
            let project = job.project();
            if !job.matches_folder(&project) {
                job.fail("invalidPlace");
            } else {
                let request = Request {
                    id: job.start.clone(),
                    project: project.to_string_lossy().into_owned(),
                    agent: job.agent.clone().unwrap(),
                    text: job.text.clone().unwrap(),
                };
                match core.launch_phone(job.device.clone(), request, Some(job)) {
                    Ok(answer) => job.sent(answer),
                    Err(_) => job.fail("startFailed"),
                }
            }
        }
        self.save()?;
        core.jobs_changed();
        Ok(self.jobs[i].view(core))
    }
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
        if let Ok(mut book) = Book::open(&self.core) {
            if let Some(i) = book.find(&self.device, &self.id) {
                let job = &mut book.jobs[i];
                if job.state != State::Cloning || job.worker.as_deref() != update["id"].as_str() {
                    return;
                }
                match update["state"].as_str() {
                    Some("complete") => job.installed(),
                    Some("cancelled") => job.state = State::Cancelled,
                    _ => job.fail("cloneFailed"),
                }
                let _ = book.finish(&self.core, i);
            }
        }
    }
}

impl Core {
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
        let book = Book::open(self)?;
        Ok(Value::Array(
            book.jobs
                .iter()
                .filter(|j| {
                    j.device == owner && !matches!(j.state, State::Started | State::Removed)
                })
                .map(|j| j.view(self))
                .collect(),
        ))
    }

    fn places(&self) -> Result<(Vec<PathBuf>, Vec<Value>), String> {
        let home =
            dunce::canonicalize(self.home().ok_or("Missing home")?).map_err(|e| e.to_string())?;
        let mut folders = self.phone_folders()?;
        let mut recent = std::collections::HashMap::new();
        for row in self.sessions_held() {
            let time = row.last_turn.or(row.started).unwrap_or_default();
            let latest = recent.entry(PathBuf::from(row.project)).or_insert(0);
            *latest = time.max(*latest);
        }
        folders.sort_by_key(|p| std::cmp::Reverse(recent.get(p).copied().unwrap_or_default()));
        let mut places: Vec<Value> = Vec::new();
        for folder in &folders {
            let Some(parent) = folder.parent() else {
                continue;
            };
            if identity(parent).is_none() || !folder.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                continue;
            }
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
        if !places.iter().any(|p| p["home"] == true) {
            places.push(json!({"path":home,"label":"~","count":0,"home":true}));
        }
        Ok((folders, places))
    }

    fn target(&self, path: &str, name: &str) -> Result<Value, String> {
        let Some(dest) = child(path, name) else {
            return Ok(error("invalidName"));
        };
        let (folders, places) = self.places()?;
        if !places.iter().any(|p| p["path"] == path) {
            return Ok(error("invalidPlace"));
        }
        Ok(match dest.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({"state":"free"}),
            Ok(m)
                if m.is_dir()
                    && folders.iter().any(|p| p.as_os_str() == dest.as_os_str())
                    && identity(&dest).is_some() =>
            {
                json!({"state":"project","project":dest})
            }
            _ => error("taken"),
        })
    }

    pub(crate) fn phone_project(&self, params: Value) -> Result<Value, String> {
        let owner = device()?;
        let call: Call =
            serde_json::from_value(params).map_err(|_| "Invalid phone project request")?;
        Ok(self
            .project_call(owner, call)
            .unwrap_or_else(|_| error("failed")))
    }

    fn project_call(&self, owner: String, call: Call) -> Result<Value, String> {
        match call {
            Call::Choices => {
                let (folders, places) = self.places()?;
                let repositories: Vec<_> = folders
                    .iter()
                    .filter_map(|path| {
                        let id = project::identify(path).ok()?;
                        let remote = id.remote();
                        let a = cloning::address::known(remote).ok()?;
                        let url = if remote.contains('@') { a.ssh } else { a.https };
                        let name = path.file_name()?.to_str()?;
                        address(&url, true)
                            .then(|| json!({"name":name,"remote":remote,"address":url}))
                    })
                    .collect();
                Ok(json!({"places":places,"repositories":repositories,"jobs":self.phone_jobs()?}))
            }
            Call::Target { path, name } => self.target(&path, &name),
            Call::Check { path, address: raw } => {
                if !address(&raw, false) {
                    return Ok(error("invalidAddress"));
                }
                if !self.places()?.1.iter().any(|p| p["path"] == path) {
                    return Ok(error("invalidPlace"));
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
                if !self.places()?.1.iter().any(|p| p["path"] == path) {
                    return Ok(error("invalidPlace"));
                }
                if cloning::ssh::published(
                    host.trim_end_matches('.').to_ascii_lowercase().as_str(),
                    &fingerprint,
                ) == Some(false)
                {
                    return Ok(error("wrongKey"));
                }
                let input = json!({"op":"trust","path":path,"url":url,"host":host,"port":port,"fingerprint":fingerprint});
                Ok(
                    match cloning::with_sink(self, input, self.sink.clone(), Some(&owner)) {
                        Ok(_) => json!({"state":"trusted"}),
                        Err(_) => error("changedKey"),
                    },
                )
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
                let Some(i) = book.find(&owner, id) else {
                    return Ok(error("unknownJob"));
                };
                let job = &mut book.jobs[i];
                match call {
                    Call::Start {
                        agent, text, trust, ..
                    } => {
                        if job.url.is_some() && !trust {
                            return Ok(error("trustRequired"));
                        }
                        if job.agent.is_some() {
                            return Ok(
                                if job.agent.as_ref() == Some(&agent)
                                    && job.text.as_ref() == Some(&text)
                                {
                                    job.view(self)
                                } else {
                                    error("conflict")
                                },
                            );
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
        let mut book = Book::open(self)?;
        if let Some(j) = book.jobs.iter().find(|j| j.id == id) {
            if j.device != owner {
                return Ok(error("unknownJob"));
            }
            return Ok(
                if j.path == path && j.name == name && j.url == url && j.state != State::Removed {
                    j.view(self)
                } else {
                    error("conflict")
                },
            );
        }
        if book.jobs.len() >= LIMIT {
            return Ok(error("failed"));
        }
        if url.as_ref().is_some_and(|s| !address(s, true)) {
            return Ok(error("invalidAddress"));
        }
        let target = self.target(&path, &name)?;
        if target["state"] != "free" {
            return Ok(if target["state"] == "project" {
                error("taken")
            } else {
                target
            });
        }
        let parent = identity(Path::new(&path)).ok_or("Missing parent")?;
        let offered = self
            .project_choices(vec![Path::new(&path).join(&name)])?
            .remove(0);
        let i = book.jobs.len();
        book.jobs.push(Job {
            device: owner.clone(),
            id: id.clone(),
            at: super::super::now_secs(),
            path: path.clone(),
            name: name.clone(),
            url: url.clone(),
            worker: None,
            lease: None,
            folder: None,
            state: State::Making,
            kind: None,
            agent: None,
            text: None,
            start: uuid::Uuid::new_v4().to_string(),
            token: None,
            agents: offered["agents"].clone(),
            signed_out: offered["signedOut"] == true,
        });
        book.save()?;
        let job = &mut book.jobs[i];
        if identity(Path::new(&path)) != Some(parent) {
            job.fail("invalidPlace");
        } else if let Some(url) = url {
            let core = self
                .phone_starts
                .host
                .get()
                .and_then(|w| w.upgrade())
                .ok_or("Missing host")?;
            let lease = tempfile::NamedTempFile::new_in(book.path.parent().unwrap())
                .map_err(|e| e.to_string())?;
            lease.as_file().try_lock().map_err(|e| e.to_string())?;
            job.lease = Some(lease.path().to_owned());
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
        } else {
            match self.create_project(&path, &name) {
                Ok(result) if !result.taken => job.installed(),
                Ok(_) => job.fail("taken"),
                Err(_) => job.fail("failed"),
            }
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

    fn host(home: &Path) -> Arc<Core> {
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
        for (host, kind) in [("github.com", "wrongKey"), ("forge.test", "changedKey")] {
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
        for action in ["finish", "fail", "cancel"] {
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
                core.stop_clones();
                core.wait_clones();
            } else {
                writeln!(writer, "{action}").unwrap();
            }
            while job()["state"] == "cloning" {
                wait();
            }
            let done = job();
            assert_eq!(done["text"], "First");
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
                    if action == "fail" {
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
