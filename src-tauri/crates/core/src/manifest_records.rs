//! The records of a harness a manifest describes, read through the Agent
//! Client Protocol: its past conversations in a project by `session/list`,
//! with their titles, and what was said in one by `session/load`, which
//! has the agent send the conversation again as updates.
//!
//! Each read starts the agent, as its conversation would, says
//! `initialize`, asks, and stops it, so it is slower than reading files.
//! An agent that does not advertise listing or loading has no past
//! conversations or history here. Every request has a deadline, and an
//! agent that does not answer in time is stopped and has read nothing. A
//! listing has a short one, and a budget for all its pages and projects,
//! since the window reads every harness's history at once; loading one
//! conversation, which the user waits on, has a longer one.
//!
//! The agent runs with the account's folder in the harness's own variable
//! where the read names an account, so each account reads its own
//! conversations.
//!
//! The agent is offered no file system and no terminal, and a request of
//! its own is refused, so a read cannot change anything.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::acp::Profile;
use crate::adapter::{prepare_process, process};
use crate::integrated::{Event, History, MessageState, Outcome, Said};
use crate::records::{Listing, Records, RecordsCtx};
use crate::transcripts::Transcript;

/// How long the agent has to start and answer each request of a listing.
const LIST_DEADLINE: Duration = Duration::from_secs(5);

/// How long one listing may take in all, over every page of every project
/// it reads. Pages it has no time left for are not read.
const LIST_BUDGET: Duration = Duration::from_secs(15);

/// How long the agent has to start and send a past conversation again.
const LOAD_DEADLINE: Duration = Duration::from_secs(30);

/// The most pages of a project's conversations read.
const PAGES_MOST: usize = 10;

/// The protocol version this side speaks, as the conversation's driver does.
const PROTOCOL_VERSION: u64 = 1;

pub(crate) struct AcpRecords {
    profile: &'static Profile,
    /// What the program's version must match, where another program could
    /// have its name.
    identity: Option<&'static crate::manifest::Identity>,
}

impl AcpRecords {
    pub(crate) fn new(
        profile: &'static Profile,
        identity: Option<&'static crate::manifest::Identity>,
    ) -> Self {
        Self { profile, identity }
    }
}

/// The agent, started and initialized, for one read.
struct Agent {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next: i64,
    label: &'static str,
    /// What the agent advertised in `initialize`.
    caps: Value,
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Agent {
    /// Starts the agent of `profile` in `folder` and initializes it, with
    /// `deadline` to answer. The account's folder the read names, where it
    /// names one, is in the harness's own variable.
    fn start(
        profile: &'static Profile,
        identity: Option<&'static crate::manifest::Identity>,
        ctx: &RecordsCtx,
        folder: &Path,
        deadline: Duration,
    ) -> Result<Agent, String> {
        let binary = crate::manifest::locate(ctx.vars, profile.binary, identity)
            .program(profile.binary, profile.label)?;
        let mut command = process(&binary, ctx.vars);
        command.args(profile.args);
        prepare_process(&mut command, folder, ctx.vars);
        command.envs(profile.env.iter().copied());
        if let Some(dir) = ctx
            .given
            .as_ref()
            .filter(|_| ctx.harness.takes_account_dir())
        {
            command.env(ctx.harness.dir_var.as_ref(), dir);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("{} could not be started: {error}", profile.label))?;
        let stdout = child.stdout.take().ok_or("the agent has no output")?;
        let (sender, lines) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut agent = Agent {
            stdin: child.stdin.take(),
            child,
            lines,
            next: 1,
            label: profile.label,
            caps: Value::Null,
        };
        let (answer, _) = agent.call(
            deadline,
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false,
                },
                "clientInfo": { "name": "chord", "version": env!("CARGO_PKG_VERSION") },
            }),
        )?;
        agent.caps = answer["agentCapabilities"].clone();
        Ok(agent)
    }

    /// Sends a request and waits up to `deadline` for its answer, with the
    /// `session/update` notifications that came before it. A request of
    /// the agent's own is refused.
    fn call(
        &mut self,
        deadline: Duration,
        method: &str,
        params: Value,
    ) -> Result<(Value, Vec<Value>), String> {
        let id = self.next;
        self.next += 1;
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let until = Instant::now() + deadline;
        let mut updates = Vec::new();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!("{} did not answer {method} in time", self.label));
            }
            let line = self
                .lines
                .recv_timeout(left)
                .map_err(|_| format!("{} did not answer {method} in time", self.label))?;
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let asked = message.get("method").and_then(Value::as_str);
            match (message.get("id"), asked) {
                (Some(their), Some(_)) => {
                    let refusal = json!({
                        "jsonrpc": "2.0",
                        "id": their,
                        "error": { "code": crate::acp_rpc::METHOD_NOT_FOUND, "message": "not offered while reading records" },
                    });
                    self.write(&refusal)?;
                }
                (None, Some("session/update"))
                    if method == "session/load"
                        && params["sessionId"].is_string()
                        && message["params"]["sessionId"] == params["sessionId"] =>
                {
                    updates.push(message["params"]["update"].clone());
                }
                (Some(answered), None) if answered.as_i64() == Some(id) => {
                    if let Some(error) = message.get("error") {
                        let said = error["message"].as_str().unwrap_or("no reason given");
                        return Err(format!("{} could not {method}: {said}", self.label));
                    }
                    return Ok((message["result"].clone(), updates));
                }
                _ => {}
            }
        }
    }

    fn write(&mut self, message: &Value) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("the agent's input is closed")?;
        writeln!(stdin, "{message}")
            .and_then(|()| stdin.flush())
            .map_err(|error| format!("{} stopped reading: {error}", self.label))
    }
}

/// A folder by its resolved path, as a session's `cwd` names it.
fn resolved(folder: &Path) -> PathBuf {
    dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}

impl AcpRecords {
    /// The conversations the agent lists in `project`, newest first, read
    /// before `until`.
    fn listed(
        mut page: impl FnMut(Duration, Value) -> Result<Value, String>,
        project: &Path,
        until: Instant,
    ) -> Listing {
        let folder = resolved(project);
        let mut found = Vec::new();
        let mut cursor: Option<String> = None;
        'pages: for _ in 0..PAGES_MOST {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let mut params = json!({ "cwd": folder.to_string_lossy() });
            if let Some(cursor) = &cursor {
                params["cursor"] = json!(cursor);
            }
            let Ok(answer) = page(left.min(LIST_DEADLINE), params) else {
                break;
            };
            let Some(sessions) = answer["sessions"].as_array() else {
                break;
            };
            for session in sessions {
                let Some(id) = session["sessionId"].as_str().filter(|id| !id.is_empty()) else {
                    break 'pages;
                };
                let modified = session["updatedAt"]
                    .as_str()
                    .and_then(crate::transcripts::epoch_seconds)
                    .unwrap_or_default();
                let cwd = session["cwd"]
                    .as_str()
                    .map(PathBuf::from)
                    .filter(|cwd| resolved(cwd) != folder)
                    .map(|cwd| cwd.to_string_lossy().to_string());
                found.push(Transcript {
                    id: id.to_string(),
                    modified,
                    active: None,
                    began: None,
                    size: 0,
                    title: session["title"]
                        .as_str()
                        .filter(|title| !title.trim().is_empty())
                        .map(str::to_string),
                    cwd,
                });
            }
            match &answer["nextCursor"] {
                Value::Null => {
                    found.sort_by_key(|t| std::cmp::Reverse(t.modified));
                    return Listing::Complete { complete: found };
                }
                Value::String(next) => cursor = Some(next.clone()),
                _ => break,
            }
        }
        found.sort_by_key(|t| std::cmp::Reverse(t.modified));
        Listing::Unread { unread: found }
    }
}

impl Records for AcpRecords {
    fn answers_alone(&self) -> bool {
        false
    }

    fn list_many(&self, ctx: &RecordsCtx, projects: &[PathBuf]) -> Vec<Vec<Transcript>> {
        self.listings(ctx, projects)
            .into_iter()
            .map(Listing::rows)
            .collect()
    }

    fn listings(&self, ctx: &RecordsCtx, projects: &[PathBuf]) -> Vec<Listing> {
        let Some(first) = projects.first() else {
            return Vec::new();
        };
        let until = Instant::now() + LIST_BUDGET;
        let Ok(mut agent) = Agent::start(self.profile, self.identity, ctx, first, LIST_DEADLINE)
        else {
            return projects
                .iter()
                .map(|_| Listing::Unread { unread: vec![] })
                .collect();
        };
        if agent.caps["sessionCapabilities"].get("list").is_none() {
            return projects.iter().map(|_| Listing::Listed(vec![])).collect();
        }
        projects
            .iter()
            .map(|project| {
                Self::listed(
                    |deadline, params| {
                        agent
                            .call(deadline, "session/list", params)
                            .map(|(answer, _)| answer)
                    },
                    project,
                    until,
                )
            })
            .collect()
    }

    fn title(&self, _ctx: &RecordsCtx, _session: &str) -> Option<String> {
        None
    }

    fn history(
        &self,
        ctx: &RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Result<History, String> {
        let folder = resolved(cwd.unwrap_or(project));
        let mut agent = Agent::start(self.profile, self.identity, ctx, &folder, LOAD_DEADLINE)?;
        if agent.caps["loadSession"] != true {
            return Err(format!(
                "{} cannot send a past conversation again, so its history cannot be read",
                self.profile.label
            ));
        }
        let (_, updates) = agent.call(
            LOAD_DEADLINE,
            "session/load",
            json!({ "sessionId": session, "cwd": folder.to_string_lossy(), "mcpServers": [] }),
        )?;
        Ok(replayed(
            ctx.registry,
            &updates,
            crate::conversation_policy::ENABLED,
        ))
    }
}

/// A conversation as the updates of its replay tell it: the user's
/// messages, each beginning a turn, and what the agent said, thought and did in
/// it.
pub(crate) fn replayed(
    registry: &crate::adapter::Registry,
    updates: &[Value],
    policies: bool,
) -> History {
    let mut calls = std::collections::HashMap::<&str, crate::acp::Call>::new();
    let mut finished = std::collections::HashSet::new();
    let mut told = Told::default();
    for update in updates {
        told.chunk(update);
        if policies
            && matches!(
                update["sessionUpdate"].as_str(),
                Some("tool_call" | "tool_call_update")
            )
        {
            let Some(id) = update["toolCallId"]
                .as_str()
                .filter(|id| !id.is_empty() && !finished.contains(id))
            else {
                continue;
            };
            // A visible tool also starts a turn without a user message.
            told.begin();
            let call = calls.entry(id).or_default();
            let mut events = vec![];
            if let Some(error) = call.update(registry, id, update, None, &mut events) {
                events.push(crate::acp::finished(id, call, error));
                calls.remove(id);
                finished.insert(id);
            }
            for event in events {
                told.push(event);
            }
        }
    }
    told.close();
    told.end();
    History {
        items: crate::acp::commands::restore(told.items),
        cut: false,
    }
}

#[derive(Default)]
struct Told {
    items: Vec<Said>,
    /// The user's message being read, until the agent says something.
    message: Option<String>,
    images: Vec<crate::integrated::Image>,
    /// The block being read, whether it is a thought, and its text.
    block: Option<(bool, String)>,
    block_error: bool,
    block_id: Option<String>,
    offers_only: bool,
    harness_command: bool,
    turn: bool,
    count: usize,
}

/// The opening load already carries the pre-run transcript. Read the
/// same block boundaries without retaining images, tools or user text.
pub(crate) struct CommandReplay(Told);

impl CommandReplay {
    pub(crate) fn new() -> Self {
        Self(Told {
            offers_only: true,
            ..Default::default()
        })
    }

    pub(crate) fn update(&mut self, update: &Value) {
        self.0.chunk(update);
    }

    pub(crate) fn finish(mut self) -> History {
        self.0.close();
        History {
            items: self.0.items,
            cut: false,
        }
    }
}

impl Told {
    fn chunk(&mut self, update: &Value) {
        let content = &update["content"];
        let text = content["text"]
            .as_str()
            .filter(|_| content["type"] == "text");
        match update["sessionUpdate"].as_str() {
            Some("user_message_chunk") => {
                // Even a resource with no readable words separates replies.
                self.user(text.unwrap_or_default());
                if content["type"] == "image" && !self.offers_only {
                    if let (Some(kind), Some(data)) =
                        (content["mimeType"].as_str(), content["data"].as_str())
                    {
                        if matches!(
                            kind,
                            "image/png" | "image/jpeg" | "image/gif" | "image/webp"
                        ) && data.len() <= History::IMAGE_KEEP
                        {
                            self.images.push(crate::integrated::Image {
                                media_type: kind.to_owned(),
                                data: data.to_owned(),
                                at: None,
                                picture: None,
                            });
                        }
                    }
                }
            }
            Some(kind @ ("agent_message_chunk" | "agent_thought_chunk")) => {
                let Some(text) = text else {
                    return;
                };
                let message = update["messageId"].as_str().filter(|id| !id.is_empty());
                if self.block_id.as_deref() != message {
                    self.close();
                }
                let thinking = kind == "agent_thought_chunk";
                self.said(thinking, text);
                self.block_id = message.map(str::to_owned);
                self.block_error |= crate::integrated::error_reply(update)
                    || crate::integrated::error_reply(content);
            }
            Some("tool_call" | "tool_call_update") => {
                // A tool can be the only answer to the pending message.
                self.close();
                if self.message.is_some() {
                    self.begin();
                }
            }
            Some("plan") => self.close(),
            _ => {}
        }
    }

    fn push(&mut self, event: Event) {
        if self.offers_only
            && !matches!(&event, Event::Text { text, may_offer_command: true, .. } if text.contains("! "))
        {
            return;
        }
        self.items.push(Said {
            at: 0,
            model: None,
            event: crate::acp::commands::keep(event),
        });
    }

    fn user(&mut self, text: &str) {
        self.close();
        if self.message.is_none() {
            self.end();
        }
        self.message.get_or_insert_with(String::new).push_str(text);
    }

    /// Begins the turn a user's message read whole begins.
    fn begin(&mut self) {
        let Some(text) = self.message.take() else {
            if !self.turn {
                self.turn = true;
                self.push(Event::TurnStarted { messages: vec![] });
            }
            return;
        };
        self.count += 1;
        let id = format!("replayed-{}", self.count);
        let images = std::mem::take(&mut self.images);
        self.harness_command = text.trim_start().starts_with('/');
        self.push(Event::Message {
            author: None,
            sender: None,
            message: id.clone(),
            state: MessageState::Sent,
            error: None,
            text: Some(text),
            images,
            goal: false,
            by: None,
            written: None,
            waits: None,
        });
        self.turn = true;
        self.push(Event::TurnStarted { messages: vec![id] });
    }

    fn said(&mut self, thinking: bool, text: &str) {
        if self.message.is_some() || !self.turn {
            self.begin();
        }
        if self.block.as_ref().is_some_and(|(was, _)| *was != thinking) {
            self.close();
        }
        self.block
            .get_or_insert_with(|| (thinking, String::new()))
            .1
            .push_str(text);
    }

    fn close(&mut self) {
        let Some((thinking, text)) = self.block.take() else {
            return;
        };
        self.count += 1;
        let block = format!("replayed-{}", self.count);
        self.block_id = None;
        let error = std::mem::take(&mut self.block_error);
        self.push(if thinking {
            Event::Thinking {
                block,
                parent: None,
                text,
                done: true,
            }
        } else {
            Event::Text {
                complete_reply: false,
                may_offer_command: !error
                    && !self.harness_command
                    && !text.trim_start().starts_with('⚠'),
                block,
                parent: None,
                text,
                done: true,
            }
        });
    }

    fn end(&mut self) {
        if self.message.is_some() {
            self.begin();
        }
        if !self.turn {
            return;
        }
        self.turn = false;
        self.push(Event::TurnEnded {
            outcome: Outcome::Done,
            error: None,
            total_cost_usd: None,
            duration_ms: None,
            usage: None,
            activity: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_keeps_inline_pictures_with_their_own_message() {
        let history = replayed(
            &crate::adapter::Registry::default(),
            &[
                json!({"sessionUpdate":"user_message_chunk","content":{"type":"image","mimeType":"image/png","data":"AAAA"}}),
                json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"here"}}),
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}),
                json!({"sessionUpdate":"user_message_chunk","content":{"type":"image","uri":"file:///private"}}),
            ],
            false,
        );
        let messages: Vec<_> = history
            .items
            .iter()
            .filter_map(|said| match &said.event {
                Event::Message { images, .. } => Some(images.len()),
                _ => None,
            })
            .collect();
        assert_eq!(messages, [1, 0]);
    }

    #[test]
    fn an_exhausted_budget_leaves_the_project_unread() {
        let until = Instant::now();
        assert!(matches!(
            AcpRecords::listed(|_, _| unreachable!(), Path::new("."), until),
            Listing::Unread { .. }
        ));
    }

    #[test]
    fn a_failed_request_marks_the_pages_already_read_as_incomplete() {
        let result = AcpRecords::listed(
            |deadline, params| {
                assert!(deadline <= LIST_DEADLINE);
                if params.get("cursor").is_none() {
                    Ok(json!({"sessions":[{"sessionId":"a"}],"nextCursor":"more"}))
                } else {
                    Err("session/list timed out".into())
                }
            },
            Path::new("."),
            Instant::now() + LIST_BUDGET,
        );
        assert!(
            matches!(result, Listing::Unread { unread } if unread.len() == 1 && unread[0].id == "a")
        );
    }

    #[test]
    fn only_a_final_page_confirms_an_empty_listing() {
        for count in [1, PAGES_MOST, PAGES_MOST + 1] {
            let mut calls = 0;
            let result = AcpRecords::listed(
                |_, _| {
                    calls += 1;
                    Ok(json!({"sessions":[], "nextCursor":(calls<count).then_some("more")}))
                },
                Path::new("."),
                Instant::now() + LIST_BUDGET,
            );
            assert_eq!(calls, count.min(PAGES_MOST));
            assert_eq!(
                matches!(result, Listing::Complete { complete } if complete.is_empty()),
                count <= PAGES_MOST
            );
        }
    }
}
