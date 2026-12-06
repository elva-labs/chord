//! What the joining dialog shows of a clash, for the kinds that wait for
//! approval: whether its lines show every way the two copies differ.
//!
//! The dialog shows each copy as lines, at most [`MOST_LINES`] of them
//! before the rest is cut to a count, and the lines leave fields out. An
//! agent shows its description only. A workflow shows the model it starts
//! on, a line per step with its name, models, how many run at once and
//! where a review sends the work back, and whether it delegates through
//! the agent's own tools. A team shows its lead's agent and models, who
//! plans when a member does, who builds, a line per member with its
//! models, and a line per gate with who approves, when and what it
//! touches. A value is taken as shown only where
//! the line names it as it is; anything else, a field the dialog leaves
//! out among it, is the copy's rest.
//!
//! The dialog shows a clash whole when neither copy is cut, the two rests
//! are the same, and the lines differ: then every difference is in what
//! the user read. The lines here are for counting and comparing; the
//! window words its own, and the two read a copy the same way.

use serde_json::{Map, Value};

use super::items::{self, Fields};
use super::kinds::{Kind, Shape};

/// How many lines of a copy the dialog shows before it cuts them.
pub const MOST_LINES: usize = 6;

/// Whether the dialog shows every way `here` and `account`, the two
/// copies of a clash of `kind`, differ.
pub fn shows_whole(kind: &Kind, here: &Fields, account: &Fields) -> bool {
    let (Some(here), Some(account)) = (read(kind, here), read(kind, account)) else {
        return false;
    };
    here.lines.len() <= MOST_LINES
        && account.lines.len() <= MOST_LINES
        && here.rest == account.rest
        && here.lines != account.lines
}

/// A copy as the dialog shows it: its lines, with the blank ones at the
/// end left out, and what the lines do not show.
struct Read {
    lines: Vec<String>,
    rest: Value,
}

/// A copy of `kind` as the dialog shows it, none for a kind it does not
/// show as lines.
fn read(kind: &Kind, item: &Fields) -> Option<Read> {
    let mut rest: Map<String, Value> = item
        .iter()
        .filter(|(field, value)| items::owns(kind, field) && !value.is_null())
        .map(|(field, value)| (field.clone(), value.clone()))
        .collect();
    let mut lines = match kind.shape {
        Shape::Agent => agent(&mut rest),
        Shape::Workflow => workflow(&mut rest),
        Shape::Team => team(&mut rest),
        _ => return None,
    };
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    Some(Read {
        lines,
        rest: Value::Object(rest),
    })
}

fn agent(rest: &mut Map<String, Value>) -> Vec<String> {
    match rest.get("description") {
        Some(Value::String(description)) => {
            let lines = description.split('\n').map(str::to_string).collect();
            rest.remove("description");
            lines
        }
        _ => vec![String::new()],
    }
}

fn workflow(rest: &mut Map<String, Value>) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(orchestrator) = rest.get_mut("orchestrator") {
        if let Some(words) = model(orchestrator) {
            lines.push(format!("Starts on {words}"));
        } else if counted(orchestrator) {
            lines.push("Starts on".into());
        }
        drop_emptied(rest, "orchestrator");
    }
    if let Some(Value::Array(steps)) = rest.get_mut("steps") {
        for step in steps.iter_mut() {
            let Value::Object(step) = step else {
                continue;
            };
            let name = take_text(step, "name").unwrap_or_else(|| "Unnamed".into());
            let review = step.get("kind").and_then(Value::as_str) == Some("review");
            if matches!(
                step.get("kind").and_then(Value::as_str),
                Some("review" | "work")
            ) {
                step.remove("kind");
            }
            let models = models(step, "models");
            if review {
                let back = take_text(step, "backTo");
                let limit = match (&back, step.get("limit")) {
                    (Some(_), Some(Value::Number(limit))) => {
                        let limit = limit.to_string();
                        step.remove("limit");
                        format!(" at most {limit} times")
                    }
                    _ => String::new(),
                };
                let goes = back.map_or(String::new(), |back| format!(", back to {back}{limit}"));
                lines.push(format!("{name}: review on {models}{goes}"));
            } else {
                let parallel = match step.get("parallel") {
                    Some(Value::Number(count)) if count.as_f64().is_some_and(|n| n > 1.0) => {
                        let count = count.to_string();
                        step.remove("parallel");
                        format!(", {count} at once")
                    }
                    _ => String::new(),
                };
                lines.push(format!("{name}: work on {models}{parallel}"));
            }
        }
    }
    if start_only_off(rest) {
        lines.push("Delegates with the agent's own tools too".into());
    }
    lines
}

fn team(rest: &mut Map<String, Value>) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(Value::Object(lead)) = rest.get_mut("lead") {
        let agent = take_text_unlike(lead, "agent", PLAIN_LEAD);
        if agent.is_some() || lead.contains_key("models") {
            let models = models(lead, "models");
            let agent = agent.unwrap_or_else(|| PLAIN_LEAD.into());
            lines.push(format!("Lead: {agent} on {models}"));
        }
    }
    drop_emptied(rest, "lead");
    if let Some(plan) = take_text(rest, "plan") {
        lines.push(format!("Plans: {plan}"));
    }
    if let Some(build) = take_text_unlike(rest, "build", LEAD_BUILDS) {
        lines.push(format!("Builds: {build}"));
    } else if start_only_off(rest) {
        lines.push(format!("Builds: {LEAD_BUILDS}"));
    }
    if let Some(Value::Array(members)) = rest.get_mut("members") {
        for member in members.iter_mut() {
            let Value::Object(member) = member else {
                continue;
            };
            let agent = take_text(member, "agent").unwrap_or_else(|| "Unnamed".into());
            let models = models(member, "models");
            lines.push(format!("Member: {agent} on {models}"));
        }
    }
    if let Some(Value::Array(gates)) = rest.get_mut("gates") {
        for gate in gates.iter_mut() {
            let Value::Object(gate) = gate else {
                continue;
            };
            let who = take_text(gate, "who").unwrap_or_else(|| "Someone".into());
            let when = match gate.get("when").and_then(Value::as_str) {
                Some(when @ ("plan" | "change")) => {
                    let when = when.to_string();
                    gate.remove("when");
                    when
                }
                _ => "change".into(),
            };
            let touches = match gate.get("touches") {
                Some(Value::Array(touches))
                    if !touches.is_empty() && touches.iter().all(Value::is_string) =>
                {
                    let words: Vec<&str> = touches.iter().filter_map(Value::as_str).collect();
                    let words = format!(" touching {}", words.join(", "));
                    gate.remove("touches");
                    words
                }
                _ => String::new(),
            };
            lines.push(format!("Gate: {who} approves the {when}{touches}"));
        }
    }
    lines
}

/// Takes the text of `field` out of `object` when it is text.
/// What a team's Lead line names for a lead that is a plain session.
const PLAIN_LEAD: &str = "a plain session";

/// What a team's Builds line names when the lead builds.
const LEAD_BUILDS: &str = "the lead";

/// As [`take_text`], leaving the field in `object` when its text reads as
/// `shown_for_none`, what the line shows with no such field, so the two
/// never count as shown the same.
fn take_text_unlike(
    object: &mut Map<String, Value>,
    field: &str,
    shown_for_none: &str,
) -> Option<String> {
    let text = object.get(field)?.as_str()?.to_string();
    if !text.trim().eq_ignore_ascii_case(shown_for_none) {
        object.remove(field);
    }
    Some(text)
}

fn take_text(object: &mut Map<String, Value>, field: &str) -> Option<String> {
    let text = object.get(field)?.as_str()?.to_string();
    object.remove(field);
    Some(text)
}

/// Whether a workflow's or team's `startOnly` is off, which the dialog
/// shows as a line, taking it out of `rest` when it is.
fn start_only_off(rest: &mut Map<String, Value>) -> bool {
    if rest.get("startOnly") == Some(&Value::Bool(false)) {
        rest.remove("startOnly");
        return true;
    }
    false
}

/// A model as its line shows it, taking what it shows out of `value`: a
/// harness and a model name, both text. None, with `value` left as it
/// is, for a model the line does not name whole.
fn model(value: &mut Value) -> Option<String> {
    let Value::Object(object) = value else {
        return None;
    };
    let harness_field = if object.contains_key("harness") {
        "harness"
    } else {
        "agent"
    };
    let harness = object.get(harness_field)?.as_str()?.to_string();
    let name = object.get("model")?.as_str()?.to_string();
    object.remove(harness_field);
    object.remove("model");
    Some(format!("{harness} {name}"))
}

/// Whether a model the line does not name whole still makes a line.
fn counted(value: &Value) -> bool {
    value.as_object().is_some_and(|object| {
        ["model", "harness", "agent"]
            .iter()
            .any(|field| object.get(*field).is_some_and(Value::is_string))
    })
}

/// A step's or member's models as its line shows them, taking those it
/// names whole out of `object`. Absent and empty both show as any model.
fn models(object: &mut Map<String, Value>, field: &str) -> String {
    let Some(Value::Array(models)) = object.get_mut(field) else {
        return "any model".into();
    };
    let words: Vec<String> = models.iter_mut().filter_map(model).collect();
    let emptied = models
        .iter()
        .all(|model| model.as_object().is_some_and(serde_json::Map::is_empty));
    if emptied {
        object.remove(field);
    }
    if words.is_empty() {
        "any model".into()
    } else {
        words.join(" or ")
    }
}

/// Leaves out `field` of `rest` once nothing of it is left unshown.
fn drop_emptied(rest: &mut Map<String, Value>, field: &str) {
    if rest
        .get(field)
        .and_then(Value::as_object)
        .is_some_and(Map::is_empty)
    {
        rest.remove(field);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shown(team_value: Value) -> (Vec<String>, Value) {
        let Value::Object(mut rest) = team_value else {
            unreachable!()
        };
        let lines = team(&mut rest);
        (lines, Value::Object(rest))
    }

    #[test]
    fn an_agent_named_as_a_default_reads_is_left_in_the_rest() {
        let (lines, rest) = shown(json!({ "lead": { "models": [] }, "startOnly": false }));
        let (named_lines, named_rest) = shown(json!({
            "lead": { "agent": "A plain session", "models": [] },
            "build": "the lead"
        }));
        assert_eq!(
            lines,
            ["Lead: a plain session on any model", "Builds: the lead"]
        );
        assert_eq!(
            named_lines,
            ["Lead: A plain session on any model", "Builds: the lead"]
        );
        assert_ne!(rest, named_rest);
        // Any other name is shown and taken out.
        let (_, rest) = shown(json!({ "lead": { "agent": "Developer" }, "build": "Tester" }));
        assert_eq!(rest, json!({}));
    }
}
