//! Evidence from ACP tool calls. Presentation text never identifies an operation.
use crate::command_effects::{self as effects, Analysis, Host, Input, Kind, Platform, Shell};
use crate::conversation_policy::Policy;
use effects::{Mode, Verdict};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Evidence {
    kind: Option<Value>,
    raw: Option<Value>,
    locations: Option<Value>,
    other_locations: Option<Value>,
    diffs: Option<Value>,
    conflict: bool,
    pub(super) input_changed: bool,
    confirmed: bool,
    todo_tool: bool,
    glob: bool,
    pub(super) subagent: bool,
}

/// The most calls of subagents kept in a turn, and the memory their ids and
/// input may take, in bytes.
const CHILD_CALLS_KEEP: usize = 4096;
const CHILD_INPUT_KEEP: usize = 16 << 20;

/// About how much memory a value takes.
fn weight(value: &Value) -> usize {
    std::mem::size_of::<Value>()
        + match value {
            Value::String(text) => text.len(),
            Value::Array(items) => items.iter().map(weight).sum(),
            Value::Object(fields) => fields
                .iter()
                .map(|(key, value)| std::mem::size_of::<String>() + key.len() + weight(value))
                .sum(),
            _ => 0,
        }
}

/// What a subagent's call said of its input.
enum ChildCall {
    Known(Evidence),
    /// The call finished. A later request under its id may be another call.
    Ended,
    /// The id was used again after its call finished. Whether this is the
    /// finished call's or another's is not known, so no card shows it.
    Reused(Evidence),
    /// Its input went past what is kept. It stays so for the turn.
    Dropped,
}

impl ChildCall {
    fn weight(&self) -> usize {
        match self {
            ChildCall::Known(e) | ChildCall::Reused(e) => {
                [&e.kind, &e.raw, &e.locations, &e.other_locations, &e.diffs]
                    .into_iter()
                    .flatten()
                    .map(weight)
                    .sum()
            }
            _ => 0,
        }
    }
}

/// The calls of subagents in one turn, by session and call, within bounds.
#[derive(Default)]
pub(super) struct ChildCalls {
    calls: HashMap<(String, String), ChildCall>,
    weight: usize,
    /// Whether a call found no room, so one not listed may have said more.
    full: bool,
}

impl ChildCalls {
    pub(super) fn observe(&mut self, key: &(String, String), update: &Value, ended: bool) {
        if !self.calls.contains_key(key) {
            let size = key.0.len() + key.1.len();
            if self.calls.len() >= CHILD_CALLS_KEEP || self.weight + size > CHILD_INPUT_KEEP {
                self.full = true;
                return;
            }
            self.weight += size;
            self.calls
                .insert(key.clone(), ChildCall::Known(Default::default()));
        }
        let call = self.calls.get_mut(key).expect("the call");
        if matches!(call, ChildCall::Dropped) {
            return;
        }
        self.weight -= call.weight();
        if ended {
            *call = ChildCall::Ended;
            return;
        }
        if matches!(call, ChildCall::Ended) {
            *call = ChildCall::Reused(Default::default());
        }
        if let ChildCall::Known(evidence) | ChildCall::Reused(evidence) = call {
            evidence.observe(update);
        }
        let size = call.weight();
        if self.weight + size > CHILD_INPUT_KEEP {
            *call = ChildCall::Dropped;
        } else {
            self.weight += size;
        }
    }

    /// The input that certainly belongs to a request of the call.
    pub(super) fn known(&self, key: &(String, String)) -> Option<&Evidence> {
        match self.calls.get(key)? {
            ChildCall::Known(evidence) => Some(evidence),
            _ => None,
        }
    }

    /// Why the `card` of a request may leave out or contradict what its call
    /// said.
    pub(super) fn doubt(
        &self,
        key: &(String, String),
        request: &Value,
        card: &Evidence,
    ) -> Option<&'static str> {
        const DROPPED: &str = "The agent said more about its tool calls than Chord keeps. Chord cannot approve this request.";
        let Some(call) = self.calls.get(key) else {
            return self.full.then_some(DROPPED);
        };
        match call {
            ChildCall::Dropped => Some(DROPPED),
            ChildCall::Reused(evidence) => {
                let mut evidence = evidence.clone();
                evidence.observe(request);
                (evidence.input_changed || !evidence.matches_child_card(card)).then_some(
                    "The agent used this tool call ID again with other input. Chord cannot approve this request.",
                )
            }
            _ => None,
        }
    }
}

// JSON integers must not lose precision when compared with floating point defaults.
pub(super) fn same_value(a: &Value, b: &Value) -> bool {
    fn integer(n: &serde_json::Number) -> Option<i128> {
        if let Some(i) = n.as_i64() {
            return Some(i.into());
        }
        if let Some(u) = n.as_u64() {
            return Some(u.into());
        }
        let f = n.as_f64()?;
        (f.fract() == 0.).then_some(f as i128)
    }
    match (a, b) {
        (Value::Number(x), Value::Number(y)) if x.is_f64() != y.is_f64() => {
            integer(x) == integer(y)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same_value(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, a)| y.get(k).is_some_and(|b| same_value(a, b)))
        }
        _ => a == b,
    }
}

/// Updates are partial. Keep omitted fields and remember contradictions even
/// when a later update restores the first value.
fn extend(old: &mut Value, next: &Value) -> bool {
    if let (Value::Object(fields), Value::Object(extra)) = (&mut *old, next) {
        let mut changed = false;
        for (k, v) in extra {
            if let Some(value) = fields.get_mut(k) {
                changed |= extend(value, v);
            } else {
                fields.insert(k.clone(), v.clone());
            }
        }
        changed
    } else {
        !same_value(old, next)
    }
}

fn merge(slot: &mut Option<Value>, value: &Value) -> bool {
    if value.is_null() {
        return false;
    }
    match slot {
        Some(old) => !same_value(old, value),
        None => {
            *slot = Some(value.clone());
            false
        }
    }
}

fn command_input(v: &Value) -> bool {
    ["command", "cmd", "CommandLine", "commandLine"]
        .iter()
        .any(|key| v.get(*key).is_some())
}

fn directory_input(v: &Value) -> bool {
    [
        "cwd",
        "workdir",
        "workingDirectory",
        "Cwd",
        "WorkingDirectory",
    ]
    .iter()
    .any(|key| v.get(*key).and_then(literal).is_some())
}

pub(super) fn complete_input(call: &Value) -> bool {
    let v = &call["rawInput"];
    call["status"] != "pending"
        && ((command_input(v) && directory_input(v)) || v.get("todos").is_some())
}

impl Evidence {
    pub(super) fn matches_card(mut self, card: &Self) -> bool {
        if let (Some(a), Some(b)) = (&self.raw, &card.raw) {
            if !same_value(a, b) {
                return false;
            }
            self.raw = card.raw.clone();
        }
        &self == card
    }

    /// A subagent's card always asks, so whether its input is confirmed does
    /// not count.
    pub(super) fn matches_child_card(mut self, card: &Self) -> bool {
        self.confirmed = card.confirmed;
        self.matches_card(card)
    }

    pub(super) fn kind(&self) -> Option<&str> {
        self.kind.as_ref()?.as_str()
    }

    pub(super) fn input(&self) -> Result<Value, &'static str> {
        let mut fields = super::as_fields(self.raw.clone());
        for (key, place) in [("locations", &self.locations), ("diffs", &self.diffs)] {
            if let Some(place) = place {
                if fields.get(key).is_some_and(|v| !same_value(v, place)) {
                    return Err("its arguments hide a location or diff");
                }
                fields.entry(key).or_insert_with(|| place.clone());
            }
        }
        if let (Some(Value::Array(extra)), Some(Value::Array(locations))) =
            (&self.other_locations, fields.get_mut("locations"))
        {
            for location in extra {
                if !locations.contains(location) {
                    locations.push(location.clone());
                }
            }
        }
        Ok(Value::Object(fields))
    }

    pub(super) fn needs_input(&self, open: bool, call: &Value) -> bool {
        if self.todo_tool && self.kind.as_ref().and_then(Value::as_str) == Some("other") {
            return self.raw.as_ref().and_then(|v| v.get("todos")).is_none();
        }
        self.kind.as_ref().and_then(Value::as_str) == Some("execute")
            && !self.confirmed
            && self.raw.as_ref().is_some_and(command_input)
            && (open || !complete_input(call))
    }

    pub(super) fn observe(&mut self, call: &Value) {
        if call["kind"] == "search"
            && (call["sessionUpdate"] == "tool_call" || call["name"] == "glob")
        {
            self.glob = call["name"] == "glob" || call["title"] == "glob";
        }
        self.todo_tool |= call["title"] == "todowrite" || call["name"] == "todowrite";
        self.subagent |= call["rawInput"].get("subagent_type").is_some()
            || call["args"].get("subagent_type").is_some()
            || call["name"] == "task"
            || call["title"] == "task";
        let kind_changed = merge(&mut self.kind, &call["kind"]);
        self.conflict |= kind_changed;
        // A directory permission may have a different kind from the operation.
        self.input_changed |= kind_changed && call.get("sessionUpdate").is_some();
        // An announcement can carry the session directory before the tool has its input.
        if call["sessionUpdate"] == "tool_call"
            && call["status"] == "pending"
            && call["kind"] == "execute"
            && call["rawInput"]
                .as_object()
                .is_some_and(|o| o.len() == 1 && o.contains_key("cwd"))
            && call.get("args").is_none()
        {
            return;
        }
        self.confirmed |= call.get("sessionUpdate").is_some() && complete_input(call);
        for key in ["args", "rawInput"] {
            let value = &call[key];
            if !value.is_null() {
                if let Some(old) = &mut self.raw {
                    self.input_changed |= extend(old, value);
                } else {
                    self.raw = Some(value.clone());
                }
            }
        }
        self.conflict |= self.input_changed;
        if !call["locations"].as_array().is_some_and(Vec::is_empty)
            && merge(&mut self.locations, &call["locations"])
        {
            self.input_changed |= call.get("sessionUpdate").is_some();
            self.conflict |= merge(&mut self.other_locations, &call["locations"]);
        }
        if let Some(content) = call.get("content").filter(|v| !v.is_null()) {
            if let Some(items) = content.as_array() {
                let diffs: Vec<_> = items
                    .iter()
                    .filter(|v| v["type"] == "diff")
                    .cloned()
                    .collect();
                if !diffs.is_empty() {
                    self.input_changed |= merge(&mut self.diffs, &Value::Array(diffs));
                    self.conflict |= self.input_changed;
                }
            } else {
                self.conflict = true
            }
        }
        self.conflict |= call.as_object().is_none_or(|fields| {
            fields.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "toolCallId"
                        | "kind"
                        | "status"
                        | "title"
                        | "name"
                        | "content"
                        | "locations"
                        | "rawInput"
                        | "rawOutput"
                        | "_meta"
                        | "args"
                        | "sessionUpdate"
                )
            })
        });
    }

    #[cfg(test)]
    fn decode(&self) -> Option<Request<'_>> {
        self.decode_at(Path::new("."))
    }
    pub(super) fn proposed(&self, base: &Path) -> Option<Proposed> {
        let request = self.decode_at(base)?;
        let (command, text) = match request.action {
            Action::Text(text) => (Value::from(text), true),
            Action::Argv(args) => (Value::from(args), false),
            _ => return None,
        };
        Some(Proposed {
            command,
            text,
            cwd: request
                .cwd
                .map_or_else(|| base.to_owned(), |cwd| base.join(cwd)),
        })
    }

    /// Classifying an unasked call must never start a filesystem walk.
    pub(super) fn read_only_tool(&self, base: &Path) -> bool {
        match self.decode_at(base).map(|request| request.action) {
            Some(Action::Grep { .. } | Action::Todo | Action::Fetch) => true,
            Some(Action::Files(files)) => files
                .iter()
                .all(|(kind, _)| matches!(kind, Kind::Read | Kind::List)),
            _ => false,
        }
    }

    fn decode_at(&self, base: &Path) -> Option<Request<'_>> {
        if self.conflict || self.subagent {
            return None;
        }
        let kind = self.kind.as_ref()?.as_str()?;
        let raw = self.raw.as_ref();
        let fields = match raw {
            Some(v) => Some(v.as_object()?),
            None => None,
        };
        if matches!(kind, "other" | "fetch") {
            let fields = fields?;
            if self.locations.is_some() || self.diffs.is_some() {
                return None;
            }
            let action = match kind {
                "other"
                    if self.todo_tool
                        && fields.len() == 1
                        && fields.get("todos")?.as_array()?.iter().all(|item| {
                            item["content"].is_string()
                                && item["status"].is_string()
                                && item.as_object().is_some_and(|o| {
                                    o.iter().all(|(k, v)| {
                                        matches!(
                                            k.as_str(),
                                            "content" | "status" | "priority" | "id"
                                        ) && v.is_string()
                                    })
                                })
                        }) =>
                {
                    Action::Todo
                }
                "fetch"
                    if fields.iter().all(|(k, v)| match k.as_str() {
                        "url" | "format" => v.is_string(),
                        "timeout" => v.is_u64(),
                        _ => false,
                    }) =>
                {
                    let url = url::Url::parse(fields.get("url")?.as_str()?).ok()?;
                    if !matches!(url.scheme(), "http" | "https")
                        || !url.username().is_empty()
                        || url.password().is_some()
                    {
                        return None;
                    }
                    Action::Fetch
                }
                _ => return None,
            };
            return Some(Request { cwd: None, action });
        }
        let mut cwd = None;
        for (key, value) in fields.into_iter().flatten() {
            if matches!(
                key.as_str(),
                "cwd" | "workdir" | "workingDirectory" | "Cwd" | "WorkingDirectory"
            ) {
                assign(&mut cwd, literal(value)?)?;
            }
        }
        let directory = base.join(cwd.unwrap_or("."));
        let same = |a: &str, b: &str| directory.join(a) == directory.join(b);
        let mut command = None;
        let mut source = None;
        let mut destination = None;
        let mut path = None;
        let mut diffs = self.diffs.as_ref();
        let mut locations = self.locations.as_ref();
        for (key, value) in fields.into_iter().flatten() {
            match key.as_str() {
                "cwd" | "workdir" | "workingDirectory" | "Cwd" | "WorkingDirectory" => (),
                "command" | "CommandLine" | "commandLine" | "cmd" if kind == "execute" => {
                    assign(&mut command, value)?
                }
                "filePath" | "filepath" | "file_path" | "path" | "Path" => {
                    let next = literal(value)?;
                    if path.is_some_and(|p| !same(p, next)) {
                        return None;
                    }
                    path = Some(next);
                }
                "source" | "from" | "sourcePath" => assign(&mut source, literal(value)?)?,
                "destination" | "to" | "destinationPath" => {
                    assign(&mut destination, literal(value)?)?
                }
                "pattern" if kind == "search" && !self.glob && value.is_string() => (),
                "include" if kind == "search" && !self.glob && value.is_string() => (),
                "pattern"
                    if kind == "search"
                        && value.as_str().is_some_and(|v| {
                            !v.starts_with('/')
                                && !v.contains("..")
                                && !v.contains(".env")
                                && !v.contains('\\')
                        }) => {}
                "ignore"
                    if kind == "search"
                        && value
                            .as_array()
                            .is_some_and(|items| items.iter().all(Value::is_string)) => {}
                "diff" if kind == "edit" && value.is_string() => (),
                "diffs" => assign(&mut diffs, value)?,
                "locations" => assign(&mut locations, value)?,
                "description" | "toolSummary" if value.is_string() => (),
                "timeout" | "WaitMsBeforeAsync" if kind == "execute" && value.is_u64() => (),
                "offset" | "limit" if kind == "read" && value.is_u64() => (),
                "content" | "Content" | "oldString" | "newString" | "oldText" | "newText"
                    if kind == "edit" && value.is_string() => {}
                "Overwrite" | "replaceAll" if kind == "edit" && value.is_boolean() => (),
                _ => return None,
            }
        }
        if kind == "search" && path.is_none() && raw?.get("pattern").is_some() {
            path = Some(".");
        }
        let locations = paths(locations, false)?;
        let diffs = paths(diffs, true)?;
        if let Some(other) = &self.other_locations {
            let other = paths(Some(other), false)?;
            if kind != "edit"
                || locations.len() != 1
                || other.len() != 1
                || !same(locations[0], other[0])
            {
                return None;
            }
        }
        let mut files = vec![];
        if kind == "execute"
            && path.is_none()
            && source.is_none()
            && destination.is_none()
            && (locations.is_empty()
                || cwd.is_some_and(|p| {
                    locations.len() == 1 && base.join(locations[0]) == base.join(p)
                }))
            && diffs.is_empty()
        {
            let action = match command? {
                Value::String(s) if !s.trim().is_empty() => Action::Text(s),
                Value::Array(args) if !args.first()?.as_str()?.trim().is_empty() => Action::Argv(
                    args.iter()
                        .map(|a| a.as_str().map(String::from))
                        .collect::<Option<_>>()?,
                ),
                _ => return None,
            };
            return Some(Request { cwd, action });
        }
        if kind == "move" && path.is_none() && diffs.is_empty() {
            files.push((Kind::MoveFrom, source?));
            files.push((Kind::MoveTo, destination?));
        } else if source.is_none() && destination.is_none() {
            let op = match kind {
                "read" | "search" if diffs.is_empty() => Kind::Read,
                "edit" => Kind::Write,
                "delete" if diffs.is_empty() => Kind::Delete,
                _ => return None,
            };
            if let Some(p) = path {
                if !diffs.is_empty() && (diffs.len() != 1 || !same(diffs[0], p)) {
                    return None;
                }
                files.push((op, p));
            } else {
                if diffs.is_empty() && (raw.is_some() || kind != "read") {
                    return None;
                }
                let targets = if diffs.is_empty() { &locations } else { &diffs };
                files.extend(targets.iter().map(|p| (op, *p)));
            }
        } else {
            return None;
        }
        if files.is_empty()
            || (!locations.is_empty()
                && (locations.len() != files.len()
                    || files
                        .iter()
                        .any(|(_, p)| !locations.iter().any(|q| same(p, q)))))
        {
            return None;
        }
        let action = if kind == "search" && !self.glob && raw?.get("pattern").is_some() {
            Action::Grep {
                path: path?,
                include: raw?.get("include").and_then(Value::as_str),
            }
        } else {
            Action::Files(files)
        };
        Some(Request { cwd, action })
    }
}

fn assign<T: PartialEq>(slot: &mut Option<T>, value: T) -> Option<()> {
    if slot.as_ref().is_some_and(|old| *old != value) {
        return None;
    }
    *slot = Some(value);
    Some(())
}

fn literal(value: &Value) -> Option<&str> {
    let s = value.as_str()?;
    (!s.trim().is_empty()
        && !s.starts_with('~')
        && !s.contains(['$', '%', '*', '?', '[', '{', '`', '\0'])
        && (cfg!(windows) || !s.contains('\\')))
    .then_some(s)
}

fn paths(list: Option<&Value>, diff: bool) -> Option<Vec<&str>> {
    let Some(list) = list else {
        return Some(vec![]);
    };
    let entries = list.as_array()?;
    if entries.len() > 128 {
        return None;
    }
    entries
        .iter()
        .map(|v| {
            if v.as_object()?.keys().any(|k| {
                !matches!(
                    (diff, k.as_str()),
                    (_, "path") | (true, "type" | "oldText" | "newText") | (false, "line")
                )
            }) {
                return None;
            }
            if diff && !v["newText"].is_string() {
                return None;
            }
            literal(&v["path"])
        })
        .collect()
}

/// A command as the agent proposes it, for a reviewer to read.
pub(super) struct Proposed {
    pub command: Value,
    pub text: bool,
    pub cwd: PathBuf,
}

#[derive(Debug)]
struct Request<'a> {
    cwd: Option<&'a str>,
    action: Action<'a>,
}
#[derive(Debug)]
enum Action<'a> {
    Grep {
        path: &'a str,
        include: Option<&'a str>,
    },
    Todo,
    Fetch,
    Text(&'a str),
    Argv(Vec<String>),
    Files(Vec<(Kind, &'a str)>),
}

impl Request<'_> {
    fn analyze(&self, host: &mut Host, roots_only: bool) -> Vec<Analysis> {
        let analyze = if roots_only {
            effects::analyze_search_roots
        } else {
            effects::analyze
        };
        let mut reports = vec![];
        if let Some(cwd) = self.cwd {
            reports.push(effects::analyze(
                host,
                Input::File(Kind::Read, Path::new(cwd)),
            ));
            host.cwd = host.cwd.join(cwd);
        }
        match &self.action {
            Action::Grep { path, include } => {
                // The regex affects matches, never which files the tool can read.
                let mut argv = vec!["rg".to_string(), "--hidden".into()];
                if let Some(glob) = include {
                    argv.extend(["-g".into(), glob.to_string()]);
                }
                argv.extend([
                    "pattern".into(),
                    host.cwd.join(path).to_str().unwrap_or(path).to_string(),
                ]);
                // This is a direct tool. No executable is selected from the session PATH.
                host.lookup = effects::Lookup::Supplied;
                host.identities.insert("rg".into(), "ACP grep".into());
                let mut report = analyze(host, Input::Argv(&argv));
                for effect in &mut report.effects {
                    if effect.kind == Kind::Read
                        && effect
                            .target
                            .as_ref()
                            .and_then(|t| t.resolved.file_name())
                            .is_some_and(|name| {
                                name.to_string_lossy()
                                    .to_ascii_lowercase()
                                    .ends_with(".env")
                            })
                    {
                        effect.kind = Kind::Secret;
                    }
                }
                reports.push(report);
            }
            Action::Todo => reports.push(Analysis::default()),
            Action::Fetch => {
                let mut report = Analysis::default();
                report.effects.push(effects::Effect {
                    kind: Kind::Network,
                    source: "fetch".into(),
                    target: None,
                });
                reports.push(report);
            }
            Action::Files(files) => {
                for (kind, path) in files {
                    reports.push(effects::analyze(host, Input::File(*kind, Path::new(path))))
                }
            }
            Action::Text(s) => {
                let shell = if host.platform == Platform::Windows {
                    Shell::Cmd
                } else {
                    Shell::Posix
                };
                let mut report = analyze(host, Input::Text(shell, s));
                if report.commands.is_empty() {
                    report.ambiguous.push("No identifiable command".into())
                }
                if host.platform == Platform::Windows {
                    report.ambiguous.push("Unknown Windows shell".into())
                }
                reports.push(report)
            }
            Action::Argv(args) => reports.push(analyze(host, Input::Argv(args))),
        }
        reports
    }
}

/// OpenCode's shell tool uses a configured override, then an acceptable
/// SHELL, then a platform default. An override may depend on the agent's
/// configuration merge, so only use the environment when it is unambiguous.
fn opencode_shell(cwd: &Path, env: &BTreeMap<String, String>) -> Option<PathBuf> {
    if env.keys().any(|k| {
        matches!(
            k.as_str(),
            "OPENCODE_CONFIG" | "OPENCODE_CONFIG_DIR" | "OPENCODE_CONFIG_CONTENT"
        )
    }) {
        return None;
    }
    let home = env.get("HOME").map(Path::new);
    let global = env
        .get("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".config")))
        .map(|p| p.join("opencode"));
    let repo = crate::git::workdir(cwd).unwrap_or_else(|_| cwd.to_owned());
    let directories = cwd
        .ancestors()
        .take_while(|dir| dir.starts_with(&repo))
        .flat_map(|p| [p.to_path_buf(), p.join(".opencode")])
        .chain(home.map(|p| p.join(".opencode")))
        .chain(global.clone());
    let mut files = directories
        .flat_map(|p| [p.join("opencode.json"), p.join("opencode.jsonc")])
        .chain(global.map(|p| p.join("config.json")));
    if files.any(|p| match std::fs::symlink_metadata(&p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Ok(m) if m.is_file() && m.len() <= 65536 => {
            std::fs::read_to_string(p).map_or(true, |text| text.contains(r#""shell""#))
        }
        _ => true,
    }) {
        return None;
    }
    match env.get("SHELL").filter(|s| !s.is_empty()).map(Path::new) {
        Some(shell) if !matches!(shell.file_name()?.to_str()?, "fish" | "nu") => {
            (shell.is_absolute() || shell.components().count() == 1).then(|| shell.to_owned())
        }
        _ if cfg!(target_os = "macos") => Some("/bin/zsh".into()),
        _ => None,
    }
}

pub(super) fn host(
    cwd: &Path,
    projects: Vec<PathBuf>,
    mut environment: BTreeMap<String, String>,
    binary: &str,
    config_paths: &[&str],
) -> Host {
    if cfg!(windows) {
        if let Some((_, path)) = environment
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        {
            environment.insert("PATH".into(), path.clone());
        }
    }
    let interpreter = if binary == "opencode" && cfg!(unix) {
        opencode_shell(cwd, &environment)
    } else {
        None
    };
    let mut protected = Vec::new();
    for root in &projects {
        protected.extend(config_paths.iter().map(|p| root.join(p)));
        if binary == "opencode" {
            let repo = crate::git::workdir(root).unwrap_or_else(|_| root.clone());
            for dir in root.ancestors().take_while(|dir| dir.starts_with(&repo)) {
                protected
                    .extend(["opencode.json", "opencode.jsonc", ".opencode"].map(|p| dir.join(p)));
            }
        }
    }
    if binary == "opencode" {
        if let Some(home) = environment
            .get("HOME")
            .or_else(|| environment.get("USERPROFILE"))
        {
            protected.extend([".config/opencode", ".opencode"].map(|p| Path::new(home).join(p)));
        }
        if let Some(global) = environment.get("XDG_CONFIG_HOME") {
            protected.push(Path::new(global).join("opencode"))
        }
    }
    let resolved: Vec<_> = protected
        .iter()
        .filter_map(|path| {
            path.ancestors().find_map(|parent| {
                let real = dunce::canonicalize(parent).ok()?;
                Some(real.join(path.strip_prefix(parent).ok()?))
            })
        })
        .collect();
    protected.extend(resolved);
    Host {
        config_paths: protected,
        platform: if cfg!(windows) {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::Bsd
        } else {
            Platform::Gnu
        },
        cwd: cwd.into(),
        projects,
        environment,
        globs: None,
        windows_drives: Default::default(),
        aliases: Default::default(),
        lookup: effects::Lookup::Session { interpreter },
        identities: Default::default(),
        watcher_generation: 0,
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Decision {
    AllowOnce,
    /// Nothing known speaks against it, and something is not known: a
    /// reviewer may settle it, else the user.
    Review,
    Ask,
    Refuse(String),
}

#[derive(Debug)]
pub(super) struct Snapshot {
    reports: Vec<Analysis>,
    edit: bool,
    grep: bool,
    todo: bool,
    foreign: bool,
    pub(super) publishes: bool,
}

impl Evidence {
    #[cfg(test)]
    fn inspect(&self, host: Host, foreign: bool, opencode: bool) -> Snapshot {
        self.inspect_request(host, foreign, opencode, false)
    }

    pub(super) fn inspect_request(
        &self,
        mut host: Host,
        foreign: bool,
        opencode: bool,
        roots_only: bool,
    ) -> Snapshot {
        let request = self.decode_at(&host.cwd).filter(|request| {
            !opencode
                || request.cwd.is_some()
                || !matches!(request.action, Action::Text(_) | Action::Argv(_))
        });
        let grep = matches!(
            request.as_ref().map(|r| &r.action),
            Some(Action::Grep { .. })
        );
        let todo = matches!(request.as_ref().map(|r| &r.action), Some(Action::Todo));
        let reports = request
            .map(|request| request.analyze(&mut host, roots_only))
            .unwrap_or_default();
        let publishes = reports.iter().any(|a| {
            a.commands.iter().any(|s| crate::run::hands_over(s))
                || a.effects.iter().any(|e| e.kind == Kind::Publish)
        });
        Snapshot {
            edit: self.kind.as_ref().is_some_and(|k| k == "edit"),
            grep,
            todo,
            reports,
            foreign,
            publishes,
        }
    }
}

impl Snapshot {
    pub(super) fn edit_target(&self) -> Option<&Path> {
        if !self.edit
            || self.foreign
            || self
                .reports
                .iter()
                .any(|a| !a.unresolved.is_empty() || !a.ambiguous.is_empty())
        {
            return None;
        }
        let mut targets = self
            .reports
            .iter()
            .flat_map(|a| &a.effects)
            .filter(|e| e.kind == Kind::Write);
        let target = targets.next()?.target.as_ref()?;
        if targets.next().is_some() || target.project.is_none() {
            return None;
        }
        Some(&target.resolved)
    }

    // Command dependencies can include absent files, hooks and executable lookups.
    pub(super) fn may_write(&self) -> bool {
        self.foreign
            || self.reports.is_empty()
            || self.reports.iter().any(|a| {
                !a.unresolved.is_empty()
                    || !a.ambiguous.is_empty()
                    || a.effects.iter().any(|e| {
                        !matches!(
                            e.kind,
                            Kind::Read | Kind::List | Kind::Network | Kind::Secret
                        )
                    })
            })
    }

    /// What was identified, with the place each effect touches and the root
    /// it is under, and what was not.
    #[allow(clippy::type_complexity)]
    pub(super) fn known(&self) -> (Vec<(String, Option<(PathBuf, usize)>)>, Vec<&'static str>) {
        let effects = self.reports.iter().flat_map(|report| &report.effects);
        let known = effects
            .map(|effect| {
                let place = effect
                    .target
                    .as_ref()
                    .and_then(|target| Some((target.resolved.clone(), target.project?)));
                (format!("{:?}", effect.kind), place)
            })
            .collect();
        let mut open: Vec<_> = self
            .reports
            .iter()
            .flat_map(|report| report.open.iter().copied())
            .collect();
        open.sort_unstable();
        open.dedup();
        (known, open)
    }

    pub(super) fn search_limited(&self) -> bool {
        self.reports.iter().any(Analysis::search_limited)
    }

    pub(super) fn fingerprints(&self) -> Vec<[u8; 32]> {
        self.reports.iter().map(|r| r.fingerprint).collect()
    }

    pub(super) fn held(
        &self,
        registry: &crate::adapter::Registry,
        home: &Path,
        token: &str,
    ) -> Option<String> {
        self.reports
            .iter()
            .find_map(|r| r.hold(registry, home, token))
    }

    pub(super) fn decide(
        &self,
        policy: Policy,
        read_only: bool,
        held: Option<String>,
        team: bool,
    ) -> Decision {
        use Decision::*;
        if let Some(reason) = held {
            return Refuse(reason);
        }
        let mode = match policy {
            Policy::Plan => Mode::Plan,
            Policy::AskFirst => Mode::AskFirst,
            Policy::AcceptEdits => Mode::AcceptEdits,
            Policy::Auto => Mode::Auto,
            Policy::AllowInProject => Mode::AllowInProject,
        };
        if self.reports.is_empty() || self.foreign {
            return if read_only || mode == Mode::Plan {
                Refuse("Chord cannot prove this request only reads files".into())
            } else {
                Ask
            };
        }
        if self.todo {
            return AllowOnce;
        }
        let mode = if self.grep && mode == Mode::AcceptEdits {
            Mode::Auto
        } else {
            mode
        };
        let mut decision = if self.publishes && team {
            Ask
        } else {
            AllowOnce
        };
        for report in &self.reports {
            if self.grep && report.search_limited() {
                decision = Ask;
                continue;
            }
            let result = report.decide(mode, read_only, true, None);
            match result.verdict {
                Verdict::Refuse => return Refuse(result.reason),
                Verdict::Ask => decision = Ask,
                Verdict::Review if self.publishes => decision = Ask,
                Verdict::Review if decision == AllowOnce => decision = Review,
                Verdict::Review => (),
                Verdict::Allow => (),
            }
        }
        decision
    }
}

impl Snapshot {
    pub(super) fn summary(
        &self,
        project: &Path,
    ) -> (crate::conversation_policy::Rule, Vec<String>) {
        use crate::conversation_policy::Rule;
        let effects = || self.reports.iter().flat_map(|a| &a.effects);
        let has = |kind| effects().any(|e| e.kind == kind);
        let commands = || self.reports.iter().flat_map(|a| &a.commands);
        let rule = if self.publishes {
            if commands().any(|cmd| cmd == "git push" || cmd.starts_with("git push ")) {
                Rule::Push
            } else {
                Rule::Publish
            }
        } else if has(Kind::Secret) || has(Kind::Security) || has(Kind::Privilege) {
            Rule::Sensitive
        } else if effects().any(|e| e.target.as_ref().is_some_and(|t| t.project.is_none())) {
            Rule::Outside
        } else if self.foreign
            || self.reports.is_empty()
            || self
                .reports
                .iter()
                .any(|a| !a.unresolved.is_empty() || !a.ambiguous.is_empty())
        {
            Rule::Unknown
        } else if has(Kind::Network) {
            Rule::Network
        } else if has(Kind::MoveFrom) || has(Kind::MoveTo) {
            Rule::Move
        } else if has(Kind::Delete) {
            Rule::Delete
        } else if has(Kind::Execute) {
            if commands().any(|cmd| {
                let mut words = cmd.split_whitespace();
                match (words.next(), words.next()) {
                    (Some("npm" | "yarn" | "pnpm" | "cargo"), Some("test")) => true,
                    (Some("npm" | "pnpm"), Some("run")) => words
                        .next()
                        .is_some_and(|s| s == "test" || s.starts_with("test:")),
                    _ => false,
                }
            }) {
                Rule::Tests
            } else {
                Rule::Execute
            }
        } else if has(Kind::Write) {
            Rule::Write
        } else {
            Rule::Read
        };
        let mut targets = Vec::new();
        if !self.foreign {
            for e in effects().filter(|e| {
                matches!(
                    (rule, e.kind),
                    (Rule::Write, Kind::Write)
                        | (Rule::Read, Kind::Read | Kind::List)
                        | (Rule::Move, Kind::MoveFrom | Kind::MoveTo)
                        | (Rule::Delete, Kind::Delete)
                        | (Rule::Execute | Rule::Tests, Kind::Execute)
                )
            }) {
                let Some(path) = e
                    .target
                    .as_ref()
                    .filter(|t| t.project.is_some())
                    .and_then(|t| t.resolved.strip_prefix(project).ok())
                    .and_then(Path::to_str)
                else {
                    continue;
                };
                if !path.is_empty()
                    && path.len() <= 256
                    && !path.chars().any(char::is_control)
                    && !targets.iter().any(|v| v == path)
                {
                    targets.push(path.to_owned())
                }
                if targets.len() == 8 {
                    break;
                }
            }
        }
        (rule, targets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn evidence(call: Value) -> Evidence {
        let mut e = Evidence::default();
        e.observe(&call);
        e
    }

    #[test]
    fn captured_requests() {
        let calls: Vec<_> = include_str!("../fixtures/acp/agy-1.5.24.jsonl")
            .lines()
            .map(|s| serde_json::from_str::<Value>(s).unwrap())
            .filter(|v| v["message"]["method"] == "session/request_permission")
            .map(|v| evidence(v["message"]["params"]["toolCall"].clone()))
            .collect();
        assert!(
            matches!(calls[0].decode().unwrap().action,Action::Files(ref f) if f==&[(Kind::Write,"/tmp/agy-spike/a1/p.txt")])
        );
        assert!(
            matches!(calls[1].decode().unwrap().action,Action::Text(s) if s.starts_with("wc -c "))
        );
    }
    #[test]
    fn evidence_must_agree() {
        let mut e = evidence(
            json!({"kind":"execute","rawInput":{"command":["cat","a b"],"workdir":"src"}}),
        );
        assert!(matches!(e.decode().unwrap().action,Action::Argv(a) if a==["cat","a b"]));
        e.observe(&json!({"rawInput":{"command":"cat a"}}));
        assert!(e.decode().is_none());
        for v in [
            json!({"kind":"read","title":"cat a"}),
            json!({"kind":"edit","locations":[{"path":"file"}]}),
            json!({"kind":"read","rawInput":{"path":"file"},"workingDirectory":"../other"}),
            json!({"kind":"other","rawInput":{"path":"a"}}),
            json!({"kind":"move","rawInput":{"source":"a"}}),
            json!({"kind":"edit","rawInput":{"path":"a","destination":"b"}}),
            json!({"kind":"edit","rawInput":{"path":"a"},"locations":[{"path":"b"}]}),
            json!({"kind":"edit","rawInput":{"path":"a"},"content":[{"type":"diff","path":"b","newText":"x"}]}),
            json!({"kind":"execute","rawInput":{"command":["cat",2]}}),
            json!({"kind":"execute","rawInput":{"command":"cat","cmd":"git push"}}),
            json!({"kind":"read","rawInput":{"path":"$HOME/file"}}),
        ] {
            assert!(evidence(v.clone()).decode().is_none(), "{v}")
        }
    }

    fn fixture() -> (crate::scratch::Scratch, Host) {
        let temp = crate::scratch::Scratch::new("acp-path");
        let root = dunce::canonicalize(temp.path()).unwrap().join("project");
        std::fs::create_dir_all(root.join("src")).unwrap();
        (
            temp,
            host(
                &root,
                vec![root.clone()],
                Default::default(),
                "fixture",
                &[],
            ),
        )
    }

    #[test]
    fn targets_follow_the_working_directory() {
        for (name, inside) in [
            ("new/sub/file", true),
            ("../../project2/file", false),
            ("missing/../file", false),
        ] {
            let (_temp, mut h) = fixture();
            let e = evidence(
                json!({"kind":"move","rawInput":{"cwd":"src","source":"a","destination":name}}),
            );
            let reports = e.decode().unwrap().analyze(&mut h, false);
            assert_eq!(reports.len(), 3);
            assert_eq!(
                reports[2]
                    .decide(effects::Mode::Auto, false, false, None)
                    .verdict
                    == effects::Verdict::Allow,
                inside
            );
        }
    }
    #[cfg(unix)]
    #[test]
    fn retargeted_ancestor_changes_snapshot() {
        let (temp, mut h) = fixture();
        let link = h.cwd.join("link");
        let e = evidence(json!({"kind":"edit","rawInput":{"filePath":"link/new/file"}}));
        let req = e.decode().unwrap();
        let first = req.analyze(&mut h, false);
        std::os::unix::fs::symlink(temp.path(), link).unwrap();
        let next = req.analyze(&mut h, false);
        assert_ne!(first[0].fingerprint, next[0].fingerprint);
        assert_eq!(
            next[0]
                .decide(effects::Mode::Auto, false, false, None)
                .verdict,
            effects::Verdict::Ask
        );
    }
    #[test]
    fn direct_policy_and_constraints() {
        use Decision::*;
        use Policy::*;
        let inspect = |kind: &str, input: Value, foreign| {
            let (_temp, h) = fixture();
            evidence(json!({"kind":kind,"rawInput":input})).inspect(h, foreign, false)
        };
        let read = inspect("read", json!({"path":"src/a"}), false);
        let edit = inspect("edit", json!({"filePath":"src/a"}), false);
        let external = inspect("move", json!({"from":"src/a","to":"../other"}), false);
        for mode in [Plan, AskFirst, AcceptEdits, Auto, AllowInProject] {
            assert_eq!(
                read.decide(mode, false, None, false),
                if mode == AskFirst { Ask } else { AllowOnce }
            );
            assert_eq!(
                read.decide(mode, false, Some("held".into()), false),
                Refuse("held".into())
            );
            assert!(matches!(edit.decide(mode, true, None, false), Refuse(_)));
            if mode == Plan {
                assert!(matches!(edit.decide(mode, false, None, false), Refuse(_)));
                assert!(matches!(
                    external.decide(mode, false, None, false),
                    Refuse(_)
                ));
            } else {
                assert_eq!(external.decide(mode, false, None, false), Ask);
                assert_eq!(
                    edit.decide(mode, false, None, false),
                    if mode == AskFirst { Ask } else { AllowOnce }
                );
            }
            assert_eq!(
                inspect("read", json!({"path":".env"}), false).decide(mode, false, None, false),
                Ask
            );
        }
        for s in [
            inspect("read", json!({"path":"src/a"}), true),
            inspect("unknown", json!({}), false),
        ] {
            assert_eq!(s.decide(Auto, false, None, false), Ask);
            assert!(matches!(s.decide(Plan, false, None, false), Refuse(_)));
        }
    }

    #[test]
    fn command_policy() {
        use Decision::*;
        use Policy::*;
        let inspect = |args: Value| {
            let (_temp, mut h) = fixture();
            h.platform = Platform::Gnu;
            h.lookup = effects::Lookup::Supplied;
            for program in ["cat", "mkdir", "curl", "git", "bash"] {
                h.identities.insert(program.into(), "fixture".into());
            }
            evidence(json!({"kind":"execute","rawInput":{"command":args}})).inspect(h, false, false)
        };
        let read = inspect(json!(["cat", "src/a"]));
        assert_eq!(read.decide(Plan, false, None, false), AllowOnce);
        assert_eq!(read.decide(AcceptEdits, false, None, false), Ask);
        let write = inspect(json!("mkdir -p tmp/out"));
        assert_eq!(write.decide(Auto, false, None, false), AllowOnce);
        assert_eq!(write.decide(AcceptEdits, false, None, false), Ask);
        assert!(matches!(write.decide(Plan, false, None, false), Refuse(_)));
        for cmd in [
            "git push origin main",
            "unknown",
            "bash -c \"$cmd\"",
            "cat ../outside",
        ] {
            assert_eq!(
                inspect(json!(cmd)).decide(AllowInProject, false, None, false),
                Ask,
                "{cmd}"
            );
        }
        let network = inspect(json!("curl https://example.org"));
        assert_eq!(network.decide(Auto, false, None, false), Ask);
        assert_eq!(
            network.decide(AllowInProject, false, None, false),
            AllowOnce
        );
    }

    #[test]
    fn config_mutations_ask_in_every_writable_mode() {
        use Policy::*;
        let (_temp, h) = fixture();
        for mode in [AcceptEdits, Auto, AllowInProject] {
            for (binary, path) in [
                ("opencode", "opencode.json"),
                ("opencode", "opencode.jsonc"),
                ("opencode", "OPENCODE.JSON"),
                ("opencode", ".opencode/plugin/a"),
                ("opencode", ".config/opencode/settings"),
                ("other", ".agent/plugins/a"),
            ] {
                let inspect = |kind: &str, input: Value| {
                    let env = BTreeMap::from([("HOME".into(), h.cwd.display().to_string())]);
                    evidence(json!({"kind":kind,"rawInput":input}))
                        .inspect(
                            host(&h.cwd, h.projects.clone(), env, binary, &[".agent"]),
                            false,
                            false,
                        )
                        .decide(mode, false, None, false)
                };
                for kind in ["edit", "delete"] {
                    assert_eq!(inspect(kind, json!({"path":path})), Decision::Ask);
                    assert_eq!(inspect(kind, json!({"path":"src/a"})), Decision::AllowOnce);
                }
                assert_eq!(
                    inspect("move", json!({"from":path,"to":"ordinary"})),
                    Decision::Ask
                );
                assert_eq!(
                    inspect("move", json!({"to":path,"from":"ordinary"})),
                    Decision::Ask
                );
                assert_eq!(inspect("read", json!({"path":path})), Decision::AllowOnce);
            }
        }
    }

    #[test]
    fn publishing_depends_on_run_membership() {
        for line in ["git push origin main", "gh pr create --fill"] {
            let (temp, mut h) = fixture();
            let repo = git2::Repository::init(&h.cwd).unwrap();
            effects::tests::main_branch(&repo);
            repo.remote("origin", "https://example.org/project.git")
                .unwrap();
            h.lookup = effects::Lookup::Supplied;
            h.platform = Platform::Gnu;
            let global = temp.join("gitconfig");
            std::fs::write(&global, "").unwrap();
            h.environment
                .insert("GIT_CONFIG_GLOBAL".into(), global.display().to_string());
            h.environment
                .insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
            for cmd in ["git", "gh"] {
                h.identities.insert(cmd.into(), "fixture".into());
            }
            let s = evidence(json!({"kind":"execute","rawInput":{"command":line}}))
                .inspect(h, false, false);
            assert_eq!(
                s.decide(Policy::AllowInProject, false, None, false),
                Decision::AllowOnce,
                "{s:?}"
            );
            assert_eq!(s.decide(Policy::Auto, false, None, false), Decision::Ask);
            assert_eq!(
                s.decide(Policy::AllowInProject, false, None, true),
                Decision::Ask
            );
            assert_eq!(
                s.decide(Policy::AllowInProject, false, Some("held".into()), true),
                Decision::Refuse("held".into())
            );
        }
    }
}

#[cfg(test)]
#[path = "../auto-eval/mod.rs"]
mod auto_eval;
