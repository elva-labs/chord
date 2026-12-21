//! Permission choices for manifest conversations. Native mode ids stay with ACP.
use serde::{Deserialize, Serialize};

pub(crate) const ENABLED: bool = false;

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

pub const MODES: &[Description] = &[
    Description { id: Plan, standing: 0, label: "Plan", description: "Read the project without making changes." },
    Description { id: AskFirst, standing: 1, label: "Ask first", description: "Send every permission request to me." },
    Description { id: AcceptEdits, standing: 2, label: "Accept edits", description: "Allow project reads and edits. Ask before running commands." },
    Description { id: Auto, standing: 4, label: "Auto", description: "Allow routine project work. Ask about risk or uncertainty." },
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

#[cfg(test)]
mod tests {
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
