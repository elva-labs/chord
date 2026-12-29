use super::{
    check::diagnostic,
    run::{self, Failure},
    Machine,
};
use crate::{
    carry::{Directory, RelativePath},
    Sink,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

pub struct Plan {
    pub path: PathBuf,
    pub name: String,
    pub url: String,
    pub remote: String,
    pub subpath: Option<RelativePath>,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum State {
    Running,
    Cancelling,
    Cancelled,
    Failed,
    Complete,
}

#[derive(Deserialize, Serialize)]
struct Job {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    phone: bool,
    #[serde(skip)]
    installing: bool,
    id: String,
    path: PathBuf,
    project: PathBuf,
    remote: String,
    percent: u8,
    state: State,
    message: Option<String>,
}

impl Job {
    fn active(&self) -> bool {
        matches!(self.state, State::Running | State::Cancelling)
    }
}

type Shared = Arc<Mutex<Job>>;
pub(crate) struct Jobs {
    #[cfg(all(test, unix))]
    pub test_env: OnceLock<std::collections::HashMap<String, String>>,
    deadline: Arc<OnceLock<Instant>>,
    entries: Mutex<Vec<Shared>>,
    workers: Mutex<Option<Vec<std::thread::JoinHandle<()>>>>,
}

impl crate::Core {
    pub fn cloning(&self) -> bool {
        self.clones.active()
    }
    pub fn wait_clones(&self) {
        self.clones.wait()
    }
    pub fn stop_clones(&self) {
        self.clones.stop()
    }
}

impl Default for Jobs {
    fn default() -> Self {
        Self {
            #[cfg(all(test, unix))]
            test_env: OnceLock::new(),
            deadline: Arc::default(),
            entries: Mutex::default(),
            workers: Mutex::new(Some(Vec::new())),
        }
    }
}

fn records(home: &std::path::Path) -> PathBuf {
    home.join(".chord").join("clones")
}

impl Jobs {
    // A live core holds an exclusive lock until its staging folder is gone.
    // After a crash the path alone is insufficient proof for removal.
    pub fn recover(home: Option<&std::path::Path>) -> Self {
        let jobs = Self::default();
        let Some(files) = home.and_then(|h| records(h).read_dir().ok()) else {
            return jobs;
        };
        for entry in files.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_file())
                || !entry.file_name().to_string_lossy().starts_with("running-")
            {
                continue;
            }
            let Ok(file) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(entry.path())
            else {
                continue;
            };
            if file.try_lock().is_err() {
                continue;
            }
            let Ok((mut job, stage)) = serde_json::from_reader::<_, (Job, PathBuf)>(&file) else {
                let _ = std::fs::remove_file(entry.path());
                continue;
            };
            job.state = State::Failed;
            job.message = Some(format!(
                "Clone interrupted. Check the staging folder at {}",
                stage.display()
            ));
            jobs.entries.lock().unwrap().push(Arc::new(Mutex::new(job)));
            let _ = std::fs::remove_file(entry.path());
        }
        jobs
    }

    /// Ends the workers where none is busy; whether it did. Only the Unix
    /// daemon retires.
    #[cfg(unix)]
    pub fn retire(&self) -> bool {
        let mut workers = self.workers.lock().unwrap();
        if workers.iter().flatten().any(|w| !w.is_finished()) {
            return false;
        }
        *workers = None;
        true
    }

    pub(super) fn stop(&self) {
        self.deadline
            .get_or_init(|| Instant::now() + Duration::from_secs(15));
    }

    pub(super) fn wait(&self) {
        let Some(deadline) = self.deadline.get() else {
            return;
        };
        while self.active() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(20)));
        }
    }

    pub fn active(&self) -> bool {
        !self
            .workers
            .try_lock()
            .is_ok_and(|workers| workers.iter().flatten().all(|w| w.is_finished()))
    }
    pub(crate) fn stopping(&self) -> bool {
        self.deadline.get().is_some()
    }
    pub(crate) fn percent(&self, id: &str) -> u8 {
        self.entries
            .lock()
            .unwrap()
            .iter()
            .find_map(|j| {
                let j = j.lock().unwrap();
                (j.id == id).then_some(j.percent)
            })
            .unwrap_or_default()
    }
    pub fn list(&self) -> Value {
        Value::Array(
            self.entries
                .lock()
                .unwrap()
                .iter()
                .filter(|j| !j.lock().unwrap().phone)
                .map(|j| json!(**j))
                .collect(),
        )
    }
    pub fn cancel(&self, id: &str) -> Result<Value, String> {
        for entry in self.entries.lock().unwrap().iter() {
            let mut j = entry.lock().unwrap();
            if j.id == id {
                if j.active() && !j.installing {
                    j.state = State::Cancelling;
                }
                return Ok(json!(*j));
            }
        }
        Err("Unknown clone".into())
    }
    #[cfg(all(test, unix))]
    pub(super) fn start(
        &self,
        machine: Machine,
        sink: Arc<dyn Sink>,
        plan: Plan,
    ) -> Result<Value, String> {
        self.start_for(machine, sink, plan, false)
    }
    pub(super) fn start_for(
        &self,
        machine: Machine,
        sink: Arc<dyn Sink>,
        plan: Plan,
        phone: bool,
    ) -> Result<Value, String> {
        let mut guard = self.workers.lock().unwrap();
        let deadline = self.deadline.clone();
        if deadline.get().is_some() {
            return Err("Core is exiting".into());
        }
        let workers = guard.as_mut().ok_or("Core is exiting")?;
        workers.retain(|w| !w.is_finished());
        let path = plan.path.join(&plan.name);
        let job = Arc::new(Mutex::new(Job {
            phone,
            installing: false,
            id: uuid::Uuid::new_v4().to_string(),
            project: plan
                .subpath
                .as_ref()
                .map_or_else(|| path.clone(), |p| p.join_under(&path)),
            path,
            remote: plan.remote.clone(),
            percent: 0,
            state: State::Running,
            message: None,
        }));
        let mut jobs = self.entries.lock().unwrap();
        if jobs.iter().any(|j| {
            let j = j.lock().unwrap();
            j.active() && j.path == job.lock().unwrap().path
        }) {
            return Err("Already cloning there".into());
        }
        while jobs.len() >= 64 {
            let Some(i) = jobs.iter().position(|j| !j.lock().unwrap().active()) else {
                break;
            };
            jobs.remove(i);
        }
        let answer = json!(*job);
        let worker = job.clone();
        let thread = std::thread::Builder::new()
            .spawn(move || {
                let result = plan.execute(machine, &worker, &sink, &deadline);
                let final_job = {
                    let mut j = worker.lock().unwrap();
                    if j.state == State::Cancelling || (j.active() && deadline.get().is_some()) {
                        j.state = State::Cancelled
                    } else if let Err(e) = result {
                        j.message = Some(e);
                        j.state = State::Failed
                    }
                    json!(*j)
                };
                sink.emit("clone_progress", final_job);
            })
            .map_err(|e| e.to_string())?;
        workers.push(thread);
        jobs.push(job);
        Ok(answer)
    }
}

fn message(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn failure(e: Failure) -> String {
    match e {
        Failure::Missing => "Git is not installed".into(),
        Failure::Timeout => "Clone stopped".into(),
        Failure::Refused(raw) => diagnostic(&raw),
    }
}

impl Plan {
    fn execute(
        self,
        machine: Machine,
        job: &Shared,
        sink: &Arc<dyn Sink>,
        deadline: &OnceLock<Instant>,
    ) -> Result<(), String> {
        let parent = Directory::root(&self.path).map_err(message)?;
        let stage = tempfile::Builder::new()
            .prefix(".chord-cloning-")
            .tempdir_in(&self.path)
            .map_err(message)?;
        let source = Directory::root(stage.path()).map_err(message)?;
        let identity = same_file::Handle::from_path(stage.path()).map_err(message)?;
        let dir = records(&machine.home);
        std::fs::create_dir_all(&dir).map_err(message)?;
        let record = tempfile::Builder::new()
            .prefix("running-")
            .tempfile_in(dir)
            .map_err(message)?;
        record.as_file().try_lock().map_err(message)?;
        let snapshot = json!(*job.lock().unwrap());
        serde_json::to_writer(record.as_file(), &(snapshot, stage.path())).map_err(message)?;
        record.as_file().sync_all().map_err(message)?;
        let path = stage.keep();
        // The parent and staging directories stay open through the exclusive
        // rename. Cleanup checks the staging identity even after a failure.
        let result = (|| {
            super::repository_context(&path).map_err(message)?;
            let endpoint = machine.resolved(&path, &self.url).map_err(failure)?;
            let mut cmd = machine.git(&path, &endpoint).map_err(failure)?;
            cmd.args([
                "clone",
                "--progress",
                "--no-recurse-submodules",
                "--",
                &self.url,
                "checkout",
            ]);
            run::run(cmd, Duration::from_secs(86400), |percent| {
                let mut j = job.lock().unwrap();
                if j.state != State::Running || deadline.get().is_some() {
                    return false;
                }
                if let Some(p) = percent.filter(|p| *p > j.percent) {
                    j.percent = p;
                    let update = json!(*j);
                    drop(j);
                    sink.emit("clone_progress", update);
                }
                true
            })
            .map_err(failure)?;
            let checkout = source.child("checkout").map_err(message)?;
            if let Some(subpath) = self.subpath {
                let mut dir = checkout;
                for name in subpath.as_str().split('/') {
                    dir = dir.child(name).map_err(message)?;
                }
            } else {
                drop(checkout)
            }
            let mut j = job.lock().unwrap();
            if j.state == State::Running && deadline.get().is_none() {
                // Cancellation ends when installation begins. Progress
                // and other jobs stay readable during the filesystem call.
                j.installing = true;
                drop(j);
                parent
                    .install_project(&source, &self.name)
                    .map_err(message)?;
                let mut j = job.lock().unwrap();
                j.percent = 100;
                j.state = State::Complete;
            }
            Ok(())
        })();
        drop(source);
        if path.symlink_metadata().is_ok_and(|m| m.is_dir())
            && same_file::Handle::from_path(&path).is_ok_and(|h| h == identity)
        {
            drop(identity);
            if let Err(error) = std::fs::remove_dir_all(path) {
                let mut j = job.lock().unwrap();
                if j.state == State::Complete || j.state == State::Cancelling {
                    j.message = Some(format!("Could not remove the staging folder: {error}"));
                } else {
                    return Err(message(error));
                }
            }
        }
        result
    }
}

#[test]
fn recovery_skips_locked_records_and_reports_interrupted_work() {
    let home = tempfile::tempdir().unwrap();
    let dir = records(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::File::create(dir.join("running-test")).unwrap();
    file.try_lock().unwrap();
    let job = Job {
        phone: false,
        installing: false,
        id: "one".into(),
        path: "demo".into(),
        project: "demo".into(),
        remote: "forge.test/demo".into(),
        percent: 0,
        state: State::Running,
        message: None,
    };
    serde_json::to_writer(&file, &(job, "scratch-stage")).unwrap();
    let recover = || Jobs::recover(Some(home.path())).list();
    assert_eq!(recover(), json!([]));
    // A concurrent spawn can retain a copy of the locked descriptor.
    let _inherited = file.try_clone().unwrap();
    file.unlock().unwrap();
    drop(file);
    let list = recover();
    assert_eq!(list[0]["state"], "failed");
    assert!(list[0]["message"]
        .as_str()
        .unwrap()
        .contains("scratch-stage"));
}

#[test]
fn second_round_bad_record() {
    let t = tempfile::tempdir().unwrap();
    let dir = records(t.path());
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("running-malformed");
    std::fs::write(&path, "{").unwrap();
    Jobs::recover(Some(t.path()));
    assert!(!path.exists());
}

#[test]
fn second_round_exit_signals_before_waiting() {
    let jobs = Arc::new(Jobs::default());
    let (release, hold) = std::sync::mpsc::channel();
    jobs.workers
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .push(std::thread::spawn(move || {
            let _ = hold.recv();
        }));
    let other = jobs.clone();
    let (done, receive) = std::sync::mpsc::channel();
    let caller = std::thread::spawn(move || {
        other.stop();
        let _ = done.send(());
    });
    let result = receive.recv_timeout(Duration::from_secs(5));
    release.send(()).unwrap();
    caller.join().unwrap();
    assert!(result.is_ok());
}

#[test]
fn exit_does_not_restart_the_deadline_or_block_on_workers() {
    let jobs = Jobs::default();
    let expired = Instant::now();
    jobs.deadline.set(expired).unwrap();
    let _held = jobs.workers.lock().unwrap();
    jobs.stop();
    jobs.wait();
    assert_eq!(jobs.deadline.get(), Some(&expired));
}
