//! Self-contained views that require no access to the agent's MCP transport.
use crate::integrated::{Event, Sending};
use serde_json::{json, Value};
use std::collections::VecDeque;

const PRESENT: &str = "mcp__chord__present_app";
const READY: &str = "MCP app ready. Open the tool step to use it.";
pub(crate) const MIME: &str = "text/html;profile=mcp-app";

pub(crate) fn tool() -> Value {
    json!({
        "name":"present_app",
        "description":"Offer an inline MCP App in this conversation. Supply a self-contained ui:// HTML resource you already have permission to use, with the original tool arguments and structured content if available. The app must use the MCP Apps initialization handshake and work offline without follow-up server calls. Never include secrets. Chord fetches nothing.",
        "inputSchema":{"type":"object","required":["resource"],"additionalProperties":false,"properties":{
            "resource":{"type":"object","required":["uri","mimeType","text"],"properties":{
                "uri":{"type":"string","pattern":"^ui://.+"},
                "mimeType":{"type":"string","enum":[MIME]},
                "text":{"type":"string","maxLength":262144}
            }},
            "arguments":{"type":"object"},
            "structuredContent":{"type":"object"}
        }}
    })
}

pub(crate) fn present(input: &Value) -> Result<Value, String> {
    presentation(input).ok_or(
        "Supply a self-contained ui:// MCP app as text/html;profile=mcp-app (256 KiB maximum).",
    )?;
    Ok(json!({"content":[{"type":"text","text":READY}]}))
}

fn html(resource: &Value) -> Option<&str> {
    let uri = resource["uri"].as_str()?;
    if resource["mimeType"] != MIME || !valid_uri(uri) {
        return None;
    }
    resource["text"]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 256 * 1024)
}

pub(crate) fn valid_uri(uri: &str) -> bool {
    uri.starts_with("ui://")
        && (6..=2048).contains(&uri.len())
        && !uri.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn presentation(input: &Value) -> Option<Value> {
    let doc = html(&input["resource"])?;
    let args = input.get("arguments").cloned().unwrap_or(json!({}));
    let mut result = json!({"content":[]});
    if let Some(data) = input.get("structuredContent") {
        if !data.is_object() {
            return None;
        }
        result["structuredContent"] = data.clone();
    }
    view(doc, &args, result)
}

fn view(doc: &str, args: &Value, result: Value) -> Option<Value> {
    if !args.is_object() || args.to_string().len() > 65536 || result.to_string().len() > 256 * 1024
    {
        return None;
    }
    Some(json!({"html":doc,"input":args,"result":result,"tools":[]}))
}

#[derive(Default, Debug)]
pub(crate) struct Embedded(VecDeque<(String, Value)>);

impl Embedded {
    pub(crate) fn read(&self, token: &str, action: &Value) -> Result<Sending, String> {
        self.0
            .iter()
            .find(|(key, _)| key == token && action == "read")
            .map(|(_, data)| Sending::Local {
                reply: data.clone(),
                events: vec![],
            })
            .ok_or_else(|| "MCP app unavailable".into())
    }

    pub(crate) fn capture(
        &mut self,
        call: &str,
        name: &str,
        input: &Value,
        result: &Value,
    ) -> Option<Event> {
        let (server, tool) = name.strip_prefix("mcp__")?.split_once("__")?;
        if server.is_empty() || tool.is_empty() || server.len() > 256 || result["isError"] == true {
            return None;
        }
        let data = if name == PRESENT {
            let acknowledged = result["content"]
                .as_array()?
                .iter()
                .any(|block| block["type"] == "text" && block["text"] == READY);
            if !acknowledged {
                return None;
            }
            presentation(input)?
        } else {
            let blocks = result["content"].as_array()?;
            let mut resources = blocks
                .iter()
                .filter(|b| b["type"] == "resource" && html(&b["resource"]).is_some());
            let resource = &resources.next()?["resource"];
            let uri = &result["_meta"]["ui"]["resourceUri"];
            if resources.next().is_some() || (!uri.is_null() && *uri != resource["uri"]) {
                return None;
            }
            let content: Vec<_> = blocks.iter().filter(|b| b["type"] != "resource").collect();
            let mut data = json!({"content":content});
            for key in ["structuredContent", "_meta"] {
                if result[key].is_object() {
                    data[key] = result[key].clone();
                }
            }
            view(html(resource)?, input, data)?
        };
        let token = format!("embedded-{}", uuid::Uuid::new_v4());
        if self.0.len() >= 8 {
            self.0.pop_front();
        }
        self.0.push_back((token.clone(), data));
        Some(Event::McpApp {
            call: call.into(),
            server: server.into(),
            token,
        })
    }
}
