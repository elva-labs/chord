//! Claude assigns task ids across a session. Any agent can update a task,
//! but the step belongs to the run that created it.
use crate::integrated::{Event, PlanStep, StepStatus};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub(crate) struct Lists {
    pending: HashMap<String, Change>,
    tasks: BTreeMap<u64, Task>,
    seen_first_id: bool,
}

struct Task {
    creator: Option<String>,
    step: PlanStep,
}

struct Change {
    parent: Option<String>,
    id: Option<u64>,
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
    pub fn awaits(&self, block: &Value) -> bool {
        block["tool_use_id"]
            .as_str()
            .is_some_and(|id| self.pending.contains_key(id))
    }

    pub fn input(&mut self, parent: Option<&str>, call: &str, name: &str, input: &Value) {
        let id = match name {
            "TaskCreate" => None,
            "TaskUpdate" => {
                let Some(id) = input["taskId"].as_str().and_then(|id| id.parse().ok()) else {
                    return;
                };
                Some(id)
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

    pub fn result(&mut self, call: &str, result: &Value, block: &Value) -> Option<Event> {
        let change = self.pending.remove(call)?;
        if block["is_error"] == true || result["success"] == false {
            return None;
        }
        let creator = if let Some(id) = change.id {
            let task = self.tasks.get_mut(&id)?;
            let creator = task.creator.clone();
            if change.status.as_deref() == Some("deleted") {
                self.tasks.remove(&id);
            } else {
                if let Some(subject) = change.subject {
                    task.step.text = subject;
                }
                if let Some(value) = change.status {
                    task.step.status = status(&value);
                }
            }
            // Reasserting the current status takes up a stopped list, too.
            creator
        } else {
            let task = &result["task"];
            // Subagent results have only the text of the confirmation.
            let id = task["id"]
                .as_str()
                .or_else(|| {
                    let text = block["content"].as_str()?.strip_prefix("Task #")?;
                    let (id, _) = text.split_once(" created successfully")?;
                    Some(id)
                })?
                .parse()
                .ok()?;
            let text = task["subject"]
                .as_str()
                .map(str::to_owned)
                .or(change.subject)?;
            // A fork carries its source transcript but numbers from one again.
            if id == 1 && self.seen_first_id {
                self.tasks.clear();
            }
            self.seen_first_id |= id == 1;
            let creator = change.parent;
            if self
                .tasks
                .values()
                .filter(|task| task.creator == creator)
                .all(|task| task.step.status == StepStatus::Done)
            {
                self.tasks.retain(|_, task| task.creator != creator);
            }
            self.tasks.insert(
                id,
                Task {
                    creator: creator.clone(),
                    step: PlanStep {
                        text,
                        status: StepStatus::Pending,
                    },
                },
            );
            creator
        };
        let steps = self
            .tasks
            .values()
            .filter(|task| task.creator == creator)
            .map(|task| task.step.clone())
            .collect();
        Some(Event::Plan {
            call: Some(call.to_owned()),
            parent: creator,
            text: None,
            steps,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use StepStatus::{Active, Done, Pending};

    // Claude Code 2.1.354 on Haiku. Only tool blocks, results and the
    // compaction boundary are kept. Calls and message ids are shortened.
    pub fn session() -> (crate::scratch::Scratch, std::path::PathBuf) {
        let home = crate::scratch::Scratch::new("shared-tasks");
        let path = home.join("session.jsonl");
        std::fs::write(
            &path,
            include_str!("../fixtures/claude-steps/history.jsonl"),
        )
        .unwrap();
        let children = path.with_extension("").join("subagents");
        std::fs::create_dir_all(&children).unwrap();
        std::fs::write(
            children.join("agent-child.meta.json"),
            r#"{"toolUseId":"agent"}"#,
        )
        .unwrap();
        std::fs::write(
            children.join("agent-child.jsonl"),
            include_str!("../fixtures/claude-steps/child.jsonl"),
        )
        .unwrap();
        (home, path)
    }

    pub fn live() -> Vec<Value> {
        include_str!("../fixtures/claude-steps/live.jsonl")
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn plans(events: impl IntoIterator<Item = Event>) -> Vec<(Option<String>, Vec<PlanStep>)> {
        events
            .into_iter()
            .filter_map(|event| match event {
                Event::Plan { parent, steps, .. } => Some((parent, steps)),
                _ => None,
            })
            .collect()
    }

    fn step(text: &str, status: StepStatus) -> PlanStep {
        PlanStep {
            text: text.to_owned(),
            status,
        }
    }

    pub fn check(events: impl IntoIterator<Item = Event>) {
        let working = vec![step("Alpha", Active), step("Beta", Pending)];
        assert_eq!(
            plans(events),
            vec![
                (None, vec![step("Alpha", Pending)]),
                (None, vec![step("Alpha", Pending), step("Beta", Pending)]),
                (None, working.clone()),
                (None, working),
                (None, vec![step("Alpha", Done), step("Beta", Pending)]),
                (Some("agent".into()), vec![step("Child", Pending)]),
                (None, vec![step("Alpha", Done), step("Beta", Done)]),
                (None, vec![step("Gamma", Pending)]),
                (None, vec![step("Gamma", Pending), step("Delta", Pending)]),
                (None, vec![step("Gamma", Active), step("Delta", Pending)]),
                (None, vec![step("Review", Active), step("Ship", Pending)]),
                (None, vec![step("Gamma", Done), step("Delta", Pending)]),
            ]
        );
    }

    pub fn check_fork(events: impl IntoIterator<Item = Event>) {
        assert_eq!(
            plans(events).last(),
            Some(&(None, vec![step("Fork task", Pending)]))
        );
    }
}
