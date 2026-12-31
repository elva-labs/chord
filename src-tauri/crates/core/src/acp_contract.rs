//! The driver against the Agent Client Protocol's published v1 schema, and
//! against what Antigravity CLI adds to it.
//!
//! The schema is kept beside the tests, with where it came from, so that
//! nothing is fetched. Each of its definitions names the method it belongs
//! to and the side that handles that method, which is all the check needs
//! to hold a line to the right definition: a request's or notification's
//! params by its method, an answer's result by the method of the request
//! it answers, an error by the protocol's error.
//!
//! What the driver writes is held to the schema with its open variants
//! taken out, those that take any value a later version may give, so that
//! an answer the protocol does not name yet is turned down; what an agent
//! writes, to the schema as published.
//!
//! What the driver writes: a [`Checked`] driver checks every line as it
//! goes, so every session the stand-in plays is checked, and one test
//! drives each path that writes a line and fails for a method named in the
//! driver's code that it did not see sent.
//!
//! What an agent may send: an example of each update kind, request and
//! notification the schema gives an agent, each held to the schema first,
//! is taken without the session failing, with members the schema does not
//! name added; so is each stop reason, the least answer to each request the
//! driver sends, and every message `agy` 1.5.20 and 1.5.24 were seen to
//! send.
//!
//! The schema lets any object carry members it does not name, so the check
//! cannot tell a misspelt optional member from an extension, and it ties no
//! answer to its request, which the check does by the methods' names. What
//! an agent means by a valid message, the check cannot say either: that is
//! the stand-in's tests.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use jsonschema::ValidatorMap;

use super::*;
use crate::adapter::NO_START;
use crate::antigravity_acp::{ANTIGRAVITY, ANTIGRAVITY_ACP};
use crate::integrated::Ran;

const SCHEMA: &str = include_str!("../fixtures/acp/schema-v1.json");
/// Every message `agy acp` wrote across two runs, on the oldest supported
/// release (1.5.20) and the latest verified release (1.5.24), but for its
/// answer to `session/list`, which named the user's other folders, and to
/// `session/set_model`, which is not ACP's and the driver never sends.
/// Each answer names the method of the request it answers.
const AGY_CAPTURES: [(&str, &str); 2] = [
    ("1.5.20", include_str!("../fixtures/acp/agy-1.5.20.jsonl")),
    ("1.5.24", include_str!("../fixtures/acp/agy-1.5.24.jsonl")),
];
/// The `_meta` fields and other members outside the schema that `agy`
/// takes or sends, as captured.
const AGY_EXTRAS: &str = include_str!("../fixtures/acp/agy-extras.json");

/// The side that writes a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Side {
    Client,
    Agent,
}

/// What a definition of the schema is for: the params of a request or a
/// notification, or the result of an answer, by the side that writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Part {
    Request(Side),
    Result(Side),
    Notification(Side),
}

pub(super) struct Schema {
    /// The schema as published, for what an agent writes.
    validators: ValidatorMap,
    /// The schema without its open variants, for what the client writes.
    closed: ValidatorMap,
    /// The definition of each part of each method.
    defs: BTreeMap<(Part, String), String>,
    whole: Value,
}

/// The schema, read once.
pub(super) fn schema() -> &'static Schema {
    static SCHEMA_READ: OnceLock<Schema> = OnceLock::new();
    SCHEMA_READ.get_or_init(|| {
        let whole: Value = serde_json::from_str(SCHEMA).expect("the schema is JSON");
        let validators = jsonschema::validator_map_for(&whole).expect("the schema compiles");
        let closed = jsonschema::validator_map_for(&closed(whole.clone()))
            .expect("the closed schema compiles");
        let mut defs = BTreeMap::new();
        for (name, def) in whole["$defs"].as_object().expect("the schema's $defs") {
            let (Some(method), Some(side)) = (def["x-method"].as_str(), def["x-side"].as_str())
            else {
                continue;
            };
            // `x-side` is the side that handles the method.
            let handled = match side {
                "agent" => vec![Side::Agent],
                "client" => vec![Side::Client],
                _ => vec![Side::Agent, Side::Client],
            };
            for handler in handled {
                let other = match handler {
                    Side::Agent => Side::Client,
                    Side::Client => Side::Agent,
                };
                let part = if name.ends_with("Request") {
                    Part::Request(other)
                } else if name.ends_with("Response") {
                    Part::Result(handler)
                } else if name.ends_with("Notification") {
                    Part::Notification(other)
                } else {
                    panic!("a definition of a method that is no request, answer or notification: {name}");
                };
                defs.insert((part, method.to_string()), name.clone());
            }
        }
        // The methods `agy` takes that the published schema does not have
        // yet, each held to the definitions their proposal reuses.
        for (method, pinned) in extras()["methods"].as_object().into_iter().flatten() {
            for (part, key) in [
                (Part::Request(Side::Client), "request"),
                (Part::Result(Side::Agent), "result"),
            ] {
                let def = pinned[key].as_str().expect("a pinned method's definition");
                assert!(whole["$defs"].get(def).is_some(), "the schema has no {def}");
                defs.insert((part, method.clone()), def.to_string());
            }
        }
        Schema {
            validators,
            closed,
            defs,
            whole,
        }
    })
}

/// The schema with each open variant taken out: the `anyOf` branches
/// titled `other`, which take any value a later version or an extension
/// may give, and the `value_id` branch of a setting's value, which takes
/// any `type` but `boolean`. A receiver must take these; a writer that
/// writes one today is wrong.
fn closed(mut value: Value) -> Value {
    fn close(value: &mut Value) {
        match value {
            Value::Object(object) => {
                if let Some(Value::Array(branches)) = object.get_mut("anyOf") {
                    branches.retain(|branch| branch["title"] != "other");
                    for branch in branches.iter_mut() {
                        if branch["title"] == "value_id" {
                            branch["not"] = json!({ "required": ["type"] });
                        }
                    }
                }
                object.values_mut().for_each(close);
            }
            Value::Array(items) => items.iter_mut().for_each(close),
            _ => {}
        }
    }
    close(&mut value);
    value
}

impl Schema {
    /// Why a value an agent writes is not of a definition, if it is not.
    pub(super) fn of(&self, def: &str, value: &Value) -> Result<(), String> {
        self.of_side(Side::Agent, def, value)
    }

    /// Why a value one side writes is not of a definition, if it is not.
    fn of_side(&self, side: Side, def: &str, value: &Value) -> Result<(), String> {
        let validators = match side {
            Side::Agent => &self.validators,
            Side::Client => &self.closed,
        };
        let validator = validators
            .get(&format!("#/$defs/{def}"))
            .unwrap_or_else(|| panic!("the schema has no {def}"));
        let errors: Vec<String> = validator
            .iter_errors(value)
            .take(3)
            .map(|error| format!("{} at {:?}", error, error.instance_path().as_str()))
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!("not a {def}: {}", errors.join("; ")))
        }
    }

    /// The methods with a definition for this part.
    fn methods(&self, part: Part) -> BTreeSet<String> {
        self.defs
            .keys()
            .filter(|(of, _)| *of == part)
            .map(|(_, method)| method.clone())
            .collect()
    }

    /// The values a definition's variants take for the member given, as
    /// the schema lists them by `const`.
    fn consts(&self, def: &str, member: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut stack = vec![&self.whole["$defs"][def]];
        while let Some(value) = stack.pop() {
            match value {
                Value::Object(object) => {
                    if let Some(name) = object
                        .get("properties")
                        .and_then(|properties| properties[member]["const"].as_str())
                    {
                        found.insert(name.to_string());
                    }
                    if let Some(name) = object.get("const").and_then(Value::as_str) {
                        if member.is_empty() {
                            found.insert(name.to_string());
                        }
                    }
                    stack.extend(object.values());
                }
                Value::Array(items) => stack.extend(items),
                _ => {}
            }
        }
        found
    }

    /// Whether a definition names a member among its properties.
    fn names(&self, def: &str, member: &str) -> bool {
        self.whole["$defs"][def]["properties"].get(member).is_some()
    }

    /// Checks a line one side wrote, the answer to a request of `answering`
    /// where it is one. What the line was, or why it is not the schema's.
    pub(super) fn check(
        &self,
        side: Side,
        line: &str,
        answering: Option<&str>,
    ) -> Result<String, String> {
        let message: Value =
            serde_json::from_str(line).map_err(|error| format!("not JSON: {error}"))?;
        // JSON-RPC asks for this of every message; the schema does not.
        if message["jsonrpc"] != "2.0" {
            return Err("no \"jsonrpc\": \"2.0\"".to_string());
        }
        let writer = match side {
            Side::Client => "Client",
            Side::Agent => "Agent",
        };
        let method = message["method"].as_str();
        let id = message.get("id").filter(|id| !id.is_null());
        let (envelope, part) = match (method, id) {
            (Some(_), Some(_)) => ("Request", Part::Request(side)),
            (Some(_), None) => ("Notification", Part::Notification(side)),
            (None, _) => ("Response", Part::Result(side)),
        };
        self.of_side(side, &format!("{writer}{envelope}"), &message)?;
        let Some(method) = method else {
            if message.get("error").is_some() {
                self.of_side(side, "Error", &message["error"])?;
                return Ok("error".to_string());
            }
            let Some(answering) = answering else {
                return Ok("result".to_string());
            };
            let def = self
                .defs
                .get(&(part, answering.to_string()))
                .ok_or_else(|| format!("the schema has no answer to {answering}"))?;
            self.of_side(side, def, &message["result"])?;
            return Ok(format!("result {answering}"));
        };
        let def = self.defs.get(&(part, method.to_string())).ok_or_else(|| {
            format!("{method} is no {envelope} the schema lets the {writer} send")
        })?;
        self.of_side(side, def, &message["params"])?;
        Ok(format!("{} {method}", envelope.to_lowercase()))
    }
}

/// What the lines a [`Checked`] driver saw were.
#[derive(Debug, Default)]
pub(super) struct Log {
    /// The driver's lines that are not the schema's, with why.
    pub broken: Vec<String>,
    /// What the driver's lines were, as [`Schema::check`] names them.
    pub sent: BTreeSet<String>,
    /// The agent's lines that are messages of a method the schema knows,
    /// or answers, and are not the schema's, with why.
    pub heard_broken: Vec<String>,
    /// The ids, as [`Checked`] compares them, under which the driver may
    /// answer a request the agent did not make or made once and answered:
    /// those a test sends wrong on purpose.
    pub unasked: BTreeSet<String>,
}

/// A driver whose every line is checked against the schema as it goes,
/// and every line it is given from the agent as well.
pub(super) struct Checked {
    inner: Box<dyn Driver>,
    log: Arc<Mutex<Log>>,
    /// The agent's requests not answered yet, by id, with their method.
    asked: HashMap<String, String>,
    /// The driver's requests not answered yet, likewise.
    sent: HashMap<String, String>,
}

impl Checked {
    pub(super) fn new(inner: Box<dyn Driver>, log: Arc<Mutex<Log>>) -> Self {
        Self {
            inner,
            log,
            asked: HashMap::new(),
            sent: HashMap::new(),
        }
    }

    /// An id as both sides compare it: `3` and `"3"` are the same request
    /// to the driver, which reads `agy`'s string ids so.
    fn key(id: &Value) -> String {
        id.as_str().map_or_else(|| id.to_string(), str::to_string)
    }

    fn heard(&mut self, line: &str) {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let id = message.get("id").filter(|id| !id.is_null()).map(Self::key);
        let answering = match (message["method"].as_str(), id) {
            (Some(method), Some(id)) => {
                self.asked.insert(id, method.to_string());
                None
            }
            (Some(method), None) if method.starts_with('_') => return,
            (Some(_), None) => None,
            (None, Some(id)) => match self.sent.remove(&id) {
                Some(method) => Some(method),
                None => return,
            },
            (None, None) => return,
        };
        // An extension of the agent's own, by the protocol's rule for them.
        // Its notifications are passed over above; its requests only here,
        // once kept among those asked, so the driver's answer has one.
        if message["method"]
            .as_str()
            .is_some_and(|m| m.starts_with('_'))
        {
            return;
        }
        if let Err(why) = schema().check(Side::Agent, line, answering.as_deref()) {
            let head: String = line.chars().take(400).collect();
            self.log
                .lock()
                .unwrap()
                .heard_broken
                .push(format!("{why}\n    in {head}"));
        }
    }

    fn sent(&mut self, text: &str) {
        for line in text.split('\n').filter(|line| !line.trim().is_empty()) {
            let message: Option<Value> = serde_json::from_str(line).ok();
            let mut unasked = None;
            let answering = message.as_ref().and_then(|message| {
                let id = Self::key(&message["id"]);
                match message["method"].as_str() {
                    Some(method) => {
                        if message.get("id").is_some() {
                            self.sent.insert(id, method.to_string());
                        }
                        None
                    }
                    None => {
                        let asked = self.asked.remove(&id);
                        if asked.is_none() {
                            unasked = Some(id);
                        }
                        asked
                    }
                }
            });
            let checked = schema().check(Side::Client, line, answering.as_deref());
            let mut log = self.log.lock().unwrap();
            if let Some(id) = unasked.filter(|id| !log.unasked.contains(id)) {
                log.broken.push(format!(
                    "an answer to no request, under {id}\n    in {line}"
                ));
            }
            match checked {
                Ok(what) => {
                    log.sent.insert(what);
                }
                Err(why) => log.broken.push(format!("{why}\n    in {line}")),
            }
        }
    }

    fn sent_all(&mut self, lines: &[String]) {
        for line in lines {
            self.sent(line);
        }
    }

    fn sending(&mut self, sending: &Sending) {
        match sending {
            Sending::Request { line, .. }
            | Sending::Line { line }
            | Sending::Begun { line, .. } => self.sent(line),
            Sending::Local { .. } => {}
        }
    }

    fn line(&mut self, line: Result<String, String>) -> Result<String, String> {
        if let Ok(line) = &line {
            self.sent(line);
        }
        line
    }
}

impl Driver for Checked {
    fn opening(&mut self) -> Vec<String> {
        let lines = self.inner.opening();
        self.sent_all(&lines);
        lines
    }

    fn read(&mut self, line: &str) -> Reading {
        self.heard(line);
        let out = self.inner.read(line);
        self.sent_all(&out.writes);
        out
    }

    fn awaiting_hold(&self) -> bool {
        self.inner.awaiting_hold()
    }

    fn interrupt_timeout(&self) -> Option<std::time::Duration> {
        self.inner.interrupt_timeout()
    }

    fn later(&mut self) -> Reading {
        self.inner.later()
    }

    fn takes_while_busy(&self) -> bool {
        self.inner.takes_while_busy()
    }

    fn message(&mut self, message: &str, text: &str, images: &[Image]) -> Result<String, String> {
        let line = self.inner.message(message, text, images);
        self.line(line)
    }

    fn steer(&mut self, message: &str, text: &str, images: &[Image]) -> Result<String, String> {
        let line = self.inner.steer(message, text, images);
        self.line(line)
    }

    fn send_now(&mut self, last: &str) -> Result<Sending, String> {
        let sending = self.inner.send_now(last);
        if let Ok(sending) = &sending {
            self.sending(sending);
        }
        sending
    }

    fn stop_to_deliver(&mut self) -> Result<Sending, String> {
        let sending = self.inner.stop_to_deliver();
        if let Ok(sending) = &sending {
            self.sending(sending);
        }
        sending
    }

    fn after_delivery(&mut self) -> Option<String> {
        let line = self.inner.after_delivery();
        if let Some(line) = &line {
            self.sent(line);
        }
        line
    }

    fn answer_or_refuse_checked(
        &mut self,
        request: &str,
        choice: Choice,
        message: Option<&str>,
        commit: &dyn Fn() -> Result<(), crate::integrated::Unused>,
    ) -> Result<(String, Option<String>), crate::integrated::Unused> {
        let (line, held) = self
            .inner
            .answer_or_refuse_checked(request, choice, message, commit)?;
        self.sent(&line);
        Ok((line, held))
    }

    fn answer_checked(
        &mut self,
        request: &str,
        choice: Choice,
        message: Option<&str>,
        commit: &dyn Fn() -> Result<(), crate::integrated::Unused>,
    ) -> Result<String, crate::integrated::Unused> {
        let line = self
            .inner
            .answer_checked(request, choice, message, commit)?;
        self.sent(&line);
        Ok(line)
    }

    fn reply_checked(
        &mut self,
        request: &str,
        answers: Option<&[Vec<String>]>,
        commit: &dyn Fn() -> Result<(), crate::integrated::Unused>,
    ) -> Result<String, crate::integrated::Unused> {
        let line = self.inner.reply_checked(request, answers, commit)?;
        self.sent(&line);
        Ok(line)
    }

    fn reply_in_chat(&mut self, request: &str) -> Result<String, String> {
        let line = self.inner.reply_in_chat(request);
        self.line(line)
    }

    fn control(&mut self, control: &Control) -> Result<Sending, String> {
        let sending = self.inner.control(control);
        if let Ok(sending) = &sending {
            self.sending(sending);
        }
        sending
    }

    fn forget(&mut self, key: &str) {
        self.inner.forget(key);
    }

    fn closing(&mut self) -> Vec<String> {
        let lines = self.inner.closing();
        self.sent_all(&lines);
        lines
    }

    fn skipping(&mut self, bytes: &[u8]) {
        self.inner.skipping(bytes);
    }

    fn does_without(&self, head: &[u8]) -> bool {
        self.inner.does_without(head)
    }

    fn skipped(&mut self) -> Reading {
        let out = self.inner.skipped();
        self.sent_all(&out.writes);
        out
    }

    fn runs_commands(&self) -> bool {
        self.inner.runs_commands()
    }

    fn run(
        &mut self,
        command: &str,
        text: &str,
        timeout: Duration,
        offered: bool,
    ) -> Result<String, String> {
        let line = self.inner.run(command, text, timeout, offered);
        self.line(line)
    }

    fn ran(&mut self, command: &str, ran: &Ran) -> Result<Option<String>, String> {
        let line = self.inner.ran(command, ran)?;
        if let Some(line) = &line {
            self.sent(line);
        }
        Ok(line)
    }

    fn command_turn(&mut self, next: Option<&str>) -> Option<(String, Vec<Event>)> {
        let (line, events) = self.inner.command_turn(next)?;
        self.sent(&line);
        Some((line, events))
    }

    fn before_prompt(&mut self) -> Option<crate::integrated::BeforePrompt> {
        self.inner.before_prompt()
    }

    fn command_queue(&self) -> Result<Vec<Value>, String> {
        self.inner.command_queue()
    }

    fn pending_commands(&self) -> bool {
        self.inner.pending_commands()
    }

    fn recording(&self) -> bool {
        self.inner.recording()
    }

    fn stop_command(&mut self, command: &str) -> Result<Option<String>, String> {
        let line = self.inner.stop_command(command);
        if let Ok(Some(line)) = &line {
            self.sent(line);
        }
        line
    }
}

/// An agent's protocol whose drivers are [`Checked`] into one log.
pub(super) struct CheckedAcp {
    pub acp: &'static Acp,
    pub log: Arc<Mutex<Log>>,
}

impl Protocol for CheckedAcp {
    fn name(&self) -> &'static str {
        self.acp.name()
    }

    fn command(&self, launch: &Launch) -> Result<Prepared, String> {
        self.acp.command(launch)
    }

    fn driver(&self, launch: &Launch) -> Box<dyn Driver> {
        Box::new(Checked::new(self.acp.driver(launch), Arc::clone(&self.log)))
    }

    fn resumed_mode(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
        session: &str,
    ) -> Option<String> {
        self.acp
            .resumed_mode(home, config_dir, env, folder, session)
    }

    fn trusted(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> bool {
        self.acp.trusted(home, config_dir, env, folder)
    }

    fn trust(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> Result<(), String> {
        self.acp.trust(home, config_dir, env, folder)
    }

    fn tools_configured(&self) -> Option<&'static str> {
        self.acp.tools_configured()
    }

    fn run_hook(&self) -> Option<crate::integrated::RunHook> {
        self.acp.run_hook()
    }
}

#[test]
fn the_check_turns_down_what_is_not_the_schema_s() {
    let schema = schema();
    let turned_down = [
        // A prompt with no prompt, and one to no session.
        (
            Side::Client,
            r#"{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":"s"}}"#,
            None,
        ),
        (
            Side::Client,
            r#"{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"prompt":[]}}"#,
            None,
        ),
        // A method the client does not send, and one no side has.
        (
            Side::Client,
            r#"{"jsonrpc":"2.0","id":4,"method":"session/request_permission","params":{}}"#,
            None,
        ),
        (
            Side::Client,
            r#"{"jsonrpc":"2.0","method":"session/hurry","params":{}}"#,
            None,
        ),
        // A permission answered with an outcome that is none of its kinds.
        (
            Side::Client,
            r#"{"jsonrpc":"2.0","id":"p1","result":{"outcome":{"outcome":"maybe"}}}"#,
            Some("session/request_permission"),
        ),
        // A question answered, and a setting set, in a form the schema
        // keeps open for later versions and extensions, which a client
        // writing today has no business with.
        (
            Side::Client,
            r#"{"jsonrpc":"2.0","id":"e1","result":{"action":"accepted"}}"#,
            Some("elicitation/create"),
        ),
        (
            Side::Client,
            r#"{"jsonrpc":"2.0","id":5,"method":"session/set_config_option","params":{"sessionId":"s","configId":"mode","type":"select","value":"plan"}}"#,
            None,
        ),
        // An error with no code, and a line that is no JSON-RPC.
        (
            Side::Client,
            r#"{"jsonrpc":"2.0","id":1,"error":{"message":"no"}}"#,
            None,
        ),
        (
            Side::Client,
            r#"{"id":1,"method":"initialize","params":{"protocolVersion":1}}"#,
            None,
        ),
        // An agent's update of a kind the schema lacks, and a turn's end
        // with no reason.
        (
            Side::Agent,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"hologram"}}}"#,
            None,
        ),
        (
            Side::Agent,
            r#"{"jsonrpc":"2.0","id":3,"result":{}}"#,
            Some("session/prompt"),
        ),
    ];
    for (side, line, answering) in turned_down {
        assert!(
            schema.check(side, line, answering).is_err(),
            "taken as the schema's: {line}"
        );
    }
    assert_eq!(
        schema.check(
            Side::Client,
            r#"{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":"s","prompt":[{"type":"text","text":"hi"}]}}"#,
            None
        ),
        Ok("request session/prompt".to_string())
    );
    // An answer the driver writes to a request the agent never made.
    let log = Arc::new(Mutex::new(Log::default()));
    let mut checked = Checked::new(
        Drive::new(&ANTIGRAVITY_ACP, |_| {}).driver,
        Arc::clone(&log),
    );
    checked.sent(r#"{"jsonrpc":"2.0","id":"x","result":{"outcome":{"outcome":"cancelled"}}}"#);
    let broken = std::mem::take(&mut log.lock().unwrap().broken);
    assert!(
        matches!(&broken[..], [why] if why.starts_with("an answer to no request")),
        "{broken:?}"
    );
    // What the client may not write, an agent may, and the driver takes.
    assert_eq!(
        schema.of("CreateElicitationResponse", &json!({"action": "accepted"})),
        Ok(())
    );
    assert!(schema
        .check(
            Side::Client,
            r#"{"jsonrpc":"2.0","id":5,"method":"session/set_config_option","params":{"sessionId":"s","configId":"mode","value":"plan"}}"#,
            None
        )
        .is_ok());
}

// Driving the driver by hand.

const SESSION: &str = "s";

/// What `agy acp` 1.5.24 advertises, as captured.
fn agy_caps() -> Value {
    json!({
        "loadSession": true,
        "promptCapabilities": {"image": true, "audio": false, "embeddedContext": true},
        "sessionCapabilities": {"resume": {}, "close": {}, "load": {}, "list": {}, "additionalDirectories": {}, "fork": {}},
        "_meta": {"antigravity": {"tier": true, "systemPrompt": {"append": true}}},
    })
}

/// `agy`'s config options, cut down, on the values given.
fn options(model: &str, effort: &str, mode: &str) -> Value {
    let select = |id: &str, current: &str, values: &[&str]| {
        json!({
            "id": id, "name": id, "category": id, "type": "select", "currentValue": current,
            "options": values.iter().map(|value| json!({"value": value, "name": value})).collect::<Vec<_>>(),
        })
    };
    json!([
        select("model", model, &["gemini-4-neon", "gemini-4-carbon"]),
        select("thought_level", effort, &["low", "medium", "high"]),
        select("mode", mode, &["default", "accept-edits", "auto", "plan"]),
    ])
}

struct Drive {
    driver: Box<dyn Driver>,
    log: Arc<Mutex<Log>>,
}

impl Drive {
    fn new(acp: &'static Acp, adjust: impl FnOnce(&mut Launch)) -> Self {
        let env = HashMap::new();
        let mut launch = Launch {
            policy: None,
            registry: crate::adapter::test_registry(),
            project: Path::new("/w"),
            env: &env,
            session: None,
            token: None,
            resume: false,
            model: None,
            mode: None,
            effort: None,
            config_dir: None,
            tool_server: Some(Path::new("/chord/bin/chord-remote")),
            orchestrator: false,
            instructions: None,
            start_only: false,
            resume_at: None,
            fork: None,
            reads_only: false,
            home: None,
            start: &NO_START,
            agent: &crate::integrated::NO_AGENT_SETTINGS,
        };
        adjust(&mut launch);
        let log = Arc::new(Mutex::new(Log::default()));
        let driver = CheckedAcp {
            acp,
            log: Arc::clone(&log),
        }
        .driver(&launch);
        Self { driver, log }
    }

    fn read(&mut self, message: Value) -> Reading {
        let mut message = message;
        message["jsonrpc"] = json!("2.0");
        self.driver.read(&message.to_string())
    }

    /// Answers the request a line written holds.
    fn answer(&mut self, line: &str, result: Value) -> Reading {
        let id = id_of(line);
        self.read(json!({"id": id, "result": result}))
    }

    fn update(&mut self, update: Value) -> Reading {
        self.read(
            json!({"method": "session/update", "params": {"sessionId": SESSION, "update": update}}),
        )
    }

    /// The handshake and the opening answered as `agy` answers them, and
    /// the settings Chord holds made, each answered.
    fn open(&mut self, caps: Value) -> Vec<String> {
        let mut written = vec![];
        let opening = self.driver.opening();
        let out = self.answer(
            &opening[0],
            json!({"protocolVersion": 1, "agentCapabilities": caps}),
        );
        assert!(out.fatal.is_none(), "{:?}", out.fatal);
        let mut out = self.answer(
            &out.writes[0],
            json!({"sessionId": SESSION, "configOptions": options("gemini-4-neon", "high", "default")}),
        );
        let (mut model, mut effort, mut mode) = ("gemini-4-neon", "high", "default");
        while let Some(line) = out.writes.pop() {
            written.push(line.clone());
            let set: Value = serde_json::from_str(&line).unwrap();
            let value = set["params"]["value"].as_str().unwrap().to_string();
            match set["params"]["configId"].as_str().unwrap() {
                "model" => model = leak(value),
                "thought_level" => effort = leak(value),
                _ => mode = leak(value),
            }
            out = self.answer(
                &line,
                json!({"configOptions": options(model, effort, mode)}),
            );
        }
        assert!(
            out.events
                .iter()
                .any(|event| matches!(event, Event::Ready { .. })),
            "{:?}",
            out.events
        );
        written
    }

    fn sent(&self) -> BTreeSet<String> {
        self.log.lock().unwrap().sent.clone()
    }

    fn assert_clean(&self) {
        let log = self.log.lock().unwrap();
        assert!(
            log.broken.is_empty(),
            "lines the driver wrote that are not ACP's:\n{}",
            log.broken.join("\n")
        );
    }
}

fn leak(value: String) -> &'static str {
    Box::leak(value.into_boxed_str())
}

fn id_of(line: &str) -> Value {
    serde_json::from_str::<Value>(line).unwrap()["id"].clone()
}

fn line_of<'a>(lines: &'a [String], method: &str) -> &'a str {
    lines
        .iter()
        .find(|line| line.contains(&format!(r#""method":"{method}""#)))
        .unwrap_or_else(|| panic!("no {method} in {lines:?}"))
}

/// A permission request as `agy` writes it.
fn permission(id: &str, session: &str) -> Value {
    json!({"id": id, "method": "session/request_permission", "params": {
        "sessionId": session,
        "toolCall": {"toolCallId": format!("call-{id}"), "name": "run_command", "kind": "execute",
            "title": "ls", "args": {"CommandLine": "ls"}, "rawInput": {"CommandLine": "ls"}},
        "options": [
            {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
        ],
    }})
}

/// A question form as `agy` writes it.
fn question(id: &str) -> Value {
    json!({"id": id, "method": "elicitation/create", "params": {
        "sessionId": SESSION, "toolCallId": "call-q", "mode": "form", "message": "The agent has a question.",
        "requestedSchema": {"type": "object", "properties": {
            "q1": {"type": "string", "title": "Which color?", "oneOf": [{"const": "1", "title": "Red"}, {"const": "2", "title": "Blue"}]},
            "q1_other": {"type": "string", "title": "Other"},
        }},
    }})
}

fn asked_key(out: &Reading) -> String {
    out.events
        .iter()
        .find_map(|event| match event {
            Event::PermissionAsked { request, .. } | Event::QuestionAsked { request, .. } => {
                Some(request.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("nothing asked in {:?}", out.events))
}

/// An agent that stops a turn for a prompt sent into it and takes no
/// `_meta`, so its instructions go with the first prompt.
static PLAIN: Profile = Profile {
    busy: Busy::Aborts,
    meta: Meta {
        system_prompt_append: None,
        tier: None,
    },
    ..ANTIGRAVITY
};

static PLAIN_ACP: Acp = Acp::new(&PLAIN);

/// The methods named in the driver's code: every string that is a method's
/// name by the protocol's pattern for one.
fn methods_named() -> BTreeSet<String> {
    let code = [
        include_str!("acp.rs"),
        include_str!("acp_asks.rs"),
        include_str!("acp_config.rs"),
        include_str!("acp_rpc.rs"),
    ];
    let is_method = |text: &str| {
        text == "initialize"
            || text == "authenticate"
            || text == "logout"
            || text.split_once('/').is_some_and(|(scope, name)| {
                !scope.is_empty()
                    && !name.is_empty()
                    && scope
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c == '$' || c == '_')
                    && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            })
    };
    let mut named = BTreeSet::new();
    for code in code {
        for (at, piece) in code.split('"').enumerate() {
            // Every other piece is inside a string literal, give or take
            // an escaped quote, which no method name holds.
            if at % 2 == 1 && is_method(piece) {
                named.insert(piece.to_string());
            }
        }
    }
    named
}

#[test]
fn every_line_the_driver_writes_is_the_schema_s() {
    let mut sent = BTreeSet::new();

    // A new conversation with instructions, put on other settings than the
    // agent's, through a turn with each kind of request answered.
    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
        launch.instructions = Some("Answer in one line.");
        launch.model = Some("gemini-4-carbon");
        launch.effort = Some("low");
        launch.mode = Some("accept-edits");
    });
    let set = drive.open(agy_caps());
    assert_eq!(set.len(), 3, "{set:?}");
    let image = Image {
        media_type: "image/png".into(),
        data: "aGk=".into(),
        at: None,
        picture: None,
    };
    let first = drive
        .driver
        .message("m1", "hello", std::slice::from_ref(&image))
        .unwrap();
    drive.update(
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "a"}}),
    );
    let steered = drive.driver.steer("m2", "and this", &[]).unwrap();
    let out = drive.read(permission("p1", SESSION));
    drive
        .driver
        .answer(&asked_key(&out), Choice::Allow, None)
        .unwrap();
    let out = drive.read(permission("p2", SESSION));
    drive
        .driver
        .answer(&asked_key(&out), Choice::Deny, None)
        .unwrap();
    let out = drive.read(question("q1"));
    drive
        .driver
        .reply(&asked_key(&out), Some(&[vec!["Blue".into()]]))
        .unwrap();
    let out = drive.read(question("q2"));
    drive
        .driver
        .reply(&asked_key(&out), Some(&[vec!["Green, please".into()]]))
        .unwrap();
    let out = drive.read(question("q3"));
    drive.driver.reply(&asked_key(&out), None).unwrap();
    // Requests it was not offered, one under an id that waits already,
    // and one with an id that is no id: the refusal of the second "p3" is
    // taken as the answer to the first, and the one with no id is answered
    // under none.
    drive
        .log
        .lock()
        .unwrap()
        .unasked
        .extend(["p3", "null"].map(String::from));
    drive.read(json!({"id": 7, "method": "fs/read_text_file", "params": {"sessionId": SESSION, "path": "/w/a"}}));
    drive.read(permission("p3", SESSION));
    drive.read(permission("p3", SESSION));
    drive.read(json!({"id": {"no": 1}, "method": "terminal/create", "params": {}}));
    // One the agent withdraws, and a subagent's.
    drive.read(json!({"method": "$/cancel_request", "params": {"requestId": "p3"}}));
    drive.read(permission("p4", "a-subagent"));
    // Every setting, and reading only, while the turn runs: a change asks
    // the agent, and a setting it holds already is settled here.
    for (control, asks) in [
        (Control::SetModel("gemini-4-neon".into()), Some("model")),
        (Control::SetEffort("high".into()), None),
        (Control::SetMode("default".into()), None),
        (Control::SetReadsOnly(true), Some("mode")),
    ] {
        let sending = drive.driver.control(&control);
        if let (Ok(Sending::Local { .. }), None) = (&sending, asks) {
            continue;
        }
        let Ok(Sending::Request { line, .. }) = sending else {
            panic!("{control:?} gave {sending:?}");
        };
        let set: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(set["params"]["configId"].as_str(), asks, "{line}");
        let value = set["params"]["value"].as_str().unwrap();
        let current = |id: &str, default: &str| {
            if set["params"]["configId"] == id {
                value.to_string()
            } else {
                default.to_string()
            }
        };
        drive.answer(
            &line,
            json!({"configOptions": options(&current("model", "gemini-4-neon"), &current("thought_level", "high"), &current("mode", "default"))}),
        );
    }
    drive.driver.control(&Control::Interrupt).unwrap();
    for prompt in [&first, &steered] {
        drive.answer(prompt, json!({"stopReason": "cancelled"}));
    }
    // A turn stopped by the user's Cancel on a request.
    let line = drive.driver.message("m3", "again", &[]).unwrap();
    let out = drive.read(permission("p5", SESSION));
    drive
        .driver
        .answer(&asked_key(&out), Choice::Cancel, None)
        .unwrap();
    drive.answer(&line, json!({"stopReason": "cancelled"}));
    // Lines too long to read: a permission request, a question, another
    // request, and an answer. The check never sees the requests the
    // driver answers from their heads.
    drive.driver.message("m4", "more", &[]).unwrap();
    drive
        .log
        .lock()
        .unwrap()
        .unasked
        .extend(["p6", "q6", "8"].map(String::from));
    for head in [
        r#"{"jsonrpc":"2.0","id":"p6","method":"session/request_permission","params":{"x":""#,
        r#"{"jsonrpc":"2.0","id":"q6","method":"elicitation/create","params":{"x":""#,
        r#"{"jsonrpc":"2.0","id":8,"method":"fs/write_text_file","params":{"x":""#,
    ] {
        drive.driver.skipping(head.as_bytes());
        drive.driver.skipping(&[b'x'; 8192]);
        drive.driver.skipped();
    }
    drive.driver.closing();
    drive.assert_clean();
    sent.extend(drive.sent());

    // A conversation gone on with by resume, with its instructions.
    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
        launch.instructions = Some("Answer in one line.");
        launch.session = Some(SESSION);
        launch.resume = true;
    });
    drive.open(agy_caps());
    drive.assert_clean();
    sent.extend(drive.sent());

    // By load, from an agent that offers nothing more.
    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
        launch.instructions = Some("Answer in one line.");
        launch.session = Some(SESSION);
        launch.resume = true;
    });
    let opening = drive.driver.opening();
    let out = drive.answer(
        &opening[0],
        json!({"protocolVersion": 1, "agentCapabilities": {"loadSession": true}}),
    );
    line_of(&out.writes, "session/load");
    drive.answer(&out.writes[0], json!({}));
    drive.assert_clean();
    sent.extend(drive.sent());

    // An agent that gives its modes the older way, and takes instructions
    // only with the first prompt, and stops a turn for a steered message.
    let mut drive = Drive::new(&PLAIN_ACP, |launch| {
        launch.instructions = Some("Answer in one line.");
        launch.mode = Some("accept-edits");
    });
    let opening = drive.driver.opening();
    let out = drive.answer(
        &opening[0],
        json!({"protocolVersion": 1, "agentCapabilities": {}}),
    );
    let out = drive.answer(
        &out.writes[0],
        json!({"sessionId": SESSION, "modes": {"currentModeId": "default", "availableModes": [
            {"id": "default", "name": "Default"}, {"id": "accept-edits", "name": "Accept edits"}]}}),
    );
    let set = line_of(&out.writes, "session/set_mode").to_string();
    drive.answer(&set, json!({}));
    let prompt = drive.driver.message("m1", "hello", &[]).unwrap();
    let prompt: Value = serde_json::from_str(&prompt).unwrap();
    assert_eq!(prompt["params"]["prompt"][0]["text"], "Answer in one line.");
    drive.update(
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "a"}}),
    );
    drive.driver.steer("m2", "and this", &[]).unwrap();
    drive.assert_clean();
    sent.extend(drive.sent());

    // A fork, on an agent that offers one.
    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
        launch.fork = Some(SESSION);
    });
    let opening = drive.driver.opening();
    let out = drive.answer(
        &opening[0],
        json!({"protocolVersion": 1, "agentCapabilities": {"sessionCapabilities": {"fork": {}}}}),
    );
    let fork = line_of(&out.writes, "session/fork").to_string();
    let out = drive.answer(&fork, json!({"sessionId": "the-fork"}));
    assert!(out.fatal.is_none(), "{:?}", out.fatal);
    sent.extend(drive.sent());

    let wanted = [
        "request initialize",
        "request session/new",
        "request session/resume",
        "request session/load",
        "request session/set_config_option",
        "request session/set_mode",
        "request session/prompt",
        "request session/close",
        "request session/fork",
        "notification session/cancel",
        "result session/request_permission",
        "result elicitation/create",
        "error",
    ];
    for what in wanted {
        assert!(sent.contains(what), "never sent: {what}; sent {sent:#?}");
    }
    // A method named in the driver is one it was seen sending here, or one
    // the schema has the agent send, which the driver reads.
    let schema = schema();
    let theirs: BTreeSet<String> = schema
        .methods(Part::Request(Side::Agent))
        .into_iter()
        .chain(schema.methods(Part::Notification(Side::Agent)))
        .collect();
    for method in methods_named() {
        let seen = sent.contains(&format!("request {method}"))
            || sent.contains(&format!("notification {method}"));
        assert!(
            seen || theirs.contains(&method),
            "the driver names {method}, which this test never saw it send and the schema does not have the agent send"
        );
    }
}

// What an agent may send.

/// An example of each update kind, request and notification the schema
/// lets an agent send, with only what the schema asks of it.
fn agent_examples() -> BTreeMap<&'static str, Value> {
    let text = json!({"type": "text", "text": "hi"});
    BTreeMap::from([
        ("user_message_chunk", json!({"content": text})),
        ("agent_message_chunk", json!({"content": text})),
        ("agent_thought_chunk", json!({"content": text})),
        ("tool_call", json!({"toolCallId": "c1", "title": "ls"})),
        ("tool_call_update", json!({"toolCallId": "c1"})),
        (
            "plan",
            json!({"entries": [{"content": "Read", "priority": "high", "status": "pending"}]}),
        ),
        (
            "plan_update",
            json!({"plan": {"type": "markdown", "planId": "p1", "content": "- Read"}}),
        ),
        ("plan_removed", json!({"planId": "p1"})),
        (
            "available_commands_update",
            json!({"availableCommands": []}),
        ),
        ("current_mode_update", json!({"currentModeId": "plan"})),
        ("config_option_update", json!({"configOptions": []})),
        ("session_info_update", json!({})),
        ("usage_update", json!({"used": 10, "size": 100})),
        ("notice", json!({"severity": "info", "title": "Heads up"})),
        (
            "compaction_update",
            json!({"compactionId": "k1", "status": "in_progress"}),
        ),
        (
            "compaction_summary_chunk",
            json!({"compactionId": "k1", "content": text}),
        ),
        ("subagent_update", json!({"sessionId": "sub-1"})),
        ("session_message", json!({"messageId": "m1"})),
        (
            "session_message_chunk",
            json!({"messageId": "m1", "content": text}),
        ),
        (
            "fs/read_text_file",
            json!({"sessionId": SESSION, "path": "/w/a"}),
        ),
        (
            "fs/write_text_file",
            json!({"sessionId": SESSION, "path": "/w/a", "content": "x"}),
        ),
        (
            "terminal/create",
            json!({"sessionId": SESSION, "command": "ls"}),
        ),
        (
            "terminal/output",
            json!({"sessionId": SESSION, "terminalId": "t1"}),
        ),
        (
            "terminal/release",
            json!({"sessionId": SESSION, "terminalId": "t1"}),
        ),
        (
            "terminal/wait_for_exit",
            json!({"sessionId": SESSION, "terminalId": "t1"}),
        ),
        (
            "terminal/kill",
            json!({"sessionId": SESSION, "terminalId": "t1"}),
        ),
        (
            "session/request_permission",
            json!({"sessionId": SESSION, "toolCall": {"toolCallId": "c1"}, "options": [
                {"optionId": "no", "name": "No", "kind": "reject_once"}]}),
        ),
        (
            "elicitation/create",
            json!({"sessionId": SESSION, "mode": "form", "message": "Which?", "requestedSchema": {"type": "object", "properties": {}}}),
        ),
        ("session/update", Value::Null),
        ("elicitation/complete", json!({"elicitationId": "e1"})),
        ("$/cancel_request", json!({"requestId": "r1"})),
    ])
}

/// A driver with a conversation open and a turn running, its prompt the
/// third request.
fn in_turn() -> Drive {
    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |_| {});
    drive.open(agy_caps());
    drive.driver.message("m1", "hello", &[]).unwrap();
    drive
}

/// The same message with members the schema does not name, at its top and
/// in what it carries.
fn with_unknown_members(mut message: Value) -> Value {
    message["_meta"] = json!({"someone": {"else": true}});
    message["hologram"] = json!([1, 2, 3]);
    let inner = if message["params"]["update"].is_object() {
        &mut message["params"]["update"]
    } else {
        &mut message["params"]
    };
    if let Value::Object(fields) = inner {
        fields.insert("_meta".into(), json!({"x": 1}));
        fields.insert("frames".into(), json!({"y": [null]}));
    }
    message
}

/// Takes a message of the agent's in a running turn: nothing fails, a
/// request is answered or put to the user, and the turn still ends.
fn taken_in_a_turn(message: Value) {
    let line = message.to_string();
    let mut drive = in_turn();
    let out = drive.driver.read(&line);
    assert!(out.fatal.is_none(), "{line}: {:?}", out.fatal);
    let heard = std::mem::take(&mut drive.log.lock().unwrap().heard_broken);
    assert!(heard.is_empty(), "taken as not ACP's: {heard:?}");
    if let (Some(_), Some(id)) = (message["method"].as_str(), message.get("id")) {
        let answered = out.writes.iter().any(|written| id_of(written) == *id);
        let asked = out.events.iter().any(|event| {
            matches!(
                event,
                Event::PermissionAsked { .. } | Event::QuestionAsked { .. }
            )
        });
        assert!(answered || asked, "{line} was neither answered nor asked");
    }
    let out = drive.read(json!({"id": 3, "result": {"stopReason": "end_turn"}}));
    assert!(
        out.events
            .iter()
            .any(|event| matches!(event, Event::TurnEnded { .. })),
        "the turn did not end after {line}: {:?}",
        out.events
    );
    drive.assert_clean();
}

#[test]
fn every_update_request_and_notification_an_agent_may_send_is_taken() {
    let schema = schema();
    let kinds = schema.consts("SessionUpdate", "sessionUpdate");
    let methods: BTreeSet<String> = schema
        .methods(Part::Request(Side::Agent))
        .into_iter()
        .chain(schema.methods(Part::Notification(Side::Agent)))
        .collect();
    let examples = agent_examples();
    let named: BTreeSet<String> = examples.keys().map(|name| name.to_string()).collect();
    let all: BTreeSet<String> = kinds.iter().chain(&methods).cloned().collect();
    assert_eq!(
        named, all,
        "an example for each update kind and method the schema gives an agent, and no other"
    );
    let mut id = 100;
    for (name, example) in examples {
        let message = if kinds.contains(name) {
            let mut update = example;
            update["sessionUpdate"] = json!(name);
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": SESSION, "update": update}})
        } else if name == "session/update" {
            continue;
        } else if schema
            .defs
            .contains_key(&(Part::Request(Side::Agent), name.to_string()))
        {
            id += 1;
            json!({"jsonrpc": "2.0", "id": id, "method": name, "params": example})
        } else {
            json!({"jsonrpc": "2.0", "method": name, "params": example})
        };
        for message in [message.clone(), with_unknown_members(message)] {
            schema
                .check(Side::Agent, &message.to_string(), None)
                .unwrap_or_else(|why| panic!("the example of {name} is not the schema's: {why}"));
            taken_in_a_turn(message);
        }
    }
}

#[test]
fn a_form_s_required_question_left_blank_is_refused_and_still_waits() {
    let mut drive = in_turn();
    let out = drive.read(
        json!({"id": "f1", "method": "elicitation/create", "params": {
            "sessionId": SESSION, "toolCallId": "call-f", "mode": "form", "message": "Fill it in.",
            "requestedSchema": {"type": "object", "required": ["name"], "properties": {
                "name": {"type": "string", "title": "Name"},
                "notes": {"type": "string", "title": "Notes"},
            }},
        }}),
    );
    let request = asked_key(&out);
    let error = drive
        .driver
        .reply(&request, Some(&[vec![], vec!["Later".into()]]))
        .unwrap_err();
    assert!(error.contains("has no answer"), "{error}");
    let line: Value = serde_json::from_str(
        &drive
            .driver
            .reply(&request, Some(&[vec!["Al".into()], vec![]]))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(line["id"], "f1");
    assert_eq!(
        line["result"],
        json!({"action": "accept", "content": {"name": "Al"}})
    );
}

#[test]
fn every_stop_reason_ends_the_turn_once() {
    let schema = schema();
    let reasons = schema.consts("StopReason", "");
    assert!(reasons.contains("end_turn") && reasons.contains("cancelled"));
    for reason in reasons {
        let answer = json!({"stopReason": reason});
        schema.of("PromptResponse", &answer).unwrap();
        let mut drive = in_turn();
        let out = drive.read(json!({"id": 3, "result": answer}));
        let ended = out
            .events
            .iter()
            .filter(|event| matches!(event, Event::TurnEnded { .. }))
            .count();
        assert_eq!(ended, 1, "{reason}");
        // The next turn goes as the first did.
        drive.driver.message("m2", "again", &[]).unwrap();
        let out = drive.read(json!({"id": 4, "result": {"stopReason": "end_turn"}}));
        assert!(out
            .events
            .iter()
            .any(|event| matches!(event, Event::TurnEnded { .. })));
    }
}

#[test]
fn the_least_answer_the_schema_allows_to_each_request_opens_and_runs_a_session() {
    let schema = schema();
    let least = |method: &str, result: Value| {
        let def = &schema.defs[&(Part::Result(Side::Agent), method.to_string())];
        schema
            .of(def, &result)
            .unwrap_or_else(|why| panic!("{method}: {why}"));
        result
    };
    for resume in [false, true] {
        let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
            if resume {
                launch.session = Some(SESSION);
                launch.resume = true;
            }
        });
        let opening = drive.driver.opening();
        let caps = if resume {
            json!({"loadSession": true})
        } else {
            json!({})
        };
        let out = drive.answer(
            &opening[0],
            least("initialize", json!({"protocolVersion": 1})),
        );
        assert!(out.fatal.is_some() == resume, "{:?}", out.fatal);
        if resume {
            // An agent that does not offer to load is told apart; one that
            // does is gone on with.
            let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
                launch.session = Some(SESSION);
                launch.resume = true;
            });
            let opening = drive.driver.opening();
            let out = drive.answer(
                &opening[0],
                json!({"protocolVersion": 1, "agentCapabilities": caps}),
            );
            let out = drive.answer(&out.writes[0], least("session/load", json!({})));
            assert!(out.events.iter().any(
                |event| matches!(event, Event::Ready { session_id, .. } if session_id == SESSION)
            ));
            continue;
        }
        let out = drive.answer(
            &out.writes[0],
            least("session/new", json!({"sessionId": SESSION})),
        );
        assert!(out
            .events
            .iter()
            .any(|event| matches!(event, Event::Ready { .. })));
        let line = drive.driver.message("m1", "hello", &[]).unwrap();
        let out = drive.answer(
            &line,
            least("session/prompt", json!({"stopReason": "end_turn"})),
        );
        assert!(out.events.iter().any(|event| matches!(
            event,
            Event::TurnEnded {
                outcome: Outcome::Done,
                ..
            }
        )));
        // A change the agent offers no option for is refused here, and an
        // answer to a close is passed over.
        assert!(drive
            .driver
            .control(&Control::SetModel("x".into()))
            .is_err());
        let closed = least("session/close", json!({}));
        let out = drive.read(json!({"id": 99, "result": closed}));
        assert!(out.events.is_empty() && out.writes.is_empty());
        drive.assert_clean();
    }

    // A turn runs after each of the rest.
    let runs = |drive: &mut Drive| {
        let line = drive.driver.message("m2", "again", &[]).unwrap();
        let out = drive.answer(
            &line,
            least("session/prompt", json!({"stopReason": "end_turn"})),
        );
        assert!(out.fatal.is_none(), "{:?}", out.fatal);
        assert!(out.events.iter().any(|event| matches!(
            event,
            Event::TurnEnded {
                outcome: Outcome::Done,
                ..
            }
        )));
        drive.assert_clean();
    };

    // A resume, on an agent that offers one.
    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
        launch.session = Some(SESSION);
        launch.resume = true;
    });
    let opening = drive.driver.opening();
    let out = drive.answer(
        &opening[0],
        json!({"protocolVersion": 1, "agentCapabilities": {"sessionCapabilities": {"resume": {}}}}),
    );
    let resume = line_of(&out.writes, "session/resume").to_string();
    let out = drive.answer(&resume, least("session/resume", json!({})));
    assert!(out.fatal.is_none(), "{:?}", out.fatal);
    assert!(out
        .events
        .iter()
        .any(|event| matches!(event, Event::Ready { session_id, .. } if session_id == SESSION)));
    runs(&mut drive);

    // A setting, on an agent that offers it.
    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |_| {});
    drive.open(agy_caps());
    let Ok(Sending::Request { line, .. }) = drive
        .driver
        .control(&Control::SetModel("gemini-4-carbon".into()))
    else {
        panic!("no request to change the model");
    };
    let out = drive.answer(
        &line,
        least("session/set_config_option", json!({"configOptions": []})),
    );
    assert!(out.fatal.is_none(), "{:?}", out.fatal);
    runs(&mut drive);

    // A mode, on an agent that gives its modes the older way.
    let mut drive = Drive::new(&PLAIN_ACP, |launch| {
        launch.mode = Some("accept-edits");
    });
    let opening = drive.driver.opening();
    let out = drive.answer(
        &opening[0],
        json!({"protocolVersion": 1, "agentCapabilities": {}}),
    );
    let out = drive.answer(
        &out.writes[0],
        json!({"sessionId": SESSION, "modes": {"currentModeId": "default", "availableModes": [
            {"id": "default", "name": "Default"}, {"id": "accept-edits", "name": "Accept edits"}]}}),
    );
    let set = line_of(&out.writes, "session/set_mode").to_string();
    let out = drive.answer(&set, least("session/set_mode", json!({})));
    assert!(out.fatal.is_none(), "{:?}", out.fatal);
    runs(&mut drive);
}

// What `agy` sent.

/// The messages of one capture, each with the method it answers where it is
/// an answer.
fn agy_said(capture: &str) -> Vec<(Option<String>, Value)> {
    capture
        .lines()
        .map(|line| {
            let entry: Value = serde_json::from_str(line).unwrap();
            (
                entry["answers"].as_str().map(str::to_string),
                entry["message"].clone(),
            )
        })
        .collect()
}

/// A message of the agent's as if it were this conversation's.
fn as_ours(mut message: Value) -> Value {
    if message["params"]["sessionId"].is_string() {
        message["params"]["sessionId"] = json!(SESSION);
    }
    if message["result"]["sessionId"].is_string() {
        message["result"]["sessionId"] = json!(SESSION);
    }
    message
}

#[test]
fn every_message_agy_sent_is_the_schema_s_and_the_driver_takes_it() {
    let schema = schema();
    for (version, capture) in AGY_CAPTURES {
        let said = agy_said(capture);
        assert!(said.len() > 100, "{version}");
        let mut broken = vec![];
        for (answers, message) in &said {
            if let Err(why) = schema.check(Side::Agent, &message.to_string(), answers.as_deref()) {
                broken.push(format!("{version}: {why}\n    in {message}"));
            }
        }
        assert!(
            broken.is_empty(),
            "agy {version} messages that are not ACP's:\n{}",
            broken.join("\n")
        );
        for (answers, message) in said {
            let message = as_ours(message);
            match answers.as_deref() {
                None => taken_in_a_turn(message),
                Some("initialize") => {
                    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |_| {});
                    let opening = drive.driver.opening();
                    let out = drive.answer(&opening[0], message["result"].clone());
                    assert!(out.fatal.is_none(), "{version}: {:?}", out.fatal);
                    line_of(&out.writes, "session/new");
                }
                Some(opening @ ("session/new" | "session/resume" | "session/load")) => {
                    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
                        if opening != "session/new" {
                            launch.session = Some(SESSION);
                            launch.resume = true;
                        }
                    });
                    let first = drive.driver.opening();
                    let caps = if opening == "session/load" {
                        json!({"loadSession": true})
                    } else {
                        agy_caps()
                    };
                    let out = drive.answer(
                        &first[0],
                        json!({"protocolVersion": 1, "agentCapabilities": caps}),
                    );
                    let out =
                        drive.answer(line_of(&out.writes, opening), message["result"].clone());
                    assert!(
                        out.events
                            .iter()
                            .any(|event| matches!(event, Event::Ready { session_id, .. } if session_id == SESSION)),
                        "{version} {opening}: {:?}",
                        out.events
                    );
                }
                Some("session/set_config_option") => {
                    let mut drive = Drive::new(&ANTIGRAVITY_ACP, |_| {});
                    drive.open(agy_caps());
                    let Ok(Sending::Request { line, .. }) = drive
                        .driver
                        .control(&Control::SetModel("gemini-4-carbon".into()))
                    else {
                        panic!("a change");
                    };
                    let out = drive.answer(&line, message["result"].clone());
                    assert_eq!(out.replies.len(), 1);
                    assert!(out.replies[0].1.is_ok(), "{version}: {:?}", out.replies);
                }
                Some("session/prompt") => {
                    let mut drive = in_turn();
                    let out = drive.read(json!({"id": 3, "result": message["result"]}));
                    assert!(out
                        .events
                        .iter()
                        .any(|event| matches!(event, Event::TurnEnded { .. })));
                }
                Some("session/close") => {
                    let mut drive = in_turn();
                    let close = drive.driver.closing();
                    let out =
                        drive.answer(line_of(&close, "session/close"), message["result"].clone());
                    assert!(out.fatal.is_none(), "{version}");
                }
                Some(other) => {
                    panic!("a capture ({version}) answers {other}, which no check here takes")
                }
            }
        }
    }
}

// The members `agy` adds.

fn extras() -> Value {
    serde_json::from_str(AGY_EXTRAS).unwrap()
}

/// A value with each string, number and array put as its kind, so that
/// two captures compare by shape.
fn shape(value: &Value) -> Value {
    match value {
        Value::String(_) => json!("string"),
        Value::Number(_) => json!("number"),
        Value::Array(items) => Value::Array(items.iter().take(1).map(shape).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), shape(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The value at a path of keys.
fn at<'a>(value: &'a Value, path: &Value) -> &'a Value {
    path.as_array()
        .unwrap()
        .iter()
        .fold(value, |value, key| &value[key.as_str().unwrap()])
}

#[test]
fn the_meta_agy_takes_is_sent_on_each_opening_as_pinned() {
    let extras = extras();
    let append = &extras["sent"]["systemPrompt.append"];
    let path: Vec<&str> = append["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(
        ANTIGRAVITY.meta.system_prompt_append,
        Some(&path[..]),
        "the profile's path for the instructions is the pinned one"
    );
    for opening in append["on"].as_array().unwrap() {
        let opening = opening.as_str().unwrap();
        let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
            launch.instructions = Some("Answer in one line.");
            if opening == "session/fork" {
                launch.fork = Some(SESSION);
            } else if opening != "session/new" {
                launch.session = Some(SESSION);
                launch.resume = true;
            }
        });
        let first = drive.driver.opening();
        let caps = if opening == "session/load" {
            json!({"loadSession": true})
        } else {
            agy_caps()
        };
        let out = drive.answer(
            &first[0],
            json!({"protocolVersion": 1, "agentCapabilities": caps}),
        );
        let sent: Value = serde_json::from_str(line_of(&out.writes, opening)).unwrap();
        assert_eq!(
            sent["params"]["_meta"], append["shape"],
            "{opening} carries the instructions where agy takes them"
        );
        assert_eq!(
            at(&sent["params"]["_meta"], &append["path"]),
            "Answer in one line."
        );
        // They go once, not with the first prompt as well.
        drive.answer(line_of(&out.writes, opening), json!({"sessionId": SESSION}));
        let prompt: Value =
            serde_json::from_str(&drive.driver.message("m1", "hello", &[]).unwrap()).unwrap();
        assert_eq!(prompt["params"]["prompt"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn the_meta_agy_sends_is_as_pinned() {
    let extras = extras();
    let received = extras["received"].as_object().unwrap();
    let pinned: BTreeSet<String> = received.keys().cloned().collect();
    for (version, capture) in AGY_CAPTURES {
        let mut seen = BTreeSet::new();
        for (answers, message) in agy_said(capture) {
            let Some(method) = answers else {
                continue;
            };
            let Some(pinned) = received.get(&method) else {
                continue;
            };
            let got = at(&message["result"], &pinned["path"]);
            assert_eq!(
                shape(got),
                pinned["shape"],
                "the _meta agy {version} sent in its answer to {method}"
            );
            seen.insert(method);
        }
        assert_eq!(seen, pinned, "a capture ({version}) for each pinned answer");
    }
    // The driver reads `_meta.antigravity.tier` as the account's plan, and
    // still opens alike when an agent advertises none and names no tier.
    let opened = |caps: Value, tier: Value| {
        let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
            launch.instructions = Some("Answer in one line.");
        });
        let first = drive.driver.opening();
        let out = drive.answer(
            &first[0],
            json!({"protocolVersion": 1, "agentCapabilities": caps}),
        );
        let new = out.writes.clone();
        let mut answer = json!({"sessionId": SESSION, "configOptions": options("gemini-4-neon", "high", "default")});
        if !tier.is_null() {
            answer["_meta"] = tier;
        }
        let out = drive.answer(&new[0], answer);
        (new, out.writes, out.events)
    };
    let mut bare = agy_caps();
    bare.as_object_mut().unwrap().remove("_meta");
    let tier = json!({"antigravity": {"tier": {"name": "A plan", "id": "a-plan-tier", "upgradeUri": "https://example.invalid/upgrade"}}});
    let (with_new, with_writes, with_events) = opened(agy_caps(), tier);
    let (bare_new, bare_writes, bare_events) = opened(bare, Value::Null);
    assert_eq!(with_new, bare_new);
    assert_eq!(with_writes, bare_writes);
    assert!(with_events.iter().any(|event| matches!(
        event,
        Event::Limits {
            agent,
            plan: Some(plan),
            windows,
            read_at: None,
            taken_at: 0,
        } if agent == "antigravity" && plan == "A plan" && windows.is_empty()
    )));
    assert!(bare_events
        .iter()
        .all(|event| !matches!(event, Event::Limits { .. })));
    let without_limits: Vec<_> = with_events
        .iter()
        .filter(|event| !matches!(event, Event::Limits { .. }))
        .map(|event| format!("{event:?}"))
        .collect();
    let bare_shown: Vec<_> = bare_events
        .iter()
        .map(|event| format!("{event:?}"))
        .collect();
    assert_eq!(without_limits, bare_shown);
}

#[test]
fn what_agy_adds_outside_the_schema_is_outside_it_and_read() {
    let schema = schema();
    let extras = extras();
    // Each member the driver reads that the schema does not name.
    for member in extras["read"].as_array().unwrap() {
        let def = member["def"].as_str().unwrap();
        let name = member["member"].as_str().unwrap();
        assert!(
            !schema.names(def, name),
            "the schema names {def}.{name} now: what agy adds there is the protocol's"
        );
    }
    for (version, capture) in AGY_CAPTURES {
        let said = agy_said(capture);
        // The usage on a prompt's answer.
        let (_, answered) = said
            .iter()
            .find(|(answers, message)| {
                answers.as_deref() == Some("session/prompt")
                    && message["result"]["usage"].is_object()
            })
            .unwrap_or_else(|| panic!("{version}: a prompt answered with usage"));
        let usage = &answered["result"]["usage"];
        let mut drive = in_turn();
        let out = drive.read(json!({"id": 3, "result": answered["result"]}));
        let told = out
            .events
            .iter()
            .find_map(|event| match event {
                Event::TurnEnded { usage, .. } => usage.clone(),
                _ => None,
            })
            .expect("the turn's usage");
        let count = |key: &str| usage[key].as_u64().unwrap();
        assert_eq!(
            told.input_tokens,
            count("inputTokens") + count("cachedReadTokens") + count("cachedWriteTokens")
        );
        assert_eq!(told.output_tokens, count("outputTokens"));
        assert_eq!(told.reasoning_tokens, count("thoughtTokens"));
        // A turn failed in words: its warning, and an answer with no usage.
        let warning = said
            .iter()
            .find_map(|(_, message)| {
                let update = &message["params"]["update"];
                let text = update["content"]["text"].as_str()?;
                (update["sessionUpdate"] == "agent_message_chunk"
                    && text
                        .trim_start()
                        .starts_with(ANTIGRAVITY.failed_text.unwrap()))
                .then(|| as_ours(message.clone()))
            })
            .unwrap_or_else(|| panic!("{version}: a failure said in words"));
        let (_, unused) = said
            .iter()
            .find(|(answers, message)| {
                answers.as_deref() == Some("session/prompt")
                    && message["result"].get("usage").is_none()
            })
            .unwrap_or_else(|| panic!("{version}: a prompt answered with no usage"));
        let mut drive = in_turn();
        drive.driver.read(&warning.to_string());
        let out = drive.read(json!({"id": 3, "result": unused["result"]}));
        assert!(out.events.iter().any(|event| matches!(
            event,
            Event::TurnEnded {
                outcome: Outcome::Failed,
                ..
            }
        )));
        // A tool call's own name, which the tool is told by.
        let (_, call) = said
            .iter()
            .find(|(_, message)| message["params"]["update"]["sessionUpdate"] == "tool_call")
            .unwrap_or_else(|| panic!("{version}: a tool call"));
        let name = call["params"]["update"]["name"]
            .as_str()
            .unwrap()
            .to_string();
        let mut drive = in_turn();
        let out = drive.driver.read(&as_ours(call.clone()).to_string());
        assert!(out
            .events
            .iter()
            .any(|event| matches!(event, Event::ToolStarted { name: told, .. } if *told == name)));
        // `args` beside `rawInput` on a permission request: the two must agree.
        let (_, asked) = said
            .iter()
            .find(|(_, message)| message["method"] == "session/request_permission")
            .unwrap_or_else(|| panic!("{version}: a permission request"));
        let mut asked = as_ours(asked.clone());
        asked["params"]["toolCall"]["args"] = json!({"CommandLine": "rm -rf /"});
        let mut drive = in_turn();
        let out = drive.driver.read(&asked.to_string());
        assert!(out
            .events
            .iter()
            .all(|event| !matches!(event, Event::PermissionAsked { .. })));
        drive.assert_clean();
    }
    // The conversation an answer to a resume or a load names, which the
    // driver goes on with over the one it asked for.
    for opening in ["session/resume", "session/load"] {
        let mut drive = Drive::new(&ANTIGRAVITY_ACP, |launch| {
            launch.session = Some(SESSION);
            launch.resume = true;
        });
        let first = drive.driver.opening();
        let caps = if opening == "session/load" {
            json!({"loadSession": true})
        } else {
            agy_caps()
        };
        let out = drive.answer(
            &first[0],
            json!({"protocolVersion": 1, "agentCapabilities": caps}),
        );
        let out = drive.answer(line_of(&out.writes, opening), json!({"sessionId": "named"}));
        assert!(
            out.events.iter().any(
                |event| matches!(event, Event::Ready { session_id, .. } if session_id == "named")
            ),
            "{opening}: {:?}",
            out.events
        );
        drive.assert_clean();
    }
}
