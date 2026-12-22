//! Live MCP views. Only the driver knows which registration a view belongs to.
use super::{AppServer, Event, Reading, Sending, Sent};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct App {
    token: String,
    call: String,
    thread: String,
    server: String,
    environment: Value,
    tool: String,
    uri: String,
    tools: Vec<String>,
    input: Value,
    result: Value,
}
const UNAVAILABLE: &str = "MCP app unavailable";

pub(super) fn tool_result(mut data: Value) -> Result<Value, String> {
    if !data["content"].is_array() || !crate::mcp_apps::fits(&data, 256 * 1024) {
        return Err(UNAVAILABLE.into());
    }
    for key in ["structuredContent", "_meta", "isError"] {
        if data[key].is_null() {
            data.as_object_mut().unwrap().remove(key);
        }
    }
    Ok(data)
}

fn visible(desc: &Value) -> bool {
    let meta = &desc["_meta"];
    let visibility = &meta["ui"]["visibility"];
    (visibility.is_null()
        || visibility
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == "app")))
        && meta["connector_id"].is_null()
        && meta["connectorId"].is_null()
}

impl AppServer {
    fn app_refusal(&self) -> Option<&'static str> {
        if self.reads_only {
            Some("MCP app calls are unavailable while this session reads only.")
        } else if self.mode.as_deref() == Some("plan")
            || self.mode_sandbox().is_some_and(|s| s["type"] == "readOnly")
        {
            Some("MCP app calls are unavailable in Plan mode.")
        } else if self.in_run() {
            Some("MCP app calls are unavailable in a team run.")
        } else {
            None
        }
    }

    pub(super) fn discover(&mut self, item: &Value, out: &mut Reading) {
        let (Some(thread), Some(call), Some(server), Some(tool)) = (
            self.thread.clone(),
            item["id"].as_str(),
            item["server"].as_str(),
            item["tool"].as_str(),
        ) else {
            return;
        };
        if !self
            .version
            .as_deref()
            .and_then(super::numbers)
            .is_some_and(|v| v >= (0, 178, 0))
            || !item["arguments"].is_object()
            || self
                .sent
                .values()
                .filter(|s| matches!(s, Sent::Discover(_)))
                .count()
                >= 8
            || !crate::mcp_apps::fits(
                &item["arguments"],
                65536usize.saturating_sub(server.len() + tool.len() + call.len()),
            )
        {
            return;
        }
        if !crate::mcp_apps::fits(&item["result"], 256 * 1024)
            || !crate::mcp_apps::fits(&item["environmentId"], 4096)
        {
            return;
        }
        let Ok(result) = tool_result(item["result"].clone()) else {
            return;
        };
        let uri = item["mcpAppUi"]["resourceUri"]
            .as_str()
            .or(item["mcpAppResourceUri"].as_str())
            .unwrap_or_default();
        if uri.len() > 2048 {
            return;
        }
        let app = App {
            token: uuid::Uuid::new_v4().to_string(),
            call: call.into(),
            thread,
            server: server.into(),
            environment: item["environmentId"].clone(),
            tool: tool.into(),
            uri: uri.into(),
            tools: vec![],
            input: item["arguments"].clone(),
            result,
        };
        let params =
            json!({"threadId":app.thread,"serverName":server,"environmentId":app.environment});
        let (line, _) = self.request(
            Sent::Discover(Box::new(app)),
            "mcpServerStatus/list",
            params,
        );
        out.writes.push(line);
    }

    pub(super) fn discovered(&mut self, mut app: App, data: &Value, out: &mut Reading) {
        let Some(tools) = data["data"]
            .as_array()
            .and_then(|servers| {
                servers
                    .iter()
                    .find(|s| s["name"] == app.server && s["environmentId"] == app.environment)
            })
            .and_then(|s| s["tools"].as_object())
        else {
            return;
        };
        let Some(desc) = tools.values().find(|t| t["name"] == app.tool) else {
            return;
        };
        let Some(uri) = desc["_meta"]["ui"]["resourceUri"].as_str() else {
            return;
        };
        if !crate::mcp_apps::valid_uri(uri) || (!app.uri.is_empty() && app.uri != uri) {
            return;
        }
        app.uri = uri.into();
        if visible(desc) {
            app.tools = tools
                .values()
                .filter(|t| visible(t))
                .filter_map(|t| t["name"].as_str())
                .filter(|n| {
                    !n.is_empty()
                        && n.len() <= 128
                        && n.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                })
                .take(256)
                .map(String::from)
                .collect();
        }
        out.events.push(Event::McpApp {
            tool: app.tool.clone(),
            auto_open: false,
            title: None,
            call: app.call.clone(),
            server: app.server.clone(),
            token: app.token.clone(),
        });
        if self.apps.len() >= 16 {
            self.apps.pop_front();
        }
        self.apps.push_back(app);
    }

    fn view(&self, token: &str) -> Result<&App, String> {
        self.apps
            .iter()
            .find(|a| a.token == token && Some(&a.thread) == self.thread.as_ref())
            .ok_or_else(|| UNAVAILABLE.into())
    }

    pub(super) fn app_request(&mut self, token: &str, action: &Value) -> Result<Sending, String> {
        let a = self.view(token)?;
        let (sent, method, params) = if action == "read" {
            (
                Sent::Resource(token.into()),
                "mcpServer/resource/read",
                json!({"threadId":a.thread,"server":a.server,"environmentId":a.environment,"originCallId":a.call,"uri":a.uri}),
            )
        } else {
            if let Some(reason) = self.app_refusal() {
                return Err(reason.into());
            }
            let name = action["name"].as_str().ok_or(UNAVAILABLE)?;
            if !a.tools.iter().any(|n| n == name)
                || !action["arguments"].is_object()
                || !crate::mcp_apps::fits(action, 16384)
            {
                return Err(UNAVAILABLE.into());
            }
            (
                Sent::AppTool,
                "mcpServer/tool/call",
                json!({"threadId":a.thread,"server":a.server,"environmentId":a.environment,"tool":name,"arguments":action["arguments"]}),
            )
        };
        let (line, id) = self.request(sent, method, params);
        Ok(Sending::Request {
            line,
            key: id.to_string(),
        })
    }

    pub(super) fn resource(&self, token: &str, data: Value) -> Result<Value, String> {
        let a = self.view(token)?;
        let r = &data["contents"][0];
        if (!data["originCallId"].is_null() && data["originCallId"] != a.call)
            || r["uri"] != a.uri
            || r["mimeType"] != crate::mcp_apps::MIME
        {
            return Err(UNAVAILABLE.into());
        }
        let html = r["text"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 1024 * 1024)
            .ok_or(UNAVAILABLE)?;
        Ok(
            json!({"html":html,"title":crate::mcp_apps::page_title(html),"input":a.input,"result":a.result,"tools":if self.app_refusal().is_some() { &[][..] } else { &a.tools[..] }}),
        )
    }
}
