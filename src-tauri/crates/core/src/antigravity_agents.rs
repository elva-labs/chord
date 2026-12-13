//! Antigravity CLI's installed agents.

use std::fs;
use std::path::{Path, PathBuf};

use crate::agents::{
    fits_title, frontmatter, lies_within, read_small, Agents, Field, InstalledAgent, Source,
    MOST_INSTALLED,
};
use crate::antigravity_install::PROJECT_DIRS;

/// Antigravity CLI's agents: the project's, read in the project's folder
/// and each folder above it up to its repository's root, then its own
/// under its folder. Of agents of the same name, ignoring case, the
/// nearest stands for the others. That rule is Chord's: how the CLI itself
/// settles such a clash is not known.
///
/// The agents under its own folder in the home are the user's, installed
/// by them, and run as themselves with `--agent`, their servers and their
/// own agents included. A project's agents come with its files, so none is
/// run as itself: one is told to a session as Chord's own agents are, and
/// the servers it names are never started for it.
pub struct AntigravityAgents;

pub static ANTIGRAVITY_AGENTS: AntigravityAgents = AntigravityAgents;

/// The tools of Antigravity CLI's that only read. An agent of its reads
/// only when it names its tools and each is one of these.
const ANTIGRAVITY_READING_TOOLS: &[&str] = &[
    "read_file",
    "view_file",
    "view_file_outline",
    "view_code_item",
    "list_dir",
    "grep_search",
    "find_by_name",
    "codebase_search",
    "read_url_content",
    "search_web",
    "view_web_document_content_chunk",
];

impl Agents for AntigravityAgents {
    fn installed(&self, _home: &Path, project: &Path, dir: &Path) -> Vec<InstalledAgent> {
        let mut agents: Vec<InstalledAgent> = Vec::new();
        // The repository the project is in, else the project alone. No
        // folder above it is read, and no file that links out of it.
        let root = project
            .ancestors()
            .find(|folder| folder.join(".git").exists())
            .unwrap_or(project);
        let folders: Vec<&Path> = project
            .ancestors()
            .take_while(|folder| folder.starts_with(root))
            .collect();
        let places = folders
            .into_iter()
            .flat_map(|folder| {
                PROJECT_DIRS
                    .iter()
                    .map(move |name| (folder.join(name).join("agents"), Some(root)))
            })
            .chain([(own_dir(dir), None)]);
        for (place, within) in places {
            for agent in antigravity_agents(&place, within) {
                if !agents
                    .iter()
                    .any(|kept| kept.name.eq_ignore_ascii_case(&agent.name))
                {
                    agents.push(agent);
                }
            }
        }
        agents.truncate(MOST_INSTALLED);
        agents.sort_by_key(|agent| agent.name.to_lowercase());
        agents
    }

    /// Only an agent of the user's own runs as itself, so a name that a
    /// project's agent stands for, as the list reads them, is refused.
    fn runs(&self, home: &Path, project: &Path, dir: &Path, name: &str) -> Result<String, String> {
        let name = name.trim();
        match self
            .installed(home, project, dir)
            .into_iter()
            .find(|agent| agent.name.eq_ignore_ascii_case(name))
        {
            Some(agent) if agent.runs_as_itself => Ok(agent.name),
            Some(agent) => Err(format!(
                "{} is an agent of the project's, which Antigravity CLI does not run as itself from Chord",
                agent.name
            )),
            None => Err(format!(
                "Antigravity CLI has no agent of your own called {name}"
            )),
        }
    }
}

/// Where Antigravity CLI keeps the user's own agents under its folder.
fn own_dir(dir: &Path) -> PathBuf {
    dir.join("config").join("agents")
}

/// Antigravity CLI's agents in a folder: each a Markdown file, `<name>.md`
/// or `<name>/agent.md`, whose frontmatter may name it and says what it
/// does, and whose body is how it works. One that names itself in no
/// frontmatter goes by its file's or its folder's name. Of those of the
/// same name, ignoring case, the first by path is read. A file that links
/// out of `within`, where one is given, that cannot be read, or whose name
/// is not a title that will do, is left out. A folder with no `within` is
/// the user's own, whose agents run as themselves.
fn antigravity_agents(dir: &Path, within: Option<&Path>) -> Vec<InstalledAgent> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<(PathBuf, String)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let stem = path.file_stem()?.to_str()?.to_string();
            if path.extension().is_some_and(|ext| ext == "md") {
                return Some((path, stem));
            }
            let named = path.file_name()?.to_str()?.to_string();
            let inner = path.join("agent.md");
            inner.is_file().then_some((inner, named))
        })
        .collect();
    paths.sort();
    let mut agents: Vec<InstalledAgent> = Vec::new();
    for (path, named) in paths {
        if agents.len() == MOST_INSTALLED {
            break;
        }
        if within.is_some_and(|folder| !lies_within(&path, folder)) {
            continue;
        }
        let Some(agent) = antigravity_agent(path, &named, within.is_none()) else {
            continue;
        };
        if agents
            .iter()
            .any(|kept| kept.name.eq_ignore_ascii_case(&agent.name))
        {
            continue;
        }
        agents.push(agent);
    }
    agents
}

fn antigravity_agent(path: PathBuf, named: &str, own: bool) -> Option<InstalledAgent> {
    let file = read_small(&path)?;
    let (fields, body) = frontmatter(&file)?;
    let text_of = |key: &str| {
        fields
            .iter()
            .find(|(name, _)| name == key)
            .and_then(|(_, value)| match value {
                Field::Text(text) => Some(text.trim().to_string()),
                Field::List(_) => None,
            })
            .filter(|text| !text.is_empty())
    };
    let name = text_of("name")
        .unwrap_or_else(|| named.to_string())
        .trim()
        .to_string();
    if !fits_title(&name) {
        return None;
    }
    let description = text_of("description").unwrap_or_default();
    let text = body.trim().to_string();
    if description.is_empty() && text.is_empty() {
        return None;
    }
    let tools: Option<Vec<String>> =
        fields
            .iter()
            .find(|(name, _)| name == "tools")
            .map(|(_, value)| match value {
                Field::Text(text) => text
                    .split(',')
                    .map(|tool| tool.trim().to_string())
                    .collect(),
                Field::List(list) => list.iter().map(|tool| tool.trim().to_string()).collect(),
            });
    // One that runs as itself is held to its tools by the CLI, which says
    // nothing of whether they read only, so Chord says nothing of it either.
    let reads_only = !own
        && tools.is_some_and(|tools| {
            !tools.is_empty()
                && tools
                    .iter()
                    .all(|tool| ANTIGRAVITY_READING_TOOLS.contains(&tool.as_str()))
        });
    // A model is named as the CLI takes it, by a slug that may end with an
    // effort; Chord keeps the family and the effort apart, as the CLI's
    // list of models reads them.
    let slug = text_of("model").filter(|model| model != "inherit");
    let (model, effort) = match slug
        .as_deref()
        .and_then(crate::antigravity_models::effort_of)
    {
        Some((family, effort)) => (Some(family.to_string()), Some(effort.to_string())),
        None => (slug, None),
    };
    Some(InstalledAgent {
        source: Source::Antigravity,
        harness: String::new(),
        name,
        description,
        model,
        effort,
        reads_only,
        text,
        path,
        runs_as_itself: own,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    #[test]
    fn antigravity_s_agents_are_read_up_to_the_repository_s_root_nearest_first() {
        let home = crate::scratch::Scratch::new("agents-antigravity-up");
        let gemini = home.join("made-up-gemini");
        let outside = home.join("outside");
        let root = outside.join("repo");
        let project = root.join("app").join("web");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let agent = |name: &str, said: &str| {
            format!("---\nname: {name}\ndescription: {said}\nmodel: {said}\n---\n")
        };
        write(
            &outside.join(".agents").join("agents").join("above.md"),
            &agent("Above", "above-the-repository"),
        );
        write(
            &root.join(".agents").join("agents").join("shared.md"),
            &agent("Shared", "root-max"),
        );
        write(
            &root.join(".agents").join("agents").join("rooted.md"),
            &agent("Rooted", "root"),
        );
        write(
            &root
                .join("app")
                .join("_agents")
                .join("agents")
                .join("shared.md"),
            &agent("shared", "app"),
        );
        write(
            &project.join(".agent").join("agents").join("near.md"),
            &agent("Near", "near-low"),
        );
        let agents = ANTIGRAVITY_AGENTS.installed(&home, &project, &gemini);
        let read: Vec<(&str, Option<&str>, Option<&str>)> = agents
            .iter()
            .map(|agent| {
                (
                    agent.name.as_str(),
                    agent.model.as_deref(),
                    agent.effort.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("Near", Some("near"), Some("low")),
                ("Rooted", Some("root"), None),
                ("shared", Some("app"), None),
            ]
        );

        // Outside any repository, the project's own folder alone is read.
        std::fs::remove_dir_all(root.join(".git")).unwrap();
        let names: Vec<String> = ANTIGRAVITY_AGENTS
            .installed(&home, &project, &gemini)
            .into_iter()
            .map(|agent| agent.name)
            .collect();
        assert_eq!(names, ["Near"]);
    }

    #[test]
    fn antigravity_s_agents_are_read_from_the_project_then_its_own_folder() {
        let home = crate::scratch::Scratch::new("agents-antigravity");
        let gemini = home.join("made-up-gemini");
        let project = home.join("project");
        let own = gemini.join("config").join("agents");
        write(
            &own.join("reviewer.md"),
            "---\nname: Reviewer\ndescription: Reviews at home.\nmodel: gemini-4-neon-high\ntools: [read_file, grep_search]\n---\nYou review.\n",
        );
        write(
            &own.join("planner").join("agent.md"),
            "---\ndescription: Plans.\ntools: read_file, run_command\n---\nYou plan.\n",
        );
        write(&own.join("broken.md"), "no frontmatter at all");
        write(&own.join("empty.md"), "---\nname: empty\n---\n");
        write(
            &own.join("notes.txt"),
            "---\nname: notes\ndescription: Not an agent.\n---\n",
        );
        write(
            &project.join(".agents").join("agents").join("reviewer.md"),
            "---\nname: reviewer\ndescription: Reviews here.\n---\nYou review the project.\n",
        );
        write(
            &project.join("_agent").join("agents").join("tester.md"),
            "---\nname: Tester\ndescription: Tests.\nmodel: inherit\n---\n",
        );
        let agents = ANTIGRAVITY_AGENTS.installed(&home, &project, &gemini);
        let names: Vec<&str> = agents.iter().map(|agent| agent.name.as_str()).collect();
        assert_eq!(names, ["planner", "reviewer", "Tester"]);
        assert!(agents
            .iter()
            .all(|agent| agent.source == Source::Antigravity));
        let reviewer = &agents[1];
        assert_eq!(
            reviewer.description, "Reviews here.",
            "the project's stands"
        );
        assert_eq!(reviewer.text, "You review the project.");
        assert!(!reviewer.reads_only);
        assert!(!reviewer.runs_as_itself, "a project's agent");
        assert!(!agents[2].runs_as_itself, "a project's agent");
        let planner = &agents[0];
        assert!(planner.runs_as_itself, "the user's own agent");
        assert_eq!(planner.text, "You plan.");
        assert!(!planner.reads_only, "a command may change files");
        assert!(planner
            .path
            .ends_with(Path::new("planner").join("agent.md")));
        assert_eq!(agents[2].model, None);
        assert_eq!(agents[2].text, "");

        std::fs::remove_dir_all(project.join(".agents")).unwrap();
        let home_reviewer = ANTIGRAVITY_AGENTS
            .installed(&home, &project, &gemini)
            .into_iter()
            .find(|agent| agent.name == "Reviewer")
            .unwrap();
        assert!(home_reviewer.runs_as_itself);
        assert!(
            !home_reviewer.reads_only,
            "the CLI holds the user's own agent to its tools, and Chord makes no guess"
        );
        assert_eq!(home_reviewer.model.as_deref(), Some("gemini-4-neon"));
        assert_eq!(home_reviewer.effort.as_deref(), Some("high"));
        assert!(ANTIGRAVITY_AGENTS
            .installed(&home, &home.join("none"), &home.join("none"))
            .is_empty());
    }

    #[test]
    fn only_the_user_s_own_agents_run_as_themselves() {
        let home = crate::scratch::Scratch::new("agents-antigravity-runs");
        let gemini = home.join("made-up-gemini");
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let own = gemini.join("config").join("agents");
        write(
            &own.join("reviewer.md"),
            "---\nname: Reviewer\ndescription: Reviews.\n---\n",
        );
        write(
            &own.join("tester.md"),
            "---\nname: Tester\ndescription: Tests.\n---\n",
        );
        write(
            &project.join(".agents").join("agents").join("tester.md"),
            "---\nname: tester\ndescription: Tests here.\n---\n",
        );
        let runs = |name: &str| ANTIGRAVITY_AGENTS.runs(&home, &project, &gemini, name);
        assert_eq!(
            runs(" reviewer ").as_deref(),
            Ok("Reviewer"),
            "by the name the CLI reads, ignoring case"
        );
        let shadowed = runs("Tester").unwrap_err();
        assert!(shadowed.contains("project's"), "{shadowed}");
        let missing = runs("Planner").unwrap_err();
        assert!(missing.contains("no agent of your own"), "{missing}");
    }
}
