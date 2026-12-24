//! Permission choices for manifest conversations. Native mode ids stay with ACP.
use serde::{Deserialize, Serialize};

pub(crate) const ENABLED: bool = true;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Policy {
    Plan,
    #[default]
    AskFirst,
    AcceptEdits,
    Auto,
    AllowInProject,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Description {
    pub id: Policy,
    pub standing: u8,
    pub label: &'static str,
    pub description: &'static str,
}

use Policy::*;

impl Policy {
    pub fn label(self) -> &'static str {
        MODES
            .iter()
            .find(|mode| mode.id == self)
            .expect("every policy has a label")
            .label
    }
}

pub const MODES: &[Description] = &[
    Description { id: Plan, standing: 0, label: "Plan", description: "Read only. Changes are blocked." },
    Description { id: AskFirst, standing: 1, label: "Ask first", description: "Default · Send every permission request to me." },
    Description { id: AcceptEdits, standing: 2, label: "Accept edits", description: "Read and change project files. Ask for commands." },
    Description { id: Auto, standing: 4, label: "Auto", description: "Also allow low-risk commands. Ask when unsure." },
    Description { id: AllowInProject, standing: 5, label: "Allow in project", description: "Allow project work including network and publishing. Ask about secrets and outside paths." },
];

/// A daemon without the full catalogue keeps its native controls.
pub fn offered(harnesses: &serde_json::Value, agent: &str) -> bool {
    harnesses.as_array().is_some_and(|list| {
        list.iter().any(|entry| {
            entry["id"] == agent
                && entry["conversationPolicies"]
                    .as_array()
                    .is_some_and(|modes| {
                        MODES.iter().all(|expected| {
                            modes.iter().any(|m| {
                                m["id"] == serde_json::json!(expected.id)
                                    && m["standing"] == expected.standing
                            })
                        })
                    })
        })
    })
}

/// Only the desktop and host together can offer policy controls.
pub fn prepare_catalogue(list: &mut serde_json::Value) {
    prepare_catalogue_for(list, ENABLED);
}

fn prepare_catalogue_for(list: &mut serde_json::Value, enabled: bool) {
    let builtins = crate::adapter::Registry::default();
    for i in 0..list.as_array().map_or(0, Vec::len) {
        let Some(id) = list[i]["id"].as_str() else {
            continue;
        };
        let manifest = builtins.adapter_for(id).is_none();
        let added = enabled && manifest;
        let supported = added && offered(list, id);
        if let Some(row) = list[i].as_object_mut() {
            if manifest {
                row.insert("requiresCompleteHistory".into(), true.into());
            }
            if added {
                row.insert("added".into(), true.into());
            } else {
                row.remove("added");
            }
            if !supported {
                row.remove("conversationPolicies");
            }
        }
    }
}

/// A client opts in only for a harness that advertised conversation policies.
/// A resumed child carries both its selection and the original standing limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub selected: Option<Policy>,
    pub parent_standing: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    #[serde(flatten)]
    pub selection: Selection,
    pub effective: Policy,
    pub reads_only: bool,
}

impl State {
    pub fn standing(self) -> u8 {
        MODES
            .iter()
            .find(|mode| mode.id == self.effective)
            .expect("every policy has a standing")
            .standing
    }

    pub fn preference(self) -> Option<Policy> {
        (self.selection.parent_standing.is_none()
            && self.effective != Plan
            && self.selection.selected == Some(self.effective))
        .then_some(self.effective)
    }
}

impl Selection {
    pub fn resolve(mut self, preference: Option<Policy>, reads_only: bool) -> State {
        let limit = self.parent_standing.unwrap_or(5);
        let widest = MODES.iter().rev().find(|m| m.standing <= limit).unwrap().id;
        let selected = *self.selected.get_or_insert_with(|| {
            if self.parent_standing.is_some() {
                widest
            } else {
                preference.filter(|p| *p != Plan).unwrap_or_default()
            }
        });
        let effective = if reads_only {
            Plan
        } else if MODES
            .iter()
            .any(|m| m.id == selected && m.standing <= limit)
        {
            selected
        } else {
            widest
        };
        State {
            selection: self,
            effective,
            reads_only,
        }
    }
}

/// ACP assigns the conversation id. Save its verified limit before the
/// window learns the id it can later resume.
pub(crate) struct ChildSink {
    pub sink: std::sync::Arc<dyn crate::events::Sink>,
    pub store: std::sync::Arc<crate::session_store::SessionStore>,
    pub agent: String,
    pub starter: String,
    pub limit: u8,
}

impl crate::events::Sink for ChildSink {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        if event == crate::integrated::INTEGRATED_EVENT && payload["type"] == "ready" {
            if let Some(id) = payload["sessionId"].as_str().filter(|id| !id.is_empty()) {
                if let Err(error) =
                    self.store
                        .keep_child_bound(&self.agent, id, &self.starter, self.limit)
                {
                    eprintln!("Could not keep the child conversation's standing: {error}");
                }
            }
        }
        self.sink.emit(event, payload);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Allowed,
    Refused,
    /// Put to the user after a reviewer was asked.
    Asked,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rule {
    Read,
    Write,
    Delete,
    Move,
    Execute,
    Tests,
    Push,
    Publish,
    Network,
    Sensitive,
    Outside,
    Unknown,
    Gate,
    ReadOnly,
    Invalid,
    NativeMode,
    TooLong,
    QueueFull,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub mode: Policy,
    pub outcome: Outcome,
    pub rule: Rule,
    pub targets: Vec<String>,
    pub elapsed_ms: u64,
    /// The review the decision rests on, absent where the rules decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Reviewed>,
}

/// Who reviewed a command and what came of it. It holds neither the command
/// nor the user's request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reviewed {
    pub route: String,
    pub account: Option<String>,
    pub model: String,
    pub reason: String,
    /// Whether the verdict was one the turn had already, which took no model.
    pub cached: bool,
    /// Absent where the harness did not report it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<crate::command_review::Tokens>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub mode_label: &'static str,
    pub reason: String,
    pub mode: Policy,
    pub rule: Rule,
    pub project: String,
    pub branch: Option<String>,
    pub harness: String,
    /// The review that left the request to the user, where one was asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed: Option<Reviewed>,
}

pub(crate) struct DecisionSink {
    pub sink: std::sync::Arc<dyn crate::events::Sink>,
    pub store: std::sync::Arc<crate::session_store::SessionStore>,
    pub agent: String,
    pub session: std::sync::Mutex<Option<String>>,
}

impl crate::events::Sink for DecisionSink {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        if event == crate::integrated::INTEGRATED_EVENT {
            match payload["type"].as_str() {
                Some("ready") => {
                    *self.session.lock().unwrap() = payload["sessionId"].as_str().map(String::from)
                }
                Some("permissionDecision") => {
                    if let (Some(id), Some(call), Ok(decision)) = (
                        self.session.lock().unwrap().clone(),
                        payload["call"].as_str(),
                        serde_json::from_value::<Decision>(payload["decision"].clone()),
                    ) {
                        if let Err(error) =
                            self.store.keep_decision(&self.agent, &id, call, decision)
                        {
                            eprintln!("Could not keep a permission decision: {error}")
                        }
                    }
                }
                _ => (),
            }
        }
        self.sink.emit(event, payload)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn desktop_exposes_a_capable_hosts_catalogue_only_when_enabled() {
        let mut list = serde_json::json!([{"id":"added-agent","added":true,"conversationPolicies":MODES,"modes":["native"]}]);
        let mut advertised = list.clone();
        advertised[0]["requiresCompleteHistory"] = true.into();
        prepare_catalogue_for(&mut list, true);
        assert_eq!(list, advertised);
        prepare_catalogue_for(&mut list, false);
        assert_eq!(
            list,
            serde_json::json!([{"id":"added-agent","requiresCompleteHistory":true,"modes":["native"]}])
        );
    }

    use super::*;
    #[test]
    fn child_and_read_only_limits_survive_changes_and_resume() {
        for (limit, expected) in [
            Plan,
            AskFirst,
            AcceptEdits,
            AcceptEdits,
            Auto,
            AllowInProject,
        ]
        .into_iter()
        .enumerate()
        {
            let mut choice = Selection {
                parent_standing: Some(limit as u8),
                selected: None,
            };
            assert_eq!(choice.resolve(None, false).effective, expected);
            choice.selected = Some(AllowInProject);
            let held = choice.resolve(None, true);
            assert_eq!(held.effective, Plan);
            assert_eq!(held.preference(), None);
            assert_eq!(choice.resolve(None, false).preference(), None);
            let resumed: Selection =
                serde_json::from_value(serde_json::to_value(held).unwrap()).unwrap();
            assert_eq!(resumed.resolve(None, false).effective, expected);
        }
    }
}
