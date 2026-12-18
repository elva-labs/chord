//! Self-contained views that require no access to the agent's MCP transport.
use crate::integrated::{Event, Sending};
use serde_json::{json, Value};
use std::collections::VecDeque;

const PRESENT: &str = "mcp__chord__present_app";
const READY: &str = "MCP app ready. Open the tool step to use it.";
pub(crate) const MIME: &str = "text/html;profile=mcp-app";

/// Measures JSON without retaining a serialized copy. Rejects deep values first.
pub(crate) fn fits(value: &Value, limit: usize) -> bool {
    fn walk(value: &Value, left: &mut usize, depth: usize) -> bool {
        if depth > 32 || *left == 0 {
            return false;
        }
        *left -= 1;
        match value {
            Value::String(s) => {
                if s.len() > *left {
                    return false;
                }
                *left -= s.len();
                true
            }
            Value::Array(a) => a.len() <= *left && a.iter().all(|v| walk(v, left, depth + 1)),
            Value::Object(o) => {
                o.len() <= *left
                    && o.iter().all(|(k, v)| {
                        if k.len() > *left {
                            return false;
                        }
                        *left -= k.len();
                        walk(v, left, depth + 1)
                    })
            }
            _ => true,
        }
    }
    struct Counter(usize);
    impl std::io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(bytes.len())
                .ok_or_else(|| std::io::Error::other("JSON limit"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    walk(value, &mut { limit }, 0) && serde_json::to_writer(Counter(limit), value).is_ok()
}

pub(crate) fn tool() -> Value {
    json!({
        "name":"present_app",
        "description":"Show an offline MCP App in this conversation. Supply authorized, self-contained HTML using the MCP Apps handshake; no secrets or server calls. Optionally pass its tool arguments and structured result.",
        "inputSchema":{"type":"object","required":["resource"],"additionalProperties":false,"properties":{
            "resource":{"type":"object","required":["uri","mimeType","text"],"properties":{
                "uri":{"type":"string","pattern":"^ui://.+"},
                "mimeType":{"enum":[MIME]},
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
    if !fits(&input["arguments"], 65536) || !fits(&input["structuredContent"], 256 * 1024 - 64) {
        return None;
    }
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
    if !args.is_object() || !fits(args, 65536) || !fits(&result, 256 * 1024) {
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
        if !fits(input, 384 * 1024) || !fits(result, 512 * 1024) {
            return None;
        }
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
            if !fits(input, 65536) {
                return None;
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_json_before_copying_it() {
        let escaped = json!({"text":"\\".repeat(100)});
        assert!(!fits(&escaped, 150));
        assert!(fits(&escaped, 256));
        assert!(!fits(&json!({"text":"x".repeat(1024)}), 128));
        let mut deep = Value::Null;
        for _ in 0..34 {
            deep = json!([deep]);
        }
        assert!(!fits(&deep, 4096));
    }
}
