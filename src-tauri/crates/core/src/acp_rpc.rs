//! JSON-RPC 2.0 as the Agent Client Protocol carries it: one message a
//! line on the agent's stdio, requests in both directions, their answers,
//! and notifications.
//!
//! The core owns the pipes and reads them a bounded line at a time; this
//! is what a line means. Requests this side sends get ids it counts up
//! from one, and each is remembered with what its answer is for until the
//! answer comes. A request from the agent keeps the agent's own id, which
//! may be a number or a string, and is answered under it. A line that is
//! not JSON, or JSON that is no message, is said to be so and nothing
//! more; an answer to a request this side is not waiting on is a stray.

use std::collections::HashMap;

use serde_json::{json, Value};

/// The protocol's version field, on every message this side writes.
const VERSION: &str = "2.0";

/// The error codes this side gives or reads by name.
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_REQUEST: i64 = -32600;
pub const AUTH_REQUIRED: i64 = -32000;
pub const NOT_FOUND: i64 = -32002;
pub const INTERNAL_ERROR: i64 = -32603;

/// An error answer: its code and message, and the data the agent added.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    fn read(error: &Value) -> Self {
        Self {
            code: error["code"].as_i64().unwrap_or_default(),
            message: error["message"]
                .as_str()
                .filter(|message| !message.trim().is_empty())
                .unwrap_or("the agent gave no reason")
                .to_string(),
            data: error.get("data").filter(|data| !data.is_null()).cloned(),
        }
    }

    /// The message, with the data where it is a string that adds to it.
    pub fn said(&self) -> String {
        match self.data.as_ref().and_then(Value::as_str) {
            Some(data) if !data.trim().is_empty() && data != self.message => {
                format!("{}: {data}", self.message)
            }
            _ => self.message.clone(),
        }
    }
}

/// What one line from the agent is.
#[derive(Debug, PartialEq)]
pub enum Incoming<S> {
    /// The agent asks something, to be answered under `id`.
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// The agent says something that takes no answer.
    Notification { method: String, params: Value },
    /// The answer to a request this side sent, with what it was for.
    Answer {
        id: i64,
        sent: S,
        outcome: Result<Value, RpcError>,
    },
    /// An answer to no request this side waits on.
    Stray,
    /// A request whose id is neither a number nor a string: it is told
    /// so, under a null id, as JSON-RPC has it.
    Unaddressed(String),
    /// Not a message, with what it is instead.
    Invalid(&'static str),
}

/// One side of a connection: the requests sent and not yet answered.
#[derive(Debug)]
pub struct Rpc<S> {
    next: i64,
    waiting: HashMap<i64, S>,
}

impl<S> Default for Rpc<S> {
    fn default() -> Self {
        Self {
            next: 1,
            waiting: HashMap::new(),
        }
    }
}

impl<S> Rpc<S> {
    /// A request, remembered under its id with what its answer is for.
    pub fn request(&mut self, method: &str, params: Value, sent: S) -> (String, i64) {
        let id = self.next;
        self.next += 1;
        self.waiting.insert(id, sent);
        let line = json!({ "jsonrpc": VERSION, "id": id, "method": method, "params": params });
        (line.to_string(), id)
    }

    /// Whether the request of this id waits for its answer.
    pub fn waits(&self, id: i64) -> bool {
        self.waiting.contains_key(&id)
    }

    /// Whether any request waits whose answer is for this.
    pub fn waiting_for(&self, sent: impl Fn(&S) -> bool) -> bool {
        self.waiting.values().any(sent)
    }

    /// Gives up on the answer to a request; it is a stray if it comes.
    pub fn forget(&mut self, id: i64) -> Option<S> {
        self.waiting.remove(&id)
    }

    /// What a line from the agent is. An answer takes its request off the
    /// waiting list.
    pub fn read(&mut self, line: &str) -> Incoming<S> {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return Incoming::Invalid("not JSON");
        };
        let Value::Object(mut message) = value else {
            return Incoming::Invalid("not a JSON object");
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_string);
        let params = message.remove("params").unwrap_or(Value::Null);
        match (message.remove("id"), method) {
            (Some(id @ (Value::Number(_) | Value::String(_))), Some(method)) => {
                Incoming::Request { id, method, params }
            }
            (Some(Value::Null) | None, Some(method)) => Incoming::Notification { method, params },
            (Some(_), Some(method)) => Incoming::Unaddressed(method),
            (Some(id), None) => {
                let outcome = match (message.remove("result"), message.get("error")) {
                    (_, Some(error)) if !error.is_null() => Err(RpcError::read(error)),
                    (Some(result), _) => Ok(result),
                    (None, _) => return Incoming::Invalid("an answer with no result or error"),
                };
                let id = match &id {
                    Value::Number(number) => number.as_i64(),
                    Value::String(text) => text.parse().ok(),
                    _ => None,
                };
                match id.and_then(|id| Some((id, self.waiting.remove(&id)?))) {
                    Some((id, sent)) => Incoming::Answer { id, sent, outcome },
                    None => Incoming::Stray,
                }
            }
            (None, None) => Incoming::Invalid("neither a request nor an answer"),
        }
    }
}

/// A notification.
pub fn notification(method: &str, params: Value) -> String {
    json!({ "jsonrpc": VERSION, "method": method, "params": params }).to_string()
}

/// The answer to a request of the agent's.
pub fn answer(id: &Value, result: Value) -> String {
    json!({ "jsonrpc": VERSION, "id": id, "result": result }).to_string()
}

/// An error in answer to a request of the agent's.
pub fn refuse(id: &Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": VERSION, "id": id, "error": { "code": code, "message": message } })
        .to_string()
}

/// The top-level id and method of a message from the head of its line,
/// for a line too long to read whole: either may be missing, where the
/// head does not hold it or it comes after the part that was kept.
pub fn head_fields(head: &str) -> (Option<Value>, Option<String>) {
    let bytes = head.as_bytes();
    // The end of the string that starts at `at`, past its closing quote.
    let string_end = |at: usize| -> Option<usize> {
        let mut i = at + 1;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'"' => return Some(i + 1),
                _ => i += 1,
            }
        }
        None
    };
    let skip_space = |mut i: usize| {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        i
    };
    let (mut id, mut method) = (None, None);
    let (mut depth, mut i) = (0usize, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => match depth.checked_sub(1) {
                Some(less) => depth = less,
                None => break,
            },
            b'"' => {
                let Some(end) = string_end(i) else { break };
                let after = skip_space(end);
                if depth == 1 && bytes.get(after) == Some(&b':') {
                    let key = serde_json::from_str::<String>(&head[i..end]).ok();
                    let at = skip_space(after + 1);
                    let value = match bytes.get(at) {
                        Some(b'"') => string_end(at)
                            .and_then(|end| serde_json::from_str::<Value>(&head[at..end]).ok()),
                        _ => {
                            let digits = head[at..]
                                .bytes()
                                .take_while(|b| b.is_ascii_digit() || *b == b'-')
                                .count();
                            head[at..at + digits].parse::<i64>().ok().map(Value::from)
                        }
                    };
                    match key.as_deref() {
                        Some("id") => id = value,
                        Some("method") => method = value.and_then(|v| v.as_str().map(String::from)),
                        _ => {}
                    }
                }
                i = end;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    (id, method)
}

/// The top-level id and method of a message from the tail of its line,
/// for a line too long to read whole whose sender writes them after its
/// params or result, as `agy` writes its ids. The tail is read backwards
/// from the message's closing brace, member by member, as far as the
/// first member whose value is an object or an array: what comes before
/// that cannot be told apart from what is inside it.
pub fn tail_fields(tail: &[u8]) -> (Option<Value>, Option<String>) {
    let (mut id, mut method) = (None, None);
    // Whether the quote at `at` closes or opens a string, not one escaped
    // inside it: an even number of backslashes stands before it.
    let unescaped =
        |at: usize| tail[..at].iter().rev().take_while(|b| **b == b'\\').count() % 2 == 0;
    // The start of the string whose closing quote is at `end`.
    let string_start = |end: usize| (0..end).rev().find(|&at| tail[at] == b'"' && unescaped(at));
    let skip_space = |mut at: usize| {
        while at > 0 && tail[at - 1].is_ascii_whitespace() {
            at -= 1;
        }
        at
    };
    // `at` is one past the last byte still to read.
    let mut at = skip_space(tail.len());
    if at == 0 || tail[at - 1] != b'}' {
        return (id, method);
    }
    at -= 1;
    loop {
        at = skip_space(at);
        let Some(&last) = at.checked_sub(1).and_then(|end| tail.get(end)) else {
            break;
        };
        // The member's value, ending at `at`.
        let (value, start) = match last {
            b'}' | b']' => break,
            b'"' => {
                let Some(start) = string_start(at - 1) else {
                    break;
                };
                (
                    serde_json::from_slice::<Value>(&tail[start..at]).ok(),
                    start,
                )
            }
            _ => {
                let start = (0..at)
                    .rev()
                    .find(|&i| !(tail[i].is_ascii_alphanumeric() || b"-+.".contains(&tail[i])))
                    .map_or(0, |i| i + 1);
                (
                    serde_json::from_slice::<Value>(&tail[start..at]).ok(),
                    start,
                )
            }
        };
        at = skip_space(start);
        if at == 0 || tail[at - 1] != b':' {
            break;
        }
        at = skip_space(at - 1);
        if at == 0 || tail[at - 1] != b'"' {
            break;
        }
        let Some(key_start) = string_start(at - 1) else {
            break;
        };
        match serde_json::from_slice::<String>(&tail[key_start..at])
            .ok()
            .as_deref()
        {
            Some("id") => id = value.filter(|v| v.is_number() || v.is_string()),
            Some("method") => method = value.and_then(|v| v.as_str().map(String::from)),
            _ => {}
        }
        at = skip_space(key_start);
        if at == 0 || tail[at - 1] != b',' {
            break;
        }
        at -= 1;
    }
    (id, method)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rpc() -> Rpc<&'static str> {
        Rpc::default()
    }

    #[test]
    fn requests_count_up_and_their_answers_come_back_with_what_they_were_for() {
        let mut rpc = rpc();
        let (line, one) = rpc.request("initialize", json!({"protocolVersion": 1}), "init");
        let (_, two) = rpc.request("session/new", json!({}), "new");
        assert_eq!((one, two), (1, 2));
        let line: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            line,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1}})
        );
        assert_eq!(
            rpc.read(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}"#),
            Incoming::Answer {
                id: 2,
                sent: "new",
                outcome: Ok(json!({"sessionId":"s"}))
            }
        );
        assert!(!rpc.waits(2));
        assert!(rpc.waits(1));
        // An answer comes once; again, it is a stray.
        assert_eq!(
            rpc.read(r#"{"jsonrpc":"2.0","id":2,"result":null}"#),
            Incoming::Stray
        );
    }

    #[test]
    fn an_error_answer_carries_its_code_message_and_data() {
        let mut rpc = rpc();
        rpc.request("session/new", json!({}), "new");
        let Incoming::Answer { outcome, .. } = rpc.read(
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"Authentication required","data":"run agy acp --login"}}"#,
        ) else {
            panic!("an answer");
        };
        let error = outcome.unwrap_err();
        assert_eq!(error.code, AUTH_REQUIRED);
        assert_eq!(error.said(), "Authentication required: run agy acp --login");
        // One with no message still says something.
        rpc.request("session/new", json!({}), "new");
        let Incoming::Answer { outcome, .. } =
            rpc.read(r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32603}}"#)
        else {
            panic!("an answer");
        };
        assert_eq!(outcome.unwrap_err().said(), "the agent gave no reason");
    }

    #[test]
    fn requests_and_notifications_from_the_agent_keep_its_own_ids() {
        let mut rpc = rpc();
        assert_eq!(
            rpc.read(r#"{"jsonrpc":"2.0","id":"p-1","method":"session/request_permission","params":{"a":1}}"#),
            Incoming::Request {
                id: json!("p-1"),
                method: "session/request_permission".into(),
                params: json!({"a":1})
            }
        );
        assert_eq!(
            rpc.read(r#"{"jsonrpc":"2.0","id":0,"method":"fs/read_text_file"}"#),
            Incoming::Request {
                id: json!(0),
                method: "fs/read_text_file".into(),
                params: Value::Null
            }
        );
        assert_eq!(
            rpc.read(r#"{"jsonrpc":"2.0","method":"session/update","params":{"x":true}}"#),
            Incoming::Notification {
                method: "session/update".into(),
                params: json!({"x":true})
            }
        );
        assert_eq!(
            rpc.read(r#"{"jsonrpc":"2.0","id":{"no":1},"method":"x"}"#),
            Incoming::Unaddressed("x".into())
        );
        let answered: Value =
            serde_json::from_str(&answer(&json!("p-1"), json!({"outcome":"x"}))).unwrap();
        assert_eq!(
            answered,
            json!({"jsonrpc":"2.0","id":"p-1","result":{"outcome":"x"}})
        );
        let refused: Value =
            serde_json::from_str(&refuse(&Value::Null, INVALID_REQUEST, "no id")).unwrap();
        assert_eq!(
            refused,
            json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"no id"}})
        );
    }

    #[test]
    fn what_is_not_a_message_is_said_to_be_so() {
        let mut rpc = rpc();
        assert_eq!(rpc.read("Loading…"), Incoming::Invalid("not JSON"));
        assert_eq!(rpc.read("[1,2]"), Incoming::Invalid("not a JSON object"));
        assert_eq!(
            rpc.read(r#"{"jsonrpc":"2.0"}"#),
            Incoming::Invalid("neither a request nor an answer")
        );
        assert_eq!(
            rpc.read(r#"{"jsonrpc":"2.0","id":1}"#),
            Incoming::Invalid("an answer with no result or error")
        );
    }

    #[test]
    fn the_head_of_a_long_line_gives_its_id_and_method_where_it_holds_them() {
        assert_eq!(
            head_fields(
                r#"{"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{"toolCall":{"id":"x","rawInput":"aaaa"#
            ),
            (Some(json!(7)), Some("session/request_permission".into()))
        );
        assert_eq!(
            head_fields(
                r#"{"jsonrpc":"2.0","method":"session/update","params":{"id":3,"update":{"content":"bbb"#
            ),
            (None, Some("session/update".into()))
        );
        assert_eq!(
            head_fields(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn","x":"cc"#),
            (None, None)
        );
        assert_eq!(
            head_fields(r#"{"id":"s\"1","result":{"#),
            (Some(json!("s\"1")), None)
        );
    }

    #[test]
    fn the_tail_of_a_long_line_gives_an_id_written_after_the_params_as_agy_writes_it() {
        let tail = |text: &str| tail_fields(text.as_bytes());
        // A request of `agy`'s and an answer to this side, cut in their
        // params and result.
        assert_eq!(
            tail(r#"aaaa\"bbb"}},"options":[{"optionId":"deny","kind":"reject_once"}]},"id":"1"}"#),
            (Some(json!("1")), None)
        );
        assert_eq!(tail("xx\"}}},\"id\":3}\n"), (Some(json!(3)), None));
        // Members after the nested one are read whatever their order.
        assert_eq!(
            tail(r#"x"},"method" : "session/request_permission", "id" : 12 , "jsonrpc":"2.0" }"#),
            (Some(json!(12)), Some("session/request_permission".into()))
        );
        // A string id with an escaped quote and backslash in it.
        assert_eq!(tail(r#"x"},"id":"p\"\\"}"#), (Some(json!("p\"\\")), None));
        // An id inside the params is not the message's.
        assert_eq!(tail(r#"x","id":"inner"}}"#), (None, None));
        assert_eq!(tail(r#"aaa"}}},"jsonrpc":"2.0"}"#), (None, None));
        // A tail that does not end a message gives nothing.
        assert_eq!(tail(r#","id":3"#), (None, None));
        assert_eq!(tail(""), (None, None));
    }
}
