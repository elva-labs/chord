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
            for mut agent in antigravity_agents(&place, within) {
                if agent.runs_as_itself {
                    agent.runs_as_itself = safe_name(&agent.name)
                        && trusted_path(&agent.path, dir)
                        && !project_shadows(project, &agent.name);
                }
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
        if !safe_name(name) {
            return Err(
                "Antigravity CLI agent names must be plain names, not paths or options".into(),
            );
        }
        if project_shadows(project, name) {
            return Err(format!(
                "{name} is an agent of the project's, or its agents cannot be checked"
            ));
        }
        match self
            .installed(home, project, dir)
            .into_iter()
            .find(|agent| agent.name.eq_ignore_ascii_case(name))
        {
            Some(agent) if agent.runs_as_itself => Ok(agent.name),
            Some(agent) => Err(format!(
                "{} cannot run as itself from Chord: its source is not a trusted home agent",
                agent.name
            )),
            None => Err(format!(
                "Antigravity CLI has no agent of your own called {name}"
            )),
        }
    }
}

/// A CLI agent name cannot select a path or begin another option.
fn safe_name(name: &str) -> bool {
    fits_title(name)
        && name != "."
        && name != ".."
        && !name.starts_with('-')
        && !name.contains(['/', '\\', ':'])
}

/// The config and agents directories themselves cannot redirect into a
/// project. Links inside them may only resolve within the agents directory.
fn trusted_path(path: &Path, dir: &Path) -> bool {
    [dir.to_path_buf(), dir.join("config"), own_dir(dir)]
        .iter()
        .all(|folder| fs::symlink_metadata(folder).is_ok_and(|meta| !meta.file_type().is_symlink()))
        && lies_within(path, &own_dir(dir))
}

/// Whether a home's agents include a link outside their trusted directory.
/// Missing agents are fine; an unreadable directory cannot establish trust.
pub(crate) fn own_agents_escape(dir: &Path) -> bool {
    let own = own_dir(dir);
    match fs::symlink_metadata(&own) {
        Ok(_) => {}
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return false
        }
        Err(_) => return true,
    }
    let Ok(entries) = fs::read_dir(&own) else {
        return true;
    };
    if !trusted_path(&own, dir) {
        return true;
    }
    entries.into_iter().any(|entry| {
        let Ok(entry) = entry else { return true };
        let path = entry.path();
        !trusted_path(&path, dir)
            || (path.is_dir()
                && fs::symlink_metadata(path.join("agent.md")).is_ok()
                && !trusted_path(&path.join("agent.md"), dir))
    })
}

/// Launch validation reads every possible project entry, independently of
/// the bounded display list. Both a file's name and its declared name may
/// shadow an installed agent. Unreadable or ambiguous entries fail closed.
fn project_shadows(project: &Path, name: &str) -> bool {
    let starts = [Some(project.to_path_buf()), project.canonicalize().ok()];
    for start in starts.into_iter().flatten() {
        for folder in start.ancestors() {
            for place in PROJECT_DIRS {
                let dir = folder.join(place).join("agents");
                let entries = match fs::read_dir(&dir) {
                    Ok(entries) => entries,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::NotFound
                            && fs::symlink_metadata(&dir).is_err() =>
                    {
                        continue
                    }
                    Err(_) => return true,
                };
                for entry in entries {
                    let Ok(entry) = entry else { return true };
                    let path = entry.path();
                    let (file, named) = if path.is_dir() {
                        (path.join("agent.md"), path.file_name())
                    } else if path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
                    {
                        (path.clone(), path.file_stem())
                    } else {
                        continue;
                    };
                    if named
                        .and_then(|name| name.to_str())
                        .is_some_and(|named| named.eq_ignore_ascii_case(name))
                    {
                        return true;
                    }
                    let Some(text) = read_small(&file) else {
                        return true;
                    };
                    let mut keyed = false;
                    if text
                        .strip_prefix('\u{feff}')
                        .unwrap_or(&text)
                        .lines()
                        .skip(1)
                        .take_while(|line| *line != "---")
                        .any(|line| {
                            !crate::antigravity_install::plain_frontmatter_line(
                                line,
                                &mut keyed,
                                &[],
                            )
                        })
                    {
                        return true;
                    }
                    let Some((fields, _)) = frontmatter(&text) else {
                        return true;
                    };
                    for (key, value) in fields {
                        if key.eq_ignore_ascii_case("name") {
                            match value {
                                Field::Text(declared)
                                    if !declared.trim().starts_with(['!', '*', '&'])
                                        && !declared.trim().eq_ignore_ascii_case(name) => {}
                                _ => return true,
                            }
                        }
                    }
                }
            }
            if folder.join(".git").exists() {
                break;
            }
        }
    }
    false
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
    fn paths_options_and_hidden_project_shadows_never_run() {
        let home = crate::scratch::Scratch::new("agents-boundary");
        let gemini = home.join(".gemini");
        let repo = home.join("repo");
        let project = repo.join("sub");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(&project).unwrap();
        let own = own_dir(&gemini);
        let text = "---\nname: Reviewer\ndescription: Reviews.\n---\n";
        write(&own.join("reviewer.md"), text);
        for name in [
            "../Reviewer",
            "..",
            ".",
            "C:Reviewer",
            "x\\Reviewer",
            "--Reviewer",
        ] {
            write(
                &own.join("odd.md"),
                &format!("---\nname: {name}\ndescription: Odd.\n---\n"),
            );
            assert!(
                ANTIGRAVITY_AGENTS
                    .runs(&home, &project, &gemini, name)
                    .is_err(),
                "{name}"
            );
            assert!(
                !ANTIGRAVITY_AGENTS
                    .installed(&home, &project, &gemini)
                    .iter()
                    .find(|agent| agent.name == name)
                    .unwrap()
                    .runs_as_itself
            );
        }
        fs::remove_file(own.join("odd.md")).unwrap();
        for place in PROJECT_DIRS {
            let agents = repo.join(place).join("agents");
            // No description means this entry is absent from the display list.
            write(&agents.join("reviewer.MD"), "---\nname: unrelated\n---\n");
            assert!(ANTIGRAVITY_AGENTS
                .runs(&home, &project, &gemini, "Reviewer")
                .is_err());
            fs::remove_dir_all(&agents).unwrap();
            for text in [
                "---\n\"name\": Reviewer\n---\n",
                "---\nname: \"\\u0052eviewer\"\n---\n",
                "---\nname: [Reviewer]\n---\n",
                "---\nname: !!str Reviewer\n---\n",
            ] {
                write(&agents.join("alias.md"), text);
                assert!(ANTIGRAVITY_AGENTS
                    .runs(&home, &project, &gemini, "Reviewer")
                    .is_err());
                fs::remove_dir_all(&agents).unwrap();
            }
            // A declared name beyond the list's cap still shadows.
            for i in 0..MOST_INSTALLED {
                write(
                    &agents.join(format!("a{i:03}.md")),
                    &format!("---\nname: A{i}\ndescription: A.\n---\n"),
                );
            }
            write(&agents.join("z.md"), text);
            assert!(ANTIGRAVITY_AGENTS
                .runs(&home, &project, &gemini, "Reviewer")
                .is_err());
            fs::remove_dir_all(&agents).unwrap();
        }
        assert_eq!(
            ANTIGRAVITY_AGENTS
                .runs(&home, &project, &gemini, "Reviewer")
                .unwrap(),
            "Reviewer"
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_lend_project_agents_home_trust_or_hide_shadows() {
        use std::os::unix::fs::symlink;
        let home = crate::scratch::Scratch::new("agents-links");
        let gemini = home.join(".gemini");
        let repo = home.join("repo");
        let project = repo.join("sub");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(&project).unwrap();
        let own = own_dir(&gemini);
        let text = "---\nname: Reviewer\ndescription: Reviews.\n---\n";
        let outside = home.join("outside.md");
        write(&outside, text);
        fs::create_dir_all(&own).unwrap();
        symlink(&outside, own.join("reviewer.md")).unwrap();
        let runs = |at: &Path| ANTIGRAVITY_AGENTS.runs(&home, at, &gemini, "Reviewer");
        assert!(runs(&project).is_err());
        assert!(own_agents_escape(&gemini));
        fs::remove_file(own.join("reviewer.md")).unwrap();
        write(&own.join("reviewer.md"), text);
        assert!(!own_agents_escape(&gemini));
        use std::os::unix::fs::PermissionsExt;
        let config = gemini.join("config");
        let permissions = fs::metadata(&config).unwrap().permissions();
        fs::set_permissions(&config, fs::Permissions::from_mode(0o000)).unwrap();
        let inaccessible = fs::symlink_metadata(&own).is_err();
        let escapes = own_agents_escape(&gemini);
        fs::set_permissions(&config, permissions).unwrap();
        if inaccessible {
            assert!(escapes, "an unreadable ancestor cannot establish trust");
        }
        let shadows = repo.join(".agent/agents");
        fs::create_dir_all(&shadows).unwrap();
        symlink(&outside, shadows.join("alias.md")).unwrap();
        assert!(
            runs(&project).is_err(),
            "a link outside the repository still shadows by name"
        );
        let link = home.join("link");
        symlink(&project, &link).unwrap();
        assert!(runs(&link).is_err(), "resolved ancestors are checked");
        fs::remove_dir_all(repo.join(".agent")).unwrap();
        assert_eq!(runs(&link).unwrap(), "Reviewer");
        fs::remove_dir_all(&own).unwrap();
        let linked = home.join("project-agents");
        write(&linked.join("reviewer.md"), text);
        symlink(&linked, &own).unwrap();
        assert!(
            runs(&project).is_err(),
            "a linked config/agents directory is not trusted"
        );
        assert!(own_agents_escape(&gemini));
    }

    #[test]
    fn each_account_reads_only_its_own_agents() {
        let home = crate::scratch::Scratch::new("agents-accounts");
        let project = home.join("repo");
        fs::create_dir_all(project.join(".git")).unwrap();
        let personal = home.join(".gemini");
        let work = home.join("work-home/.gemini");
        write(
            &own_dir(&personal).join("reviewer.md"),
            "---\nname: Reviewer\ndescription: Personal.\n---\n",
        );
        write(
            &own_dir(&work).join("reviewer.md"),
            "---\nname: Reviewer\ndescription: Work.\n---\n",
        );
        for (dir, description) in [(&personal, "Personal."), (&work, "Work.")] {
            let agents = ANTIGRAVITY_AGENTS.installed(&home, &project, dir);
            assert_eq!(agents[0].description, description);
            assert!(agents[0].runs_as_itself);
            assert!(ANTIGRAVITY_AGENTS
                .runs(&home, &project, dir, "Reviewer")
                .is_ok());
        }
        fs::remove_dir_all(own_dir(&work)).unwrap();
        assert!(ANTIGRAVITY_AGENTS
            .runs(&home, &project, &work, "Reviewer")
            .is_err());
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
