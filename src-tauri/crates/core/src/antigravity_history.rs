//! What an Antigravity CLI conversation said and did before, read from the
//! readable record it keeps beside its own.
//!
//! Antigravity CLI keeps each conversation's state in a database of steps
//! as protobuf, which is not for Chord to read, and writes beside it a
//! readable record, `transcript.jsonl`, one JSON line per step: its
//! `step_index`, `source`, `type`, `status` and `created_at`, its `content`,
//! and on the model's steps the `model`, its `thinking` and the
//! `tool_calls` it made, each a `name` and `args`. The user's words are
//! wrapped in a `<USER_REQUEST>` element among others the CLI adds. A step
//! of the model's of type `GENERIC` is the result of a call, and results
//! come in the order the calls were made, which is how each is matched to
//! its call: no step names the call it answers. A result whose status is
//! `RUNNING` is of a call still under way, which stays open. A step whose
//! `truncated_fields` names its `content` holds only the head of it, and
//! the whole is read from the same step in `transcript_full.jsonl` beside
//! it; where that cannot be found, a result says it was cut short.
//!
//! The same record says how the conversation stands for taking it up
//! again: the tokens each of the model's steps read and wrote, when it last
//! rested, how it began and its last exchanges.
//!
//! The format is the CLI's own and not promised, so it is read as the other
//! records are: a step of a kind not known here is passed over, a line too
//! long is passed over without being held, only the end of a very long
//! record is read, and nothing past the file's length when it was opened
//! is read, so a record that grows meanwhile never holds the reader. A line
//! that does not read as JSON is skipped and counted, and the history then
//! begins with a notice of how many; the last line of a record still being
//! written, which has no end yet, is not counted.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{json, Value};

use crate::claude_history::{
    last_exchanges, lines, millis, Quoted, Span, Standing, HEAD_KEEP, TAIL_KEEP,
};
use crate::integrated::{Event, History, MessageState, NoticeLevel, Outcome, Said, ToolKind};

/// The record beside the readable one that holds every step's content
/// whole.
const FULL: &str = "transcript_full.jsonl";
/// The element the CLI wraps the user's own words in.
const REQUEST_OPEN: &str = "<USER_REQUEST>";
const REQUEST_CLOSE: &str = "</USER_REQUEST>";
/// The lines the CLI puts at the head of a call's result to say when it
/// ran, which are not the call's output.
const RESULT_HEADS: [&str; 2] = ["Created At:", "Completed At:"];

/// What sort of tool a call of Antigravity CLI's is, by its name.
pub(crate) fn tool_kind(name: &str) -> ToolKind {
    match name {
        "run_command" | "send_command_input" | "read_terminal" => ToolKind::Command,
        "write_file"
        | "write_to_file"
        | "edit_file"
        | "replace_file_content"
        | "multi_replace_file_content"
        | "delete_file" => ToolKind::Edit,
        "read_file" | "view_file" | "view_file_outline" | "view_code_item" => ToolKind::Read,
        "grep_search" | "find_by_name" | "list_dir" | "codebase_search" => ToolKind::Search,
        "read_url_content" | "search_web" | "view_web_document_content_chunk" => ToolKind::Web,
        "invoke_subagent" => ToolKind::Agent,
        "call_mcp_tool" => ToolKind::Mcp,
        name if name.starts_with("mcp_") => ToolKind::Mcp,
        _ => ToolKind::Other,
    }
}

/// A call of an MCP server's tool by the name Chord gives such a call of
/// any harness, `mcp__<server>__<tool>`, with the arguments the tool itself
/// was given. `agy` loads a server of its configuration lazily, Chord's
/// among them: the model reads the tool's schema with `read_file`, which is
/// no call of the tool, and then calls `call_mcp_tool`, whose arguments
/// name the server and the tool and hold the tool's own under `Arguments`.
/// A tool of a server given to a conversation is called by its own name,
/// `mcp_<server>_<tool>`; as a server's name may hold an underscore, that
/// says where the server ends only for a tool of Chord's own server. None
/// for any other call, which keeps the name `agy` gives it.
pub(crate) fn mcp_call(
    registry: &crate::adapter::Registry,
    name: &str,
    args: &Value,
) -> Option<(String, Value)> {
    if name == crate::antigravity_install::CALL_TOOL {
        through_call(args)
    } else {
        given_call(registry, name, args)
    }
}

/// A call of an MCP server's tool as a permission request shows it, by the
/// name [`mcp_call`] gives it, where the call is unambiguous; None where it
/// is shown as `agy` gives it. `home` is the core's home where it allows
/// Chord's own tools, and `folder` the resolved folder the session runs
/// in.
///
/// A call of `call_mcp_tool` is renamed where its input names the server
/// and the tool as plain names, [`plain_names`] says which, holds the
/// tool's own arguments under `Arguments` as an object or not at all, and
/// every key of it is ASCII and none but the three is one of them in
/// another case. A server named `chord`, in any case, is renamed only where
/// it is `chord` and Chord's own, as
/// [`crate::antigravity_install::own_server`] judges it. What is shown is
/// the tool's arguments, with the input's other keys under [`BESIDE`],
/// unless an argument has that name.
///
/// A call by a tool's own name, `mcp_<server>_<tool>`, is shown as `agy`
/// gives it, `mcp_chord_<tool>` among them. The request does not say
/// which server the tool is of, and the servers `agy` loaded when the
/// conversation started come from more places than Chord can read: the
/// home's and the folders' servers files as they were then, plugins,
/// whose servers are named `<plugin>_<server>`, and custom agents. So a
/// server `chord_browser` with a tool `click` could be the one called.
pub(crate) fn asked_call(
    home: Option<&Path>,
    name: &str,
    args: &Value,
    folder: &Path,
) -> Option<(String, Value)> {
    let own_server = crate::adapter::SERVER_NAME;
    if name != crate::antigravity_install::CALL_TOOL {
        return None;
    }
    const NAMING: [&str; 3] = ["ServerName", "ToolName", "Arguments"];
    let input = args.as_object()?;
    let server = input.get("ServerName")?.as_str()?;
    let tool = input.get("ToolName")?.as_str()?;
    let shown_name = plain_names(server, tool)?;
    if server.eq_ignore_ascii_case(own_server)
        && (server != own_server
            || !crate::antigravity_install::own_server(home?, &[folder.to_path_buf()]))
    {
        return None;
    }
    let mut shown = match input.get("Arguments") {
        None => serde_json::Map::new(),
        Some(Value::Object(arguments)) => arguments.clone(),
        Some(_) => return None,
    };
    let mut beside = serde_json::Map::new();
    for (key, value) in input {
        if !key.is_ascii() {
            return None;
        }
        if NAMING.contains(&key.as_str()) {
            continue;
        }
        if NAMING.iter().any(|naming| naming.eq_ignore_ascii_case(key)) {
            return None;
        }
        beside.insert(key.clone(), value.clone());
    }
    if !beside.is_empty()
        && shown
            .insert(BESIDE.to_string(), Value::Object(beside))
            .is_some()
    {
        return None;
    }
    Some((shown_name, Value::Object(shown)))
}

/// The key a renamed request shows the keys of a `call_mcp_tool` input
/// under that are beside the server, the tool and its arguments, which
/// `agy` reads and the tool is not given.
pub(crate) const BESIDE: &str = "not given to the tool";

/// The name `mcp__<server>__<tool>` where it can be read back as this
/// server and this tool alone, and is shown whole: both are made of ASCII
/// letters, digits, `_`, `.` and `-`, neither is empty, holds `__` or
/// begins or ends with `_`, and the name is no longer than a shown tool's
/// name is kept. None otherwise.
fn plain_names(server: &str, tool: &str) -> Option<String> {
    let plain = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
            && !part.contains("__")
            && !part.starts_with('_')
            && !part.ends_with('_')
    };
    let name = format!("mcp__{server}__{tool}");
    (plain(server) && plain(tool) && name.len() <= crate::transcripts::TITLE_MAX_CHARS)
        .then_some(name)
}

/// A call of `call_mcp_tool`, whose arguments name the server and the tool
/// and hold the tool's own under `Arguments`: an object, else text that
/// holds one, as a model may write it. Any other value is the tool's input
/// under `input`, as the window reads a call's input that is no object.
fn through_call(args: &Value) -> Option<(String, Value)> {
    let server = args["ServerName"]
        .as_str()
        .filter(|name| !name.is_empty())?;
    let tool = args["ToolName"].as_str().filter(|name| !name.is_empty())?;
    let arguments = match &args["Arguments"] {
        Value::Null => json!({}),
        Value::Object(_) => args["Arguments"].clone(),
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(parsed @ Value::Object(_)) => parsed,
            _ => json!({ "input": text }),
        },
        other => json!({ "input": other }),
    };
    Some((format!("mcp__{server}__{tool}"), arguments))
}

/// A call of a tool of a server given to a conversation, by its own name.
fn given_call(
    registry: &crate::adapter::Registry,
    name: &str,
    args: &Value,
) -> Option<(String, Value)> {
    let server = crate::adapter::SERVER_NAME;
    let tool = name
        .strip_prefix("mcp_")?
        .strip_prefix(server)?
        .strip_prefix('_')?;
    own_tool(registry, tool).then(|| (format!("mcp__{server}__{tool}"), args.clone()))
}

/// Whether Chord's own server has a tool of this name.
fn own_tool(registry: &crate::adapter::Registry, tool: &str) -> bool {
    use crate::show::{BROWSER_TOOLS, CONDUCT_TOOLS, CONTAINED_TOOLS, LEAD_TOOLS, SETTINGS_TOOLS};
    [
        CONTAINED_TOOLS,
        LEAD_TOOLS,
        CONDUCT_TOOLS,
        BROWSER_TOOLS,
        SETTINGS_TOOLS,
    ]
    .iter()
    .any(|tools| tools.contains(&tool))
        || crate::mcp::tools(registry)
            .iter()
            .any(|listed| listed["name"] == tool)
}

/// The user's words in a prompt: what the request element holds, else the
/// whole of it.
fn request(content: &str) -> String {
    let inner = content
        .find(REQUEST_OPEN)
        .map(|at| &content[at + REQUEST_OPEN.len()..])
        .map(|rest| rest.find(REQUEST_CLOSE).map_or(rest, |end| &rest[..end]))
        .unwrap_or(content);
    inner.trim().to_string()
}

/// A call's result without the lines the CLI heads it with.
fn result(content: &str) -> String {
    let mut rest = content;
    while let Some(line) = rest.lines().next() {
        if !RESULT_HEADS
            .iter()
            .any(|head| line.trim_start().starts_with(head))
        {
            break;
        }
        rest = rest[line.len()..].trim_start_matches(['\r', '\n']);
    }
    rest.to_string()
}

/// The turn being read.
struct Turn {
    harness_command: bool,
    /// The item of its start.
    start: usize,
    /// Whether a model has been named on its start.
    model: bool,
    /// Its calls with no result yet, oldest first.
    open: VecDeque<String>,
    /// Its last step ended it: the model answered with no call to wait on,
    /// or it failed.
    over: bool,
    /// Why it failed, where it did.
    failed: Option<String>,
}

struct Reader {
    registry: crate::adapter::Registry,
    items: Vec<Said>,
    /// When the step being read happened.
    at: u64,
    turn: Option<Turn>,
    /// How many lines did not read as JSON.
    broken: u64,
    /// Whether the last line read did not.
    last_broken: bool,
    /// The index, step type, and timestamp of the step being read where its
    /// content was cut short.
    cut_step: Option<(u64, String, String)>,
    /// Each item made from content cut short, by its step's index, type,
    /// and timestamp.
    cut: Vec<(u64, String, String, usize)>,
}

impl Reader {
    fn new(registry: &crate::adapter::Registry) -> Self {
        Reader {
            registry: registry.clone(),
            items: Vec::new(),
            at: 0,
            turn: None,
            broken: 0,
            last_broken: false,
            cut_step: None,
            cut: Vec::new(),
        }
    }

    /// Pushes the item the step's content became, marked where the content
    /// was cut short.
    fn push_content(&mut self, event: Event) {
        if let Some((step, kind, created_at)) = &self.cut_step {
            self.cut
                .push((*step, kind.clone(), created_at.clone(), self.items.len()));
        }
        self.push(event);
    }

    fn push(&mut self, event: Event) {
        self.items.push(Said {
            at: self.at,
            model: None,
            event: crate::acp::commands::keep(event),
        });
    }

    fn begin(&mut self, messages: Vec<String>) {
        self.end();
        let start = self.items.len();
        self.push(Event::TurnStarted { messages });
        self.turn = Some(Turn {
            harness_command: false,
            start,
            model: false,
            open: VecDeque::new(),
            over: false,
            failed: None,
        });
    }

    /// Ends the turn being read: a call it left with no result failed.
    fn end(&mut self) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        for call in turn.open {
            self.push(Event::ToolFinished {
                call,
                parent: None,
                output: String::new(),
                error: true,
                truncated: false,
                changes: vec![],
            });
        }
        self.push(Event::TurnEnded {
            outcome: if turn.failed.is_some() {
                Outcome::Failed
            } else {
                Outcome::Done
            },
            error: turn.failed,
            total_cost_usd: None,
            duration_ms: None,
            usage: None,
            activity: None,
        });
    }

    fn line(&mut self, line: &[u8]) {
        let Ok(step) = serde_json::from_slice::<Value>(line) else {
            self.broken += 1;
            self.last_broken = true;
            return;
        };
        self.last_broken = false;
        if let Some(at) = step["created_at"].as_str().and_then(millis) {
            self.at = at;
        }
        let index = step["step_index"]
            .as_u64()
            .map_or_else(|| format!("at-{}", self.items.len()), |i| i.to_string());
        let content = step["content"].as_str().unwrap_or_default();
        self.cut_step = step["truncated_fields"]
            .as_array()
            .is_some_and(|fields| fields.iter().any(|field| field == "content"))
            .then(|| {
                Some((
                    step["step_index"].as_u64()?,
                    step["type"].as_str()?.to_string(),
                    step["created_at"].as_str().unwrap_or_default().to_string(),
                ))
            })
            .flatten();
        let error = failed(&step);
        match step["type"].as_str() {
            Some("USER_INPUT") => self.prompt(&index, content),
            Some("PLANNER_RESPONSE") => self.response(&step, &index, content, error),
            Some("GENERIC") if step["status"] == "RUNNING" => {}
            Some("GENERIC") => self.finished(content, error),
            Some("ERROR_MESSAGE") => {
                let why = step["error"].as_str().unwrap_or(content).trim().to_string();
                if let Some(turn) = &mut self.turn {
                    turn.failed = Some(why);
                    turn.over = true;
                }
            }
            _ => {}
        }
    }

    /// A prompt of the user's begins a turn.
    fn prompt(&mut self, index: &str, content: &str) {
        let text = request(content);
        if text.is_empty() {
            self.begin(Vec::new());
            return;
        }
        let id = format!("step-{index}");
        let harness_command = text.trim_start().starts_with('/');
        self.end();
        self.push_content(Event::Message {
            author: None,
            sender: None,
            message: id.clone(),
            state: MessageState::Sent,
            error: None,
            text: Some(text),
            images: vec![],
            goal: false,
            by: None,
            written: None,
            waits: None,
        });
        self.begin(vec![id]);
        if let Some(turn) = &mut self.turn {
            turn.harness_command = harness_command;
        }
    }

    /// What the model said, thought and called in one step.
    fn response(&mut self, step: &Value, index: &str, content: &str, error: bool) {
        if self.turn.is_none() {
            self.begin(Vec::new());
        }
        let model = step["model"].as_str().filter(|model| !model.is_empty());
        if let (Some(turn), Some(model)) = (&mut self.turn, model) {
            if !turn.model {
                turn.model = true;
                self.items[turn.start].model = Some(model.to_string());
            }
        }
        if let Some(thinking) = step["thinking"].as_str().filter(|t| !t.trim().is_empty()) {
            self.push(Event::Thinking {
                block: format!("step-{index}#thinking"),
                parent: None,
                text: thinking.to_string(),
                done: true,
            });
        }
        if !content.trim().is_empty() {
            self.push_content(Event::Text {
                complete_reply: true,
                may_offer_command: !error
                    && !crate::integrated::error_reply(step)
                    && step["source"] == "MODEL"
                    && step["status"] == "DONE"
                    && !step["truncated_fields"]
                        .as_array()
                        .is_some_and(|fields| fields.iter().any(|field| field == "content"))
                    && self.turn.as_ref().is_some_and(|t| !t.harness_command)
                    && !content.trim_start().starts_with('\u{26a0}'),
                block: format!("step-{index}#text"),
                parent: None,
                text: content.to_string(),
                done: true,
            });
        }
        let mut called = Vec::new();
        for (at, call) in step["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let Some(name) = call["name"].as_str().filter(|name| !name.is_empty()) else {
                continue;
            };
            let id = format!("step-{index}#{at}");
            let kind = tool_kind(name);
            let (name, input) = mcp_call(&self.registry, name, &call["args"])
                .unwrap_or_else(|| (name.to_string(), call["args"].clone()));
            self.push(Event::ToolStarted {
                call: id.clone(),
                parent: None,
                name,
                kind,
            });
            self.push(Event::ToolInput {
                call: id.clone(),
                parent: None,
                delta: None,
                input: Some(input),
                truncated: false,
            });
            called.push(id);
        }
        if let Some(turn) = &mut self.turn {
            turn.over = called.is_empty() || error;
            turn.open.extend(called);
            if error {
                let why = step["error"].as_str().unwrap_or(content).trim().to_string();
                turn.failed = Some(why);
            }
        }
    }

    /// The result of the oldest call of the turn still waiting on one.
    fn finished(&mut self, content: &str, error: bool) {
        let Some(call) = self.turn.as_mut().and_then(|turn| turn.open.pop_front()) else {
            return;
        };
        let truncated = self.cut_step.is_some();
        self.push_content(Event::ToolFinished {
            call,
            parent: None,
            output: result(content),
            error,
            truncated,
            changes: vec![],
        });
    }

    /// Puts the whole content of each step that was cut short, from the
    /// record at `full`, in the item it became when step index, step type,
    /// and timestamp all agree. One not found or mismatched there stays as
    /// it was, so a rewritten transcript never splices stale content from an
    /// older full record.
    fn fill(&mut self, full: &Path) {
        if self.cut.is_empty() {
            return;
        }
        let whole = whole_steps(full, &self.cut);
        // Insert notices from the end so earlier item indices stay valid.
        for (index, kind, created_at, at) in std::mem::take(&mut self.cut).into_iter().rev() {
            let Some(content) = whole.get(&(index, kind, created_at)) else {
                let item = &self.items[at];
                if matches!(&item.event, Event::Message { text: Some(text), .. } if crate::acp::commands::headed(text))
                {
                    self.items.insert(at, Said {
                        at: item.at,
                        model: None,
                        event: Event::Notice {
                            level: NoticeLevel::Warning,
                            message: "The agent’s transcript cut this message short. Only the available text is shown.".into(),
                            reviewer_outage: None,
                        },
                    });
                }
                continue;
            };
            let said = &mut self.items[at];
            match &mut said.event {
                Event::Message {
                    text: Some(text), ..
                } => *text = request(content),
                Event::Text { text, .. } => *text = content.clone(),
                Event::ToolFinished {
                    output, truncated, ..
                } => {
                    *output = result(content);
                    *truncated = false;
                }
                _ => continue,
            }
            said.event = crate::acp::commands::keep(said.event.clone());
        }
    }

    /// The history: the last turn left open unless its last step ended
    /// it, a time for each item, no more than it may hold, and a notice
    /// first of the lines that could not be read.
    fn finish(mut self, fallback: u64, cut: bool) -> History {
        if self.turn.as_ref().is_some_and(|turn| turn.over) {
            self.end();
        }
        let first = self
            .items
            .iter()
            .map(|said| said.at)
            .find(|at| *at > 0)
            .unwrap_or(fallback);
        for said in &mut self.items {
            if said.at == 0 {
                said.at = first;
            }
        }
        let mut history = History {
            items: crate::acp::commands::restore(self.items),
            cut,
        };
        history.keep_within();
        if self.broken > 0 {
            let lines = if self.broken == 1 { "line" } else { "lines" };
            history.items.insert(
                0,
                Said {
                    at: history.items.first().map_or(first, |said| said.at),
                    model: None,
                    event: Event::Notice {
                        reviewer_outage: None,
                        level: NoticeLevel::Warning,
                        message: format!(
                            "{} {lines} of Antigravity CLI's record of this conversation could not be read and {} left out.",
                            self.broken,
                            if self.broken == 1 { "is" } else { "are" }
                        ),
                    },
                },
            );
        }
        history
    }
}

/// Whether the byte before `end` in the file is the end of a line.
fn ends_a_line(path: &Path, end: u64) -> bool {
    let Some(last) = end.checked_sub(1) else {
        return true;
    };
    let mut byte = [0u8];
    std::fs::File::open(path)
        .and_then(|mut file| {
            file.seek(SeekFrom::Start(last))?;
            file.read_exact(&mut byte)
        })
        .is_ok_and(|()| byte[0] == b'\n')
}

#[cfg(test)]
pub(crate) fn test_read(path: &Path) -> History {
    read(crate::adapter::test_registry(), path)
}

#[cfg(test)]
pub(crate) fn test_mcp_call(name: &str, args: &Value) -> Option<(String, Value)> {
    mcp_call(crate::adapter::test_registry(), name, args)
}

/// What one record says was said and done. Empty where it cannot be read.
pub fn read(registry: &crate::adapter::Registry, path: &Path) -> History {
    try_read(registry, path).unwrap_or_default()
}

pub(crate) fn try_read(
    registry: &crate::adapter::Registry,
    path: &Path,
) -> Result<History, String> {
    let mut reader = Reader::new(registry);
    let span = lines(path, None, |line| reader.line(line))
        .ok_or("Could not read the Antigravity CLI transcript.")?;
    if reader.last_broken && !ends_a_line(path, span.end) {
        reader.broken -= 1;
    }
    reader.fill(&path.with_file_name(FULL));
    let fallback = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis() as u64);
    Ok(reader.finish(fallback, span.start > 0))
}

/// The record beside the readable one that a briefing names, where it is
/// there, since it holds every step whole: a detail is searched for there.
/// The readable record otherwise.
pub fn searched(path: &Path) -> std::path::PathBuf {
    let full = path.with_file_name(FULL);
    if full.is_file() {
        full
    } else {
        path.to_path_buf()
    }
}

/// How the conversation stands at the end of its record: the tokens of
/// context its last request held, by the counts the CLI wrote on the last
/// of the model's steps that has them, and when its last request ended.
/// None where the end of the record holds no such step.
///
/// A step of the model's counts the tokens it read fresh, those it read
/// from the cache and those it wrote, and all of them are the context the
/// next request reads. A step's time is when it began, and the CLI writes
/// the model's step once it has its counts, so the conversation rested
/// from the later of the last step's time and the record's own last change.
/// The record says nothing of how long the cache lasts, so an hour is
/// taken, the reading that keeps context where in doubt. What the records
/// show agrees with it: a conversation of 205k tokens taken up after 2.8
/// hours read nothing from the cache, and conversations taken up after 23
/// to 32 minutes still read from it. It says nothing of a compaction
/// either, which the next request's counts take in.
pub fn standing(path: &Path) -> Option<Standing> {
    let meta = std::fs::metadata(path).ok()?;
    let span = Span {
        start: meta.len().saturating_sub(TAIL_KEEP),
        end: meta.len(),
    };
    let mut context = None;
    let mut at = None;
    lines(path, Some(span), |line| {
        let Ok(step) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if let Some(time) = step["created_at"].as_str().and_then(millis) {
            at = Some(at.map_or(time, |at: u64| at.max(time)));
        }
        if step["type"] == "PLANNER_RESPONSE" {
            let counts = ["input_tokens", "cache_read_tokens", "output_tokens"]
                .map(|count| step[count].as_u64());
            if counts.iter().any(Option::is_some) {
                context = Some(counts.iter().flatten().sum::<u64>());
            }
        }
    });
    let changed = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| since.as_millis() as u64);
    Some(Standing {
        context: context?,
        at: at.max(changed)?,
        hour: true,
    })
}

/// Whether a step failed: a model response the CLI marks errored, such as
/// one a safety filter blocked half-written.
fn failed(step: &Value) -> bool {
    step["status"] == "ERROR" || step["error"].is_string()
}

/// What a step says, when it is the user's words or the model's text. A
/// failed step's text is never the model's words.
fn said_in(step: &Value) -> Option<Quoted> {
    if failed(step) {
        return None;
    }
    let content = step["content"].as_str()?;
    let (user, text) = match step["type"].as_str()? {
        "USER_INPUT" => (
            true,
            crate::acp::commands::read(&request(content)).1.to_owned(),
        ),
        "PLANNER_RESPONSE" => (false, content.trim().to_string()),
        _ => return None,
    };
    (!text.is_empty()).then_some(Quoted { user, text })
}

fn whole_steps(
    full: &Path,
    cut: &[(u64, String, String, usize)],
) -> HashMap<(u64, String, String), String> {
    let mut whole: HashMap<(u64, String, String), String> = HashMap::new();
    lines(full, None, |line| {
        let Ok(step) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        let (Some(index), Some(kind)) = (step["step_index"].as_u64(), step["type"].as_str()) else {
            return;
        };
        let created_at = step["created_at"].as_str().unwrap_or_default();
        if cut.iter().any(|(cut, cut_kind, cut_at, _)| {
            *cut == index && cut_kind == kind && cut_at == created_at
        }) {
            if let Some(content) = step["content"].as_str() {
                whole.insert(
                    (index, kind.to_string(), created_at.to_string()),
                    content.to_string(),
                );
            }
        }
    });
    whole
}

fn said(path: &Path, span: Span) -> Vec<Quoted> {
    let mut said = Vec::new();
    let mut cut = Vec::new();
    lines(path, Some(span), |line| {
        let Ok(step) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if step["type"] == "USER_INPUT"
            && !failed(&step)
            && step["truncated_fields"]
                .as_array()
                .is_some_and(|fields| fields.iter().any(|f| f == "content"))
            && crate::acp::commands::headed(&request(step["content"].as_str().unwrap_or_default()))
        {
            if let Some(index) = step["step_index"].as_u64() {
                cut.push((
                    index,
                    "USER_INPUT".into(),
                    step["created_at"].as_str().unwrap_or_default().into(),
                    said.len(),
                ));
                // Keep the readable words when the full transcript is absent.
                said.push(said_in(&step));
                return;
            }
        }
        said.push(said_in(&step));
    });
    if !cut.is_empty() {
        let whole = whole_steps(&path.with_file_name(FULL), &cut);
        for (index, kind, time, at) in cut {
            if let Some(content) = whole.get(&(index, kind, time)) {
                let text = crate::acp::commands::read(&request(content)).1.to_owned();
                said[at] = (!text.is_empty()).then_some(Quoted { user: true, text });
            }
        }
    }
    said.into_iter().flatten().collect()
}

/// The last `most` messages of the user's, each with the model's words
/// after it, oldest first.
pub fn last_said(path: &Path, most: usize) -> Vec<Quoted> {
    let Some(length) = std::fs::metadata(path).ok().map(|meta| meta.len()) else {
        return Vec::new();
    };
    let span = Span {
        start: length.saturating_sub(TAIL_KEEP),
        end: length,
    };
    last_exchanges(said(path, span), most)
}

/// The first message of the user's, which began the conversation.
pub fn first_said(path: &Path) -> Option<String> {
    let length = std::fs::metadata(path).ok()?.len();
    let span = Span {
        start: 0,
        end: length.min(HEAD_KEEP),
    };
    said(path, span)
        .into_iter()
        .find(|said| said.user)
        .map(|said| said.text)
}

#[cfg(test)]
#[path = "antigravity_history_tests.rs"]
mod tests;
