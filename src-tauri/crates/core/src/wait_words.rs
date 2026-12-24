//! What a session waits for, worded as the window's ask card words it, for
//! a machine with no window. The window words its own sessions; the two are
//! held equal by `tests/fixtures/wait-lines.json`, which both read.
//!
//! The tools of Chord's own MCP server are named here as any other
//! server's are, where the window says what each does: an agent on a
//! machine with no window has none that ask.

use chord_link::wait_line::WaitLine;
use serde_json::Value;

use crate::integrated::{Event, ToolKind};

/// The line for a request the agent waits on. `kind` is the kind of the
/// tool call that asks, none where that is not known, `plan` whether that
/// call proposes the agent's plan, and `root` the folder the session works
/// in, from which a path in it is named.
pub fn line(
    asked: &Event,
    kind: Option<ToolKind>,
    plan: bool,
    root: Option<&str>,
) -> Option<WaitLine> {
    match asked {
        Event::QuestionAsked { questions, .. } => WaitLine::of(&questions.first()?.question),
        Event::PermissionAsked {
            tool,
            page: Some(_),
            ..
        } => WaitLine::of(&match tool.trim() {
            "" => "Asks you to open a page for an MCP server".to_string(),
            server => format!("Asks you to open a page for the {server} MCP server"),
        }),
        Event::PermissionAsked {
            tool, input, path, ..
        } => {
            let path = path.as_deref();
            WaitLine::of(&format!(
                "Wants to {}",
                wants(tool, input, path, kind, plan, root)
            ))
        }
        _ => None,
    }
}

fn wants(
    tool: &str,
    input: &Value,
    said: Option<&str>,
    kind: Option<ToolKind>,
    plan: bool,
    root: Option<&str>,
) -> String {
    if plan {
        return "go ahead with the plan".into();
    }
    if let Some((server, tool)) = mcp_name(tool) {
        let server = if server == "chord" { "Chord" } else { server };
        return format!("use {server}'s {tool}");
    }
    if let Some(command) = field(input, "command") {
        match kind {
            Some(ToolKind::Command) => return format!("run {command}"),
            None => return format!("use {tool} to run {command}"),
            _ => {}
        }
    }
    let path = first_path(input, said).map(|path| from_root(path, root));
    let changes = input["changes"].as_array().map_or(0, Vec::len);
    let old = input.get("old_string").is_some();
    let content = input.get("content").is_some();
    if kind == Some(ToolKind::Edit) || (kind.is_none() && (changes > 0 || old || content)) {
        let verb = if content && !old { "write" } else { "edit" };
        return match path {
            None => verb.into(),
            Some(path) if changes > 1 => format!("{verb} {path} and {} more", changes - 1),
            Some(path) => format!("{verb} {path}"),
        };
    }
    if let (Some(ToolKind::Read), Some(path)) = (kind, path) {
        return format!("read {path}");
    }
    if matches!(kind, None | Some(ToolKind::Web)) {
        if let Some(url) = field(input, "url") {
            return format!("fetch {url}");
        }
    }
    if kind == Some(ToolKind::Web) {
        if let Some(query) = field(input, "query") {
            return format!("search the web for {query}");
        }
    }
    if kind == Some(ToolKind::Agent) {
        let about = field(input, "description")
            .map(str::to_string)
            .or_else(|| field(input, "prompt").map(first_line));
        return match about {
            Some(about) => format!("start a subagent for {about}"),
            None => "start a subagent for".into(),
        };
    }
    match path {
        Some(path) => format!("use {tool} on {path}"),
        None => format!("use {tool}"),
    }
}

/// An MCP tool's name split into the server and the tool.
fn mcp_name(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("mcp__")?;
    let at = rest.char_indices().skip(1).map(|(at, _)| at);
    at.filter(|at| rest[*at..].starts_with("__") && rest.len() > at + 2)
        .map(|at| (&rest[..at], &rest[at + 2..]))
        .next()
}

fn field<'a>(input: &'a Value, name: &str) -> Option<&'a str> {
    input
        .get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

/// The first path a request names: a field of its own, a change it lists,
/// the folder it runs in, or the place the core says it is for.
fn first_path<'a>(input: &'a Value, said: Option<&'a str>) -> Option<&'a str> {
    let changes = || input["changes"].as_array().into_iter().flatten();
    ["file_path", "notebook_path", "path"]
        .into_iter()
        .find_map(|name| field(input, name))
        .or_else(|| changes().next().and_then(|change| field(change, "path")))
        .or_else(|| field(input, "cwd"))
        .or_else(|| {
            changes()
                .find_map(|change| field(change, "path").or_else(|| field(change, "move_path")))
        })
        .or_else(|| said.filter(|path| reads_as_path(path)))
}

fn reads_as_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    let drive = bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    text.starts_with(['/', '~'])
        || matches!(text, "." | "..")
        || text.starts_with("./")
        || text.starts_with("../")
        || drive
}

/// A path named from `root` where it says plainly that it is in it, and
/// whole otherwise.
fn from_root<'a>(path: &'a str, root: Option<&str>) -> &'a str {
    let inside = root
        .map(|root| root.trim_end_matches(['/', '\\']))
        .filter(|root| !root.is_empty())
        .and_then(|root| path.strip_prefix(root))
        .and_then(|rest| rest.strip_prefix(['/', '\\']));
    match inside {
        Some(rest)
            if rest
                .split(['/', '\\'])
                .all(|part| !matches!(part, "" | "." | "..")) =>
        {
            rest
        }
        _ => path,
    }
}

fn first_line(text: &str) -> String {
    match text.split_once('\n') {
        Some((line, _)) => format!("{line} …"),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrated::Question;

    const LINES: &str = include_str!("../../../../tests/fixtures/wait-lines.json");

    fn kind(name: &str) -> ToolKind {
        match name {
            "command" => ToolKind::Command,
            "edit" => ToolKind::Edit,
            "read" => ToolKind::Read,
            "web" => ToolKind::Web,
            "agent" => ToolKind::Agent,
            "mcp" => ToolKind::Mcp,
            other => panic!("no kind {other}"),
        }
    }

    fn said(value: &Value) -> Option<String> {
        value.as_str().map(str::to_string)
    }

    #[test]
    fn each_request_is_worded_as_the_window_words_it() {
        let cases: Vec<Value> = serde_json::from_str(LINES).unwrap();
        assert!(cases.len() > 15);
        for case in cases {
            let asked = match case.get("question") {
                Some(question) => Event::QuestionAsked {
                    request: "q".into(),
                    call: None,
                    parent: None,
                    questions: vec![Question {
                        header: None,
                        question: said(question).unwrap(),
                        options: vec![],
                        multiple: false,
                        secret: false,
                        other: true,
                        optional: false,
                    }],
                    before_restart: false,
                    mark: None,
                },
                None => Event::PermissionAsked {
                    review: None,
                    request: "p".into(),
                    call: None,
                    parent: None,
                    tool: said(&case["tool"]).unwrap(),
                    requested: None,
                    input: case["input"].clone(),
                    truncated: false,
                    description: None,
                    path: said(&case["path"]),
                    reads_only: false,
                    choices: vec![],
                    page: said(&case["page"]),
                    before_restart: false,
                    mark: None,
                },
            };
            let line = line(
                &asked,
                case["kind"].as_str().map(kind),
                case["plan"] == true,
                Some("/work/chord"),
            );
            assert_eq!(
                line.as_ref().map(WaitLine::as_str),
                case["line"].as_str(),
                "{case}"
            );
        }
    }
}
