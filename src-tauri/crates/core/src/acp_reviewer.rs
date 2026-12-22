//! One isolated ACP session per discovery or review.
use super::config::Config;
use crate::{
    acp_rpc::{self, Incoming, Rpc},
    reviewer::{unstructured_reply, Request, Response, REPLY_BYTES},
    short_lived::{Gone, Line, ShortLived},
};
use serde_json::{json, Value};
use std::{path::Path, process::Command, time::Instant};

pub(crate) fn supported(version: &str) -> bool {
    let mut parts = version.split('.');
    let mut number = || parts.next().and_then(|v| v.parse::<u32>().ok());
    matches!((number(),number(),number()),(Some(1),Some(minor),Some(patch)) if (minor,patch)>=(19,6))
        && parts.next().is_none()
}

fn check_mode(data: &Value, required: bool) -> Result<(), String> {
    let mut seen = false;
    for mode in data["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["category"].as_str().or_else(|| o["id"].as_str()) == Some("mode"))
        .map(|o| &o["currentValue"])
        .chain(data["modes"].get("currentModeId"))
        .chain(data.get("currentModeId"))
    {
        if mode != "chord-review" {
            return Err("wrong OpenCode review agent".into());
        }
        seen = true;
    }
    if required && !seen {
        return Err("OpenCode review agent not confirmed".into());
    }
    Ok(())
}

fn gone(error: Gone) -> String {
    match error {
        Gone::Late => "review timed out",
        Gone::Ended => "review agent disconnected",
    }
    .into()
}

struct Session {
    process: ShortLived,
    rpc: Rpc<()>,
    id: String,
    deadline: Instant,
    text: String,
    usage: Option<Value>,
    current: Option<String>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.process.abort();
    }
}

fn model_options(data: &Value) -> impl Iterator<Item = &Value> {
    data["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["category"].as_str().or_else(|| o["id"].as_str()) == Some("model"))
}

fn models(data: &Value, list: &mut Vec<String>) {
    let mut add = |v: &Value| {
        if let Some(id) = v.as_str().filter(|id| !id.trim().is_empty()) {
            if !list.iter().any(|m| m == id) {
                list.push(id.to_owned());
            }
        }
    };
    for entry in data["models"]["availableModels"]
        .as_array()
        .into_iter()
        .flatten()
    {
        add(&entry["modelId"]);
    }
    for option in model_options(data) {
        for entry in option["options"].as_array().into_iter().flatten() {
            if let Some(group) = entry["options"].as_array() {
                for item in group {
                    add(&item["value"]);
                }
            } else {
                add(&entry["value"]);
            }
        }
    }
}

impl Session {
    fn observe(&mut self, data: &Value, model: &str) -> Result<(), String> {
        check_mode(data, false)?;
        for value in model_options(data)
            .map(|o| &o["currentValue"])
            .chain(data.get("currentModelId"))
            .chain(data["models"].get("currentModelId"))
            .chain(data.get("modelId"))
        {
            if value.as_str() != Some(model) {
                if value.as_str().is_some_and(|id| {
                    id.contains('/')
                        && model
                            .strip_prefix(id)
                            .is_some_and(|suffix| suffix.starts_with('/'))
                }) {
                    return Err("OpenCode reports a base model without the variant suffix; pin the base model".into());
                }
                return Err("another model reported during review".into());
            }
            self.current = Some(model.to_owned());
        }
        Ok(())
    }

    fn call(&mut self, method: &str, params: Value, model: Option<&str>) -> Result<Value, String> {
        if Instant::now() >= self.deadline {
            return Err(gone(Gone::Late));
        }
        let (line, _) = self.rpc.request(method, params, ());
        self.process.write_until(line).map_err(gone)?;
        loop {
            if Instant::now() >= self.deadline {
                return Err(gone(Gone::Late));
            }
            let Line::Whole(line) = self.process.next_until(self.deadline).map_err(gone)? else {
                return Err("oversized ACP message".into());
            };
            match self.rpc.read(&line) {
                Incoming::Answer { outcome, .. } => {
                    let result = outcome.map_err(|e| match e.code {
                        acp_rpc::AUTH_REQUIRED => "review agent requires sign-in".to_string(),
                        _ if method == "session/set_config_option"
                            || method == "session/set_model" =>
                        {
                            "reviewer model unavailable".into()
                        }
                        _ => format!("review agent failed at {method} (ACP {})", e.code),
                    })?;
                    if let Some(model) = model {
                        self.observe(&result, model)?;
                    }
                    return Ok(result);
                }
                Incoming::Request { id, method, .. } => {
                    let reply = if method == "session/request_permission" {
                        acp_rpc::answer(&id, json!({"outcome":{"outcome":"cancelled"}}))
                    } else {
                        acp_rpc::refuse(&id, acp_rpc::METHOD_NOT_FOUND, "no reviewer tools")
                    };
                    let _ = self.process.write_until(reply);
                    return Err("review agent requested a client capability".into());
                }
                Incoming::Notification {
                    method: notice,
                    params,
                } if notice == "session/update" => {
                    if !self.id.is_empty() && params["sessionId"] != self.id {
                        return Err("wrong review session".into());
                    }
                    let update = &params["update"];
                    if let Some(model) = model {
                        self.observe(update, model)?;
                    }
                    match update["sessionUpdate"].as_str() {
                        Some("agent_message_chunk") if method == "session/prompt" => {
                            let content = &update["content"];
                            let chunk = content["text"]
                                .as_str()
                                .filter(|_| content["type"] == "text")
                                .ok_or("non-text review")?;
                            if self.text.len() + chunk.len() > REPLY_BYTES {
                                return Err("review reply too large".into());
                            }
                            self.text.push_str(chunk);
                        }
                        Some("usage_update") => self.usage = Some(update.clone()),
                        Some(
                            "available_commands_update"
                            | "config_option_update"
                            | "current_model_update"
                            | "session_info_update"
                            | "agent_thought_chunk",
                        ) => {}
                        _ => return Err("tool or unexpected review update".into()),
                    }
                }
                _ => return Err("unexpected ACP review message".into()),
            }
        }
    }

    fn start(command: Command, cwd: &Path, deadline: Instant) -> Result<(Self, Value), String> {
        if Instant::now() >= deadline {
            return Err(gone(Gone::Late));
        }
        let mut session = Self {
            process: ShortLived::acp_review(command, deadline)?,
            rpc: Rpc::default(),
            id: String::new(),
            // Leave time to send session/cancel before terminating the tree.
            deadline: deadline
                .checked_sub(std::time::Duration::from_millis(10))
                .unwrap_or(deadline),
            text: String::new(),
            usage: None,
            current: None,
        };
        let init = session.call(
            "initialize",
            json!({"protocolVersion":1,"clientCapabilities":{}}),
            None,
        )?;
        if init["protocolVersion"] != 1
            || init["agentInfo"]["name"] != "OpenCode"
            || !init["agentInfo"]["version"].as_str().is_some_and(supported)
        {
            return Err("isolation requires OpenCode >=1.19.6 and <2 with ACP v1".into());
        }
        let cwd = cwd.to_str().ok_or("invalid review workspace path")?;
        let data = session.call("session/new", json!({"cwd":cwd,"mcpServers":[]}), None)?;
        session.id = data["sessionId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("missing review session")?
            .into();
        Ok((session, data))
    }

    fn prompt(&mut self, data: &Value, model: &str, request: &Request) -> Result<Response, String> {
        check_mode(data, true)?;
        let mut config = Config::default();
        config.options(&data["configOptions"]);
        if self.observe(data, model).is_err() || self.current.is_none() {
            self.current = None;
            if let Some(option) = config.model {
                self.call(
                    "session/set_config_option",
                    json!({"sessionId":self.id,"configId":option.id,"value":model}),
                    Some(model),
                )?;
            } else {
                self.call(
                    "session/set_model",
                    json!({"sessionId":self.id,"modelId":model}),
                    Some(model),
                )?;
            }
        }
        let current = self.current.clone().ok_or("reviewer model not confirmed")?;
        let text = request.input.to_string();
        let result = self.call(
            "session/prompt",
            json!({"sessionId":self.id,"prompt":[{"type":"text","text":text}]}),
            Some(model),
        )?;
        if result["stopReason"] != "end_turn" {
            return Err("incomplete review".into());
        }
        Ok(Response {
            model: current,
            answer: unstructured_reply(&self.text)?,
            usage: result.get("usage").cloned().or_else(|| self.usage.take()),
        })
    }
}

pub(crate) fn discover(
    command: Command,
    cwd: &Path,
    deadline: Instant,
    list: &mut Vec<String>,
) -> Result<(), String> {
    let (_session, data) = Session::start(command, cwd, deadline)?;
    models(&data, list);
    Ok(())
}

pub(crate) fn send(
    command: Command,
    cwd: &Path,
    model: &str,
    request: &Request,
) -> Result<Response, String> {
    let (mut session, data) = Session::start(command, cwd, request.deadline)?;
    let result = session.prompt(&data, model, request);
    if result.is_err() {
        let _ = session.process.write_until(acp_rpc::notification(
            "session/cancel",
            json!({"sessionId":session.id}),
        ));
    }
    result
}

#[cfg(test)]
#[path = "acp_reviewer_tests.rs"]
mod tests;
