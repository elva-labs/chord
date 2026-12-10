//! Codex's commands and skills in a Chord session.
//!
//! Codex's app-server takes no slash commands. Chord lists the few of its
//! terminal's commands that have a method of their own, `compact`,
//! `rename` and `review`, beside the skills `skills/list` gives for the
//! project. A message whose first word is `/` and a skill's name goes as
//! its text with a `skill` item naming the skill's file, and `/rename`
//! goes as `thread/name/set`. Compacting and reviewing go through the
//! core's own requests, which the window sends for `/compact` and for the
//! target it asks `/review` for, and a review goes as `review/start`.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::integrated::{CommandInfo, ReviewTarget};

/// The skills Codex listed, by name: each with what the menu shows and the
/// file a `skill` item names.
#[derive(Debug, Default)]
pub(crate) struct Skills {
    by_name: HashMap<String, String>,
    listed: Vec<CommandInfo>,
}

impl Skills {
    /// The skills a `skills/list` answer gives, those turned off left out.
    /// A skill that takes a built-in command's name is left out too, since
    /// the menu sends that name as the command.
    pub(crate) fn read(result: &Value) -> Self {
        let builtins = builtin_commands();
        let mut skills = Skills::default();
        for entry in result["data"].as_array().into_iter().flatten() {
            for skill in entry["skills"].as_array().into_iter().flatten() {
                let (Some(name), Some(path)) = (skill["name"].as_str(), skill["path"].as_str())
                else {
                    continue;
                };
                if skill["enabled"] == false
                    || !takeable(name)
                    || builtins.iter().any(|command| command.name == name)
                    || skills.by_name.contains_key(name)
                {
                    continue;
                }
                skills.by_name.insert(name.to_string(), path.to_string());
                skills.listed.push(listed(name, skill));
            }
        }
        skills
    }

    /// The `skill` item for a message that starts with a listed skill's
    /// name after a slash.
    pub(crate) fn item(&self, text: &str) -> Option<Value> {
        let name = first_word(text)?;
        let path = self.by_name.get(name)?;
        Some(json!({ "type": "skill", "name": name, "path": path }))
    }

    /// The built-in commands, then the skills.
    pub(crate) fn commands(&self) -> Vec<CommandInfo> {
        let mut commands = builtin_commands();
        commands.extend(self.listed.iter().cloned());
        commands
    }
}

/// The commands of Codex's terminal that its app-server has a method for.
pub(crate) fn builtin_commands() -> Vec<CommandInfo> {
    let builtin = |name: &str, description: &str, hint: Option<&str>| CommandInfo {
        name: name.to_string(),
        aliases: Vec::new(),
        description: Some(description.to_string()),
        hint: hint.map(str::to_string),
        skill: false,
        builtin: true,
        source: None,
    };
    vec![
        builtin(
            "compact",
            "Summarize the conversation to free context",
            None,
        ),
        builtin("rename", "Name the conversation", Some("<name>")),
        builtin(
            "review",
            "Review code changes with Codex",
            Some("[instructions]"),
        ),
    ]
}

/// The `review/start` target for a review of `target`, as Codex's schema
/// has it. Custom instructions with nothing in them are refused.
pub(crate) fn review_target(target: &ReviewTarget) -> Result<Value, String> {
    let words = |text: &str| {
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_string())
    };
    Ok(match target {
        ReviewTarget::UncommittedChanges => json!({ "type": "uncommittedChanges" }),
        ReviewTarget::BaseBranch { branch } => json!({
            "type": "baseBranch",
            "branch": words(branch).ok_or("Name the branch to review against")?,
        }),
        ReviewTarget::Commit { sha, title } => {
            let sha = words(sha).ok_or("Name the commit to review")?;
            match title.as_deref().and_then(words) {
                Some(title) => json!({ "type": "commit", "sha": sha, "title": title }),
                None => json!({ "type": "commit", "sha": sha }),
            }
        }
        ReviewTarget::Custom { instructions } => json!({
            "type": "custom",
            "instructions": words(instructions).ok_or("Say what Codex should review")?,
        }),
    })
}

/// The name a `/rename` message gives, trimmed, which may be empty. None
/// for any other message.
pub(crate) fn renamed(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("/rename")?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim())
}

/// The word after a slash that is a message's first character, up to a
/// space or the end.
fn first_word(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    let name = rest.split(char::is_whitespace).next()?;
    (!name.is_empty()).then_some(name)
}

/// Whether a skill's name can follow a slash in a message as one word.
fn takeable(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('_') && !name.contains(char::is_whitespace)
}

/// A skill as the menu shows it: its short description where it has one,
/// and where it comes from in Codex's words, the system's own counted as
/// built in.
fn listed(name: &str, skill: &Value) -> CommandInfo {
    let words = |value: &Value| {
        value
            .as_str()
            .map(str::trim)
            .filter(|words| !words.is_empty())
            .map(str::to_string)
    };
    let description = words(&skill["interface"]["shortDescription"])
        .or_else(|| words(&skill["shortDescription"]))
        .or_else(|| words(&skill["description"]));
    let scope = skill["scope"].as_str().unwrap_or_default();
    let source = words(&skill["pluginId"]).or(match scope {
        "repo" => Some("project".to_string()),
        "user" => Some("user".to_string()),
        "admin" => Some("admin".to_string()),
        _ => None,
    });
    CommandInfo {
        name: name.to_string(),
        aliases: Vec::new(),
        description,
        hint: None,
        skill: true,
        builtin: scope == "system",
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> Value {
        json!({"data": [
            {"cwd": "/p", "errors": [], "skills": [
                {"name": "release", "path": "/p/.agents/skills/release/SKILL.md",
                 "description": "Cut a release. Long text.", "shortDescription": "Cut a release",
                 "enabled": true, "scope": "repo"},
                {"name": "pdf", "path": "/h/.codex/skills/pdf/SKILL.md", "description": "PDFs",
                 "interface": {"shortDescription": "Read and fill PDFs"},
                 "enabled": true, "scope": "user", "pluginId": "docs@openai"},
                {"name": "skill-creator", "path": "/h/.codex/skills/.system/skill-creator/SKILL.md",
                 "description": "Make a skill", "enabled": true, "scope": "system"},
                {"name": "off", "path": "/p/off/SKILL.md", "description": "Off",
                 "enabled": false, "scope": "repo"},
                {"name": "compact", "path": "/p/compact/SKILL.md", "description": "Shadow",
                 "enabled": true, "scope": "repo"},
                {"name": "two words", "path": "/p/two/SKILL.md", "description": "Spaced",
                 "enabled": true, "scope": "repo"}
            ]},
            {"cwd": "/q", "errors": [], "skills": [
                {"name": "release", "path": "/q/release/SKILL.md", "description": "Again",
                 "enabled": true, "scope": "repo"}
            ]}
        ]})
    }

    #[test]
    fn the_menu_lists_the_built_in_commands_then_the_skills_codex_takes() {
        let skills = Skills::read(&answer());
        let commands = skills.commands();
        let names: Vec<_> = commands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "compact",
                "rename",
                "review",
                "release",
                "pdf",
                "skill-creator"
            ]
        );
        let release = &commands[3];
        assert!(release.skill && !release.builtin);
        assert_eq!(release.description.as_deref(), Some("Cut a release"));
        assert_eq!(release.source.as_deref(), Some("project"));
        let pdf = &commands[4];
        assert_eq!(pdf.description.as_deref(), Some("Read and fill PDFs"));
        assert_eq!(pdf.source.as_deref(), Some("docs@openai"));
        let system = &commands[5];
        assert!(system.builtin && system.source.is_none());
        assert!(commands[..3].iter().all(|c| c.builtin && !c.skill));
        assert_eq!(commands[1].hint.as_deref(), Some("<name>"));
    }

    #[test]
    fn a_message_that_starts_with_a_skill_names_its_file() {
        let skills = Skills::read(&answer());
        assert_eq!(
            skills.item("/release 1.2.0"),
            Some(json!({"type": "skill", "name": "release",
                        "path": "/p/.agents/skills/release/SKILL.md"}))
        );
        assert!(skills.item("/release").is_some());
        assert_eq!(skills.item("release"), None);
        assert_eq!(skills.item("/releases"), None);
        assert_eq!(skills.item(" /release"), None);
        assert_eq!(skills.item("/off"), None);
    }

    #[test]
    fn each_review_target_goes_in_codex_s_shape() {
        let target = |target: ReviewTarget| review_target(&target);
        assert_eq!(
            target(ReviewTarget::UncommittedChanges),
            Ok(json!({"type": "uncommittedChanges"}))
        );
        assert_eq!(
            target(ReviewTarget::BaseBranch {
                branch: " main ".into()
            }),
            Ok(json!({"type": "baseBranch", "branch": "main"}))
        );
        assert_eq!(
            target(ReviewTarget::Commit {
                sha: "4e1a9c2".into(),
                title: Some("Write rows".into())
            }),
            Ok(json!({"type": "commit", "sha": "4e1a9c2", "title": "Write rows"}))
        );
        assert_eq!(
            target(ReviewTarget::Commit {
                sha: "4e1a9c2".into(),
                title: Some(" ".into())
            }),
            Ok(json!({"type": "commit", "sha": "4e1a9c2"}))
        );
        assert_eq!(
            target(ReviewTarget::Custom {
                instructions: "Check the CSV quoting".into()
            }),
            Ok(json!({"type": "custom", "instructions": "Check the CSV quoting"}))
        );
        assert!(target(ReviewTarget::Custom {
            instructions: "  ".into()
        })
        .is_err());
        assert!(target(ReviewTarget::BaseBranch { branch: "".into() }).is_err());
    }

    #[test]
    fn a_review_skill_gives_way_to_the_review_command() {
        let skills = Skills::read(&json!({"data": [{"cwd": "/p", "errors": [], "skills": [
            {"name": "review", "path": "/p/review/SKILL.md", "description": "Mine",
             "enabled": true, "scope": "repo"}
        ]}]}));
        assert_eq!(skills.item("/review"), None);
        assert_eq!(skills.commands().len(), 3);
    }

    #[test]
    fn rename_takes_the_rest_of_the_message_as_the_name() {
        assert_eq!(renamed("/rename Fix the login"), Some("Fix the login"));
        assert_eq!(renamed("/rename"), Some(""));
        assert_eq!(renamed("/rename   "), Some(""));
        assert_eq!(renamed("/renamed x"), None);
        assert_eq!(renamed("please /rename x"), None);
    }
}
