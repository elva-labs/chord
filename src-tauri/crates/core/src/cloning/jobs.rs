use super::{
    check::diagnostic,
    run::{self, Failure},
    Machine,
};
use crate::{
    carry::{Directory, RelativePath},
    Sink,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

pub struct Plan {
    pub path: PathBuf,
    pub name: String,
    pub url: String,
    pub remote: String,
    pub subpath: Option<RelativePath>,
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum State {
    Running,
    Cancelling,
    Cancelled,
    Failed,
    Complete,
}

#[derive(Serialize)]
struct Job {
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
#[derive(Default)]
pub(crate) struct Jobs(Mutex<Vec<Shared>>);
impl Jobs {
    pub fn active(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|j| j.lock().unwrap().active())
    }
    pub fn list(&self) -> Value {
        Value::Array(self.0.lock().unwrap().iter().map(|j| json!(**j)).collect())
    }
    pub fn cancel(&self, id: &str) -> Result<Value, String> {
        for entry in self.0.lock().unwrap().iter() {
            let mut j = entry.lock().unwrap();
            if j.id == id {
                if j.active() {
                    j.state = State::Cancelling;
                }
                return Ok(json!(*j));
            }
        }
        Err("Unknown clone".into())
    }
    pub(super) fn start(
        &self,
        machine: Machine,
        sink: Arc<dyn Sink>,
        plan: Plan,
    ) -> Result<Value, String> {
        let path = plan.path.join(&plan.name);
        let job = Arc::new(Mutex::new(Job {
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
        let mut jobs = self.0.lock().unwrap();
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
        std::thread::Builder::new()
            .spawn(move || {
                let result = plan.execute(machine, &worker, &sink);
                let final_job = {
                    let mut j = worker.lock().unwrap();
                    if j.state == State::Cancelling {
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
    fn execute(self, machine: Machine, job: &Shared, sink: &Arc<dyn Sink>) -> Result<(), String> {
        let parent = Directory::root(&self.path).map_err(message)?;
        let stage = tempfile::Builder::new()
            .prefix(".chord-cloning-")
            .tempdir_in(&self.path)
            .map_err(message)?;
        let source = Directory::root(stage.path()).map_err(message)?;
        let identity = same_file::Handle::from_path(stage.path()).map_err(message)?;
        let path = stage.keep();
        // The parent and staging directories stay open through the exclusive
        // rename. Cleanup checks the staging identity even after a failure.
        let result = (|| {
            machine.resolved(&path, &self.url).map_err(failure)?;
            let mut cmd = machine.git(&path).map_err(failure)?;
            cmd.args([
                "clone",
                "--progress",
                "--no-recurse-submodules",
                "--template=",
                "--",
                &self.url,
                "checkout",
            ]);
            run::run(cmd, Duration::from_secs(86400), |percent| {
                let mut j = job.lock().unwrap();
                if j.state != State::Running {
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
            if j.state == State::Running {
                parent
                    .rename_new(&source, "checkout", &self.name)
                    .map_err(message)?;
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
