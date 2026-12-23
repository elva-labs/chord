//! Claude returns a new task's id with the result. Keep the requested
//! change until that result arrives, separately for each run.
use crate::integrated::{Event, PlanStep, StepStatus};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

#[derive(Default)]
pub(crate) struct Lists {
    pending: HashMap<String, Change>,
    runs: HashMap<Option<String>, Vec<(String, PlanStep)>>,
}

struct Change {
    parent: Option<String>,
    id: Option<String>,
    subject: Option<String>,
    status: Option<String>,
}

fn status(value: &str) -> StepStatus {
    match value {
        "completed" => StepStatus::Done,
        "in_progress" => StepStatus::Active,
        _ => StepStatus::Pending,
    }
}

impl Lists {
    /// The session's task files survive resuming and compacting. Reading
    /// them seeds later updates without announcing work on an idle list.
    pub fn resume(&mut self, config: &Path, session: &str) {
        if session.is_empty()
            || !session
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return;
        }
        let Ok(files) = std::fs::read_dir(config.join("tasks").join(session)) else {
            return;
        };
        let mut tasks: Vec<_> = files
            .flatten()
            .filter_map(|file| {
                let path = file.path();
                if path.extension()?.to_str()? != "json" || !file.file_type().ok()?.is_file() {
                    return None;
                }
                let task: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
                Some((
                    task["id"].as_str()?.to_owned(),
                    PlanStep {
                        text: task["subject"].as_str()?.to_owned(),
                        status: status(task["status"].as_str()?),
                    },
                ))
            })
            .collect();
        tasks.sort_by_key(|(id, _)| id.parse::<u64>().unwrap_or(u64::MAX));
        self.runs.insert(None, tasks);
    }

    pub fn input(&mut self, parent: Option<&str>, call: &str, name: &str, input: &Value) {
        let id = match name {
            "TaskCreate" => None,
            "TaskUpdate" => {
                let Some(id) = input["taskId"].as_str() else {
                    return;
                };
                Some(id.to_owned())
            }
            _ => return,
        };
        self.pending.insert(
            call.to_owned(),
            Change {
                parent: parent.map(str::to_owned),
                id,
                subject: input["subject"].as_str().map(str::to_owned),
                status: input["status"].as_str().map(str::to_owned),
            },
        );
    }

    pub fn result(&mut self, call: &str, result: &Value, failed: bool) -> Option<Event> {
        let change = self.pending.remove(call)?;
        if failed || result["success"] == false {
            return None;
        }
        let tasks = self.runs.entry(change.parent.clone()).or_default();
        if let Some(id) = change.id {
            let at = tasks.iter().position(|(key, _)| *key == id)?;
            if change.status.as_deref() == Some("deleted") {
                tasks.remove(at);
            } else {
                let step = &mut tasks[at].1;
                let before = step.clone();
                if let Some(subject) = change.subject {
                    step.text = subject;
                }
                if let Some(value) = change.status {
                    step.status = status(&value);
                }
                if *step == before {
                    return None;
                }
            }
        } else {
            let task = &result["task"];
            let id = task["id"].as_str()?;
            if tasks.iter().any(|(key, _)| key == id) {
                return None;
            }
            let text = task["subject"]
                .as_str()
                .map(str::to_owned)
                .or(change.subject)?;
            tasks.push((
                id.to_owned(),
                PlanStep {
                    text,
                    status: StepStatus::Pending,
                },
            ));
        }
        Some(Event::Plan {
            call: Some(call.to_owned()),
            parent: change.parent,
            text: None,
            steps: tasks.iter().map(|(_, step)| step.clone()).collect(),
        })
    }
}
