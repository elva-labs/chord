//! Self-contained views that require no access to the agent's MCP transport.
use crate::integrated::{Event, Sending};
use serde_json::{json, Value};
use std::collections::VecDeque;

const READY: &str = "MCP app ready in the conversation.";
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
        "description":"Show an offline MCP App that starts by itself in the conversation. The page's title is its heading. Supply authorized, self-contained HTML using the MCP Apps handshake. No secrets or server calls. Optionally pass its tool arguments and structured result.",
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

/// The first title in the document head, with character references decoded.
/// Stop at body content so an SVG icon cannot name the app.
pub(crate) fn page_title(html: &str) -> Option<String> {
    use html5ever::tokenizer::{
        states::RawKind, BufferQueue, CharacterTokens, StartTag, TagToken, Token, TokenSink,
        TokenSinkResult, Tokenizer,
    };
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Heading {
        in_title: Cell<bool>,
        text: RefCell<String>,
    }
    impl TokenSink for Heading {
        type Handle = ();
        fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
            use TokenSinkResult::{Continue, RawData, Script};
            match token {
                TagToken(tag) if tag.kind == StartTag => match &*tag.name {
                    "title" => {
                        self.in_title.set(true);
                        RawData(RawKind::Rcdata)
                    }
                    "script" => RawData(RawKind::ScriptData),
                    "style" | "noscript" | "noframes" => RawData(RawKind::Rawtext),
                    "html" | "head" | "base" | "link" | "meta" => Continue,
                    _ => Script(()),
                },
                TagToken(tag) if matches!(&*tag.name, "title" | "head") => Script(()),
                CharacterTokens(text) if self.in_title.get() => {
                    let mut heading = self.text.borrow_mut();
                    for c in text.chars() {
                        if heading.chars().count() == 80 {
                            break;
                        }
                        if c.is_whitespace() {
                            if !heading.is_empty() && !heading.ends_with(' ') {
                                heading.push(' ');
                            }
                        } else if !c.is_control() {
                            heading.push(c);
                        }
                    }
                    Continue
                }
                _ => Continue,
            }
        }
    }
    let input = BufferQueue::default();
    input.push_back(html.into());
    let tokenizer = Tokenizer::new(Heading::default(), Default::default());
    let _ = tokenizer.feed(&input);
    let title = tokenizer.sink.text.into_inner();
    (!title.is_empty()).then(|| title.trim_end().to_owned())
}

fn view(doc: &str, args: &Value, result: Value) -> Option<Value> {
    if !args.is_object() || !fits(args, 65536) || !fits(&result, 256 * 1024) {
        return None;
    }
    Some(json!({"html":doc,"input":args,"result":result,"tools":[]}))
}

pub(crate) enum Source<'a> {
    Server(&'a str, &'a str),
    /// Antigravity can give a combined name with no server boundary.
    Direct(&'a str),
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
        source: Source,
        own_server: bool,
        input: &Value,
        result: &Value,
    ) -> Option<Event> {
        if !fits(input, 384 * 1024) || !fits(result, 512 * 1024) {
            return None;
        }
        let (server, tool) = match source {
            Source::Server(server, tool) => (server, tool),
            Source::Direct(name) => ("Unknown server", name),
        };
        if server.is_empty() || tool.is_empty() || server.len() > 256 || result["isError"] == true {
            return None;
        }
        let presentation_call = server == crate::adapter::SERVER_NAME && tool == "present_app";
        let auto_open = own_server && presentation_call;
        let blocks = result["content"].as_array()?;
        let acknowledged = blocks
            .iter()
            .any(|block| block["type"] == "text" && block["text"] == READY);
        let data = if acknowledged
            && (presentation_call || matches!(source, Source::Direct("mcp_chord_present_app")))
        {
            presentation(input)?
        } else if auto_open {
            return None;
        } else {
            if !fits(input, 65536) {
                return None;
            }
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
        let title = page_title(data["html"].as_str()?);
        let token = format!("embedded-{}", uuid::Uuid::new_v4());
        if self.0.len() >= 8 {
            self.0.pop_front();
        }
        self.0.push_back((token.clone(), data));
        Some(Event::McpApp {
            call: call.into(),
            server: server.into(),
            tool: tool.into(),
            auto_open,
            title,
            token,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_chords_presentation_opens_itself() {
        let mut apps = Embedded::default();
        let resource =
            json!({"uri":"ui://demo/app","mimeType":MIME,"text":"<button>View</button>"});
        let input = json!({"resource":resource});
        let ack = present(&input).unwrap();
        let own = Source::Server(crate::adapter::SERVER_NAME, "present_app");
        assert!(matches!(
            apps.capture("a", own, true, &input, &ack),
            Some(Event::McpApp {
                auto_open: true,
                ..
            })
        ));
        assert!(matches!(
            apps.capture(
                "direct",
                Source::Direct("mcp_chord_present_app"),
                false,
                &input,
                &ack
            ),
            Some(Event::McpApp {
                auto_open: false,
                ..
            })
        ));
        for (server, tool) in [
            ("demo", "present_app"),
            ("demo", "mcp__chord__present_app"),
            ("chord", "plot"),
        ] {
            assert!(apps
                .capture("b", Source::Server(server, tool), true, &input, &ack)
                .is_none());
            let result = json!({"content":[{"type":"resource","resource":resource},{"type":"text","text":READY}]});
            assert!(matches!(
                apps.capture("c", Source::Server(server, tool), true, &input, &result),
                Some(Event::McpApp {
                    auto_open: false,
                    ..
                })
            ));
        }
    }

    #[test]
    fn mcp_app_heading_is_bounded_plain_text_from_the_page() {
        let heading = |html: &str| {
            let input = json!({"resource":{"uri":"ui://demo/app","mimeType":MIME,"text":html}});
            let event = Embedded::default()
                .capture(
                    "a",
                    Source::Server("chord", "present_app"),
                    true,
                    &input,
                    &present(&input).unwrap(),
                )
                .unwrap();
            serde_json::to_value(event).unwrap()["title"].clone()
        };
        assert_eq!(heading("<!-- <title>ignore</title> --><script>'<title>skip</title>'</script><TITLE> Sales &amp;   costs </TITLE>"), "Sales & costs");
        assert!(heading("<title>  </title>").is_null());
        assert!(heading("<svg><title>icon</title></svg>").is_null());
        assert_eq!(
            heading(&format!("<title>{}</title>", "ä".repeat(300)))
                .as_str()
                .unwrap()
                .chars()
                .count(),
            80
        );
    }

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
