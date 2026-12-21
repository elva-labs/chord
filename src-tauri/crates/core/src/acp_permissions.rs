//! Evidence from ACP tool calls. Presentation text never identifies an operation.
use crate::command_effects::{self as effects, Analysis, Host, Input, Kind, Platform, Shell};
use crate::conversation_policy::Policy;
use effects::{Mode, Verdict};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Evidence {
    kind: Option<Value>,
    raw: Option<Value>,
    locations: Option<Value>,
    diffs: Option<Value>,
    conflict: bool,
}

fn merge(slot: &mut Option<Value>, value: &Value) -> bool {
    if value.is_null() {
        return false;
    }
    match slot {
        Some(old) => old != value,
        None => {
            *slot = Some(value.clone());
            false
        }
    }
}

impl Evidence {
    pub(super) fn is_command(&self) -> bool {
        self.kind.as_ref().is_some_and(|k| k == "execute")
    }

    pub(super) fn observe(&mut self, call: &Value) {
        self.conflict |= merge(&mut self.kind, &call["kind"]);
        for key in ["args", "rawInput"] {
            self.conflict |= merge(&mut self.raw, &call[key]);
        }
        self.conflict |= merge(&mut self.locations, &call["locations"]);
        if let Some(content) = call.get("content").filter(|v| !v.is_null()) {
            if let Some(items) = content.as_array() {
                let diffs: Vec<_> = items
                    .iter()
                    .filter(|v| v["type"] == "diff")
                    .cloned()
                    .collect();
                if !diffs.is_empty() {
                    self.conflict |= merge(&mut self.diffs, &Value::Array(diffs));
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

    fn decode(&self) -> Option<Request<'_>> {
        if self.conflict {
            return None;
        }
        let kind = self.kind.as_ref()?.as_str()?;
        let raw = self.raw.as_ref();
        let fields = match raw {
            Some(v) => Some(v.as_object()?),
            None => None,
        };
        let mut cwd = None;
        let mut command = None;
        let mut source = None;
        let mut destination = None;
        let mut path = None;
        let mut diffs = self.diffs.as_ref();
        let mut locations = self.locations.as_ref();
        for (key, value) in fields.into_iter().flatten() {
            match key.as_str() {
                "cwd" | "workdir" | "workingDirectory" | "Cwd" | "WorkingDirectory" => {
                    assign(&mut cwd, literal(value)?)?
                }
                "command" | "CommandLine" | "commandLine" | "cmd" if kind == "execute" => {
                    assign(&mut command, value)?
                }
                "filePath" | "file_path" | "path" | "Path" => assign(&mut path, literal(value)?)?,
                "source" | "from" | "sourcePath" => assign(&mut source, literal(value)?)?,
                "destination" | "to" | "destinationPath" => {
                    assign(&mut destination, literal(value)?)?
                }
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
        let locations = paths(locations, false)?;
        let diffs = paths(diffs, true)?;
        let mut files = vec![];
        if kind == "execute"
            && path.is_none()
            && source.is_none()
            && destination.is_none()
            && locations.is_empty()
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
                "read" if diffs.is_empty() => Kind::Read,
                "edit" => Kind::Write,
                "delete" if diffs.is_empty() => Kind::Delete,
                _ => return None,
            };
            if let Some(p) = path {
                if !diffs.is_empty() && diffs != [p] {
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
                    || files.iter().any(|(_, p)| !locations.contains(p))))
        {
            return None;
        }
        Some(Request {
            cwd,
            action: Action::Files(files),
        })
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

#[derive(Debug)]
struct Request<'a> {
    cwd: Option<&'a str>,
    action: Action<'a>,
}
#[derive(Debug)]
enum Action<'a> {
    Text(&'a str),
    Argv(Vec<String>),
    Files(Vec<(Kind, &'a str)>),
}

impl Request<'_> {
    fn analyze(&self, host: &mut Host) -> Vec<Analysis> {
        let mut reports = vec![];
        if let Some(cwd) = self.cwd {
            reports.push(effects::analyze(
                host,
                Input::File(Kind::Read, Path::new(cwd)),
            ));
            host.cwd = host.cwd.join(cwd);
        }
        match &self.action {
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
                let mut report = effects::analyze(host, Input::Text(shell, s));
                if report.commands.is_empty() {
                    report.ambiguous.push("No identifiable command".into())
                }
                if host.platform == Platform::Windows {
                    report.ambiguous.push("Unknown Windows shell".into())
                }
                reports.push(report)
            }
            Action::Argv(args) => reports.push(effects::analyze(host, Input::Argv(args))),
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
    binary: Option<&str>,
) -> Host {
    if cfg!(windows) {
        if let Some((_, path)) = environment
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        {
            environment.insert("PATH".into(), path.clone());
        }
    }
    let interpreter = if binary == Some("opencode") && cfg!(unix) {
        opencode_shell(cwd, &environment)
    } else {
        None
    };
    Host {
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
    Ask,
    Refuse(String),
}

#[derive(Debug)]
pub(super) struct Snapshot {
    reports: Vec<Analysis>,
    foreign: bool,
    publishes: bool,
}

impl Evidence {
    pub(super) fn inspect(&self, mut host: Host, foreign: bool) -> Snapshot {
        let reports = self
            .decode()
            .map(|request| request.analyze(&mut host))
            .unwrap_or_default();
        let publishes = reports.iter().any(|a| {
            a.commands.iter().any(|s| crate::run::hands_over(s))
                || a.effects.iter().any(|e| e.kind == Kind::Publish)
        });
        Snapshot {
            reports,
            foreign,
            publishes,
        }
    }
}

impl Snapshot {
    pub(super) fn fingerprints(&self) -> Vec<[u8; 32]> {
        self.reports.iter().map(|r| r.fingerprint).collect()
    }

    pub(super) fn held(
        &self,
        registry: &crate::adapter::Registry,
        home: &Path,
        token: &str,
    ) -> Option<String> {
        if self.reports.is_empty() {
            return crate::run::hand_over_held(registry, home, token);
        }
        self.reports
            .iter()
            .find_map(|r| r.hold(registry, home, token))
    }

    pub(super) fn decide(&self, policy: Policy, read_only: bool, held: Option<String>) -> Decision {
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
        let mut decision = if self.publishes { Ask } else { AllowOnce };
        for report in &self.reports {
            let result = report.decide(mode, read_only, false, None);
            match result.verdict {
                Verdict::Refuse => return Refuse(result.reason),
                Verdict::Ask | Verdict::Review => decision = Ask,
                Verdict::Allow => (),
            }
        }
        decision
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
            host(&root, vec![root.clone()], Default::default(), None),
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
            let reports = e.decode().unwrap().analyze(&mut h);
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
        let first = req.analyze(&mut h);
        std::os::unix::fs::symlink(temp.path(), link).unwrap();
        let next = req.analyze(&mut h);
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
            evidence(json!({"kind":kind,"rawInput":input})).inspect(h, foreign)
        };
        let read = inspect("read", json!({"path":"src/a"}), false);
        let edit = inspect("edit", json!({"filePath":"src/a"}), false);
        let external = inspect("move", json!({"from":"src/a","to":"../other"}), false);
        for mode in [Plan, AskFirst, AcceptEdits, Auto, AllowInProject] {
            assert_eq!(
                read.decide(mode, false, None),
                if mode == AskFirst { Ask } else { AllowOnce }
            );
            assert_eq!(
                read.decide(mode, false, Some("held".into())),
                Refuse("held".into())
            );
            assert!(matches!(edit.decide(mode, true, None), Refuse(_)));
            if mode == Plan {
                assert!(matches!(edit.decide(mode, false, None), Refuse(_)));
                assert!(matches!(external.decide(mode, false, None), Refuse(_)));
            } else {
                assert_eq!(external.decide(mode, false, None), Ask);
                assert_eq!(
                    edit.decide(mode, false, None),
                    if mode == AskFirst { Ask } else { AllowOnce }
                );
            }
            assert_eq!(
                inspect("read", json!({"path":".env"}), false).decide(mode, false, None),
                Ask
            );
        }
        for s in [
            inspect("read", json!({"path":"src/a"}), true),
            inspect("unknown", json!({}), false),
        ] {
            assert_eq!(s.decide(Auto, false, None), Ask);
            assert!(matches!(s.decide(Plan, false, None), Refuse(_)));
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
            evidence(json!({"kind":"execute","rawInput":{"command":args}})).inspect(h, false)
        };
        let read = inspect(json!(["cat", "src/a"]));
        assert_eq!(read.decide(Plan, false, None), AllowOnce);
        assert_eq!(read.decide(AcceptEdits, false, None), Ask);
        let write = inspect(json!("mkdir -p tmp/out"));
        assert_eq!(write.decide(Auto, false, None), AllowOnce);
        assert_eq!(write.decide(AcceptEdits, false, None), Ask);
        assert!(matches!(write.decide(Plan, false, None), Refuse(_)));
        for cmd in [
            "git push origin main",
            "gh pr create",
            "unknown",
            "bash -c \"$cmd\"",
            "cat ../outside",
        ] {
            assert_eq!(
                inspect(json!(cmd)).decide(AllowInProject, false, None),
                Ask,
                "{cmd}"
            );
        }
        let network = inspect(json!("curl https://example.org"));
        assert_eq!(network.decide(Auto, false, None), Ask);
        assert_eq!(network.decide(AllowInProject, false, None), AllowOnce);
    }
}
