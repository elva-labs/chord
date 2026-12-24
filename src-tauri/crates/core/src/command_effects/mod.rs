//! Host-local, read-only command analysis. No process is started.
//! Supply a fresh host snapshot and repeat analysis before answering.
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};
mod expansion;
mod lookup;
pub use expansion::GlobOptions;
mod profiles;
mod repository;
mod search;
mod shell;
#[cfg(test)]
pub(crate) mod tests;
pub const PROFILE_VERSION: u32 = 37;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Gnu,
    Bsd,
    Windows,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Posix,
    PowerShell,
    Cmd,
}
#[derive(Debug, Clone)]
pub enum Input<'a> {
    Text(Shell, &'a str),
    Argv(&'a [String]),
    File(Kind, &'a Path),
}
#[derive(Debug)]
pub enum Lookup {
    /// Only the executable identities supplied by the caller are verified.
    Supplied,
    /// Resolve programs in the session environment. The interpreter, when
    /// known, supplies the identity of shell builtins in command text.
    Session { interpreter: Option<PathBuf> },
}

#[derive(Debug)]
pub struct Host {
    pub platform: Platform,
    pub globs: Option<GlobOptions>,
    /// Uppercase drive letters mapped to mounted filesystem snapshots.
    /// Empty for a native Windows session, which uses the OS directly.
    pub windows_drives: BTreeMap<char, PathBuf>,
    pub cwd: PathBuf,
    pub projects: Vec<PathBuf>,
    /// Agent settings and plugin directories protected against mutation.
    pub config_paths: Vec<PathBuf>,
    pub environment: BTreeMap<String, String>,
    pub lookup: Lookup,
    /// Exact program names mapped to verified version and digest identities
    /// after shell lookup. Unverified programs are absent in supplied mode.
    pub identities: BTreeMap<String, String>,
    pub aliases: BTreeMap<String, String>,
    pub watcher_generation: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    List,
    Read,
    Write,
    Delete,
    MoveFrom,
    MoveTo,
    Execute,
    Network,
    Publish,
    Privilege,
    Secret,
    Security,
    Bulk,
    Downloaded,
}
use Kind::*;
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    pub resolved: PathBuf,
    pub project: Option<usize>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Effect {
    pub kind: Kind,
    pub source: String,
    pub target: Option<Target>,
}
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Analysis {
    pub effects: Vec<Effect>,
    pub unresolved: Vec<String>,
    /// What each of those is, in words of this module's own: nothing of the
    /// command, its environment or a script it runs.
    pub open: Vec<&'static str>,
    pub ambiguous: Vec<String>,
    pub commands: Vec<String>,
    pub fingerprint: [u8; 32],
    direct: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Plan,
    AskFirst,
    AcceptEdits,
    Auto,
    AllowInProject,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Review,
    Ask,
    Refuse,
}
#[derive(Debug)]
pub struct Decision {
    pub verdict: Verdict,
    pub reason: String,
}
fn same_component(x: &std::ffi::OsStr, y: &std::ffi::OsStr) -> bool {
    if x.eq_ignore_ascii_case(y) {
        return true;
    }
    if x.is_ascii() && y.is_ascii() {
        return false;
    }
    let (Some(x), Some(y)) = (x.to_str(), y.to_str()) else {
        return true;
    };
    x.to_uppercase() == y.to_uppercase() || mac_names_equal(x, y)
}

#[cfg(not(target_os = "macos"))]
fn mac_names_equal(_: &str, _: &str) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn mac_names_equal(x: &str, y: &str) -> bool {
    use std::ffi::c_void;
    type StringRef = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithBytes(
            allocator: *const c_void,
            bytes: *const u8,
            len: isize,
            encoding: u32,
            external: u8,
        ) -> StringRef;
        fn CFStringCompare(a: StringRef, b: StringRef, flags: usize) -> isize;
        fn CFRelease(value: StringRef);
    }
    const UTF8: u32 = 0x08000100;
    const CASE_INSENSITIVE: usize = 1;
    const NON_LITERAL: usize = 16;
    // SAFETY: CF copies the live UTF-8 slices. Each non-null created
    // string remains owned through comparison and is released once.
    unsafe {
        let make = |s: &str| {
            CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as isize, UTF8, 0)
        };
        let (a, b) = (make(x), make(y));
        let equal = a.is_null()
            || b.is_null()
            || CFStringCompare(a, b, CASE_INSENSITIVE | NON_LITERAL) == 0;
        for v in [a, b] {
            if !v.is_null() {
                CFRelease(v);
            }
        }
        equal
    }
}

fn protected_path(path: &Path) -> bool {
    let source = path
        .extension()
        .and_then(|v| v.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "rs" | "ts"
                    | "tsx"
                    | "js"
                    | "jsx"
                    | "mjs"
                    | "cjs"
                    | "svelte"
                    | "vue"
                    | "go"
                    | "md"
                    | "java"
                    | "kt"
                    | "swift"
                    | "rb"
                    | "c"
                    | "h"
                    | "cpp"
                    | "hpp"
                    | "cs"
                    | "css"
                    | "html"
            )
        });
    path.iter()
        .any(|component| protected_name(component, source))
}
fn protected_name(component: &std::ffi::OsStr, source: bool) -> bool {
    let n = component.to_string_lossy().to_uppercase().to_lowercase();
    n.starts_with(".env")
        || n.ends_with(".env")
        || n.contains(".env.")
        || !source && n.contains("credential")
        || n.starts_with("id_")
        || n.starts_with("service-account") && n.ends_with(".json")
        || !source
            && ["secret", "secrets"].iter().any(|stem| {
                n.strip_prefix(stem)
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with(['.', '-', '_']))
            })
        || matches!(
            n.as_str(),
            ".pypirc"
                | ".htpasswd"
                | ".vault-token"
                | ".docker"
                | "kubeconfig"
                | "serviceaccountkey.json"
                | ".ssh"
                | ".aws"
                | ".npmrc"
                | ".netrc"
                | ".pgpass"
                | ".kube"
        )
        || [
            ".pem",
            ".key",
            ".keystore",
            ".p12",
            ".pfx",
            ".jks",
            ".tfstate",
            ".tfstate.backup",
        ]
        .iter()
        .any(|suffix| n.ends_with(suffix))
}
fn overlaps(a: &Path, b: &Path) -> bool {
    a.iter().zip(b).all(|(x, y)| same_component(x, y))
}

fn conflict(inputs: &[PathBuf], changes: &[PathBuf]) -> bool {
    inputs
        .iter()
        .any(|p| changes.iter().any(|q| overlaps(p, q)))
}
impl Analysis {
    /// A cached answer is usable only with the same fingerprint. Recompute
    /// once on drift and quarantine a snapshot that keeps changing.
    pub fn revalidate(&self, host: &Host, input: Input<'_>) -> Self {
        let fresh = analyze(host, input.clone());
        if self.fingerprint == fresh.fingerprint {
            return fresh;
        }
        let mut next = analyze(host, input);
        if fresh.fingerprint != next.fingerprint {
            next.ambiguous
                .push("Dependencies changed during analysis".into())
        }
        next
    }

    /// Use at decision and reply time. Include the raw request and expanded operations.
    pub fn hold(
        &self,
        registry: &crate::adapter::Registry,
        home: &Path,
        token: &str,
    ) -> Option<String> {
        self.commands
            .iter()
            .find_map(|s| crate::run::command_held(registry, home, token, s))
            .or_else(|| {
                if !self.ambiguous.is_empty()
                    || !self.unresolved.is_empty()
                    || self
                        .effects
                        .iter()
                        .any(|e| matches!(e.kind, Network | Publish | Execute | Downloaded))
                {
                    crate::run::hand_over_held(registry, home, token)
                } else {
                    None
                }
            })
    }
    pub fn decide(
        &self,
        mode: Mode,
        read_only: bool,
        reviewer: bool,
        held: Option<String>,
    ) -> Decision {
        use Verdict::*;
        let answer = |verdict, s: &str| Decision {
            verdict,
            reason: s.into(),
        };
        if let Some(reason) = held {
            return Decision {
                verdict: Refuse,
                reason,
            };
        }
        let unknown = !self.unresolved.is_empty() || !self.ambiguous.is_empty();
        if (read_only || mode == Mode::Plan)
            && (unknown
                || self
                    .effects
                    .iter()
                    .any(|e| !matches!(e.kind, List | Read | Secret)))
        {
            return answer(Refuse, "Read-only requires proven reads");
        }
        if mode == Mode::AskFirst || mode == Mode::AcceptEdits && !self.direct {
            return answer(Ask, "User approval required by mode");
        }
        for e in &self.effects {
            if matches!(e.kind, Secret | Privilege | Security)
                || e.target.as_ref().is_some_and(|p| p.project.is_none())
                || (mode != Mode::AllowInProject
                    && matches!(e.kind, Network | Publish | Bulk | Downloaded))
            {
                return answer(
                    Ask,
                    &format!("{:?} via {} {:?}", e.kind, e.source, e.target),
                );
            }
        }
        if let Some(s) = self.ambiguous.first() {
            return answer(Ask, s);
        }
        if let Some(s) = self.unresolved.first() {
            return answer(
                if mode == Mode::Auto && reviewer {
                    Review
                } else {
                    Ask
                },
                s,
            );
        }
        answer(Allow, "All identified effects permitted by mode")
    }
}
#[derive(Clone, PartialEq, Eq)]
struct State {
    cwd: PathBuf,
    env: BTreeMap<String, String>,
    locals: BTreeMap<String, String>,
    shell: Shell,
    interpreter: Option<PathBuf>,
    package_script: bool,
    tool_chain: bool,
    build_chain: bool,
    // An export can persist even when its value matches a temporary assignment.
    assignments: usize,
    globs: Option<GlobOptions>,
}
#[derive(Default, Debug)]
struct LinePaths {
    /// Lexical and resolved inputs, including absent files used in lookup.
    dependencies: Vec<PathBuf>,
    /// Paths whose contents or directory entries may change.
    changes: Vec<PathBuf>,
    // Simple data changes do not replace links or executable identities.
    ordinary: std::collections::BTreeSet<usize>,
    prior: usize,
}

struct Scan<'a> {
    host: &'a Host,
    programs: BTreeMap<(PathBuf, String), bool>,
    repositories: BTreeMap<PathBuf, Option<PathBuf>>,
    roots: Vec<PathBuf>,
    report: Analysis,
    hash: Sha256,
    paths: LinePaths,
    budget: usize,
    walk: search::WalkBudget,
    git_metadata: bool,
    probe_depth: Option<usize>,
    source: String,
}
pub fn analyze(host: &Host, input: Input<'_>) -> Analysis {
    analyze_with_budget(host, input, search::WalkBudget::new())
}

fn analyze_with_budget(host: &Host, input: Input<'_>, walk: search::WalkBudget) -> Analysis {
    let report = scan(host, input.clone(), walk);
    if report.search_limited() {
        // A partial walk depends on timing. Keep every search root and all
        // non-search effects, regardless of which walk exhausted the budget.
        analyze_search_roots(host, input)
    } else {
        report
    }
}

pub(crate) fn analyze_search_roots(host: &Host, input: Input<'_>) -> Analysis {
    scan(host, input, search::WalkBudget::roots_only())
}

fn scan(host: &Host, input: Input<'_>, walk: search::WalkBudget) -> Analysis {
    let mut a = Scan {
        host,
        programs: Default::default(),
        repositories: Default::default(),
        roots: vec![],
        report: Analysis::default(),
        hash: Sha256::new(),
        paths: LinePaths::default(),
        budget: 4096,
        walk,
        git_metadata: false,
        probe_depth: None,
        source: "cwd".into(),
    };
    a.hash
        .update(format!("{PROFILE_VERSION} {host:?} {input:?}"));
    for root in &host.projects {
        if root.is_absolute() && root.is_dir() {
            if let Ok(p) = dunce::canonicalize(root) {
                a.roots.push(p);
                continue;
            }
        }
        a.opaque("invalid project root");
    }
    let mut s = State {
        cwd: host.cwd.clone(),
        env: host.environment.clone(),
        locals: BTreeMap::new(),
        shell: Shell::Posix,
        interpreter: None,
        package_script: false,
        tool_chain: false,
        build_chain: false,
        assignments: 0,
        globs: host.globs,
    };
    if !s.cwd.is_absolute() || !s.cwd.is_dir() {
        a.opaque("missing cwd")
    }
    match input {
        Input::Text(shell, line) => {
            s.shell = shell;
            if let Lookup::Session { interpreter } = &host.lookup {
                s.interpreter = interpreter.clone();
            }
            a.text(&mut s, line, 0)
        }
        Input::Argv(args) => {
            if args
                .first()
                .is_some_and(|v| v.contains('=') || host.aliases.contains_key(v))
            {
                a.opaque("argv is not shell syntax")
            }
            a.command(&mut s, args, 0)
        }
        Input::File(k, p) => {
            a.report.direct = true;
            a.source = "file".into();
            if !matches!(k, Read | Write | Delete | MoveFrom | MoveTo) {
                a.opaque("invalid file operation")
            }
            a.path(&s, k, p);
        }
    }
    a.hash.update(format!("{:?} {:?}", a.report, a.paths));
    a.report.fingerprint = a.hash.finalize().into();
    a.report
}
impl Scan<'_> {
    fn depend(&mut self, path: &Path) {
        self.input_path(path, false)
    }
    fn input_path(&mut self, path: &Path, data: bool) {
        if self.paths.changes[..self.paths.prior]
            .iter()
            .enumerate()
            .any(|(i, p)| overlaps(p, path) && !(data && self.paths.ordinary.contains(&i)))
        {
            self.opaque("earlier command may change path resolution");
        }
        self.paths.dependencies.push(path.into());
    }
    fn opaque(&mut self, why: &str) {
        self.report
            .ambiguous
            .push(format!("{}: {why}", self.source))
    }
    fn unknown(&mut self, why: &'static str) {
        self.report.open.push(why);
        self.report
            .unresolved
            .push(format!("{}: {why}", self.source))
    }
    fn spend(&mut self, depth: usize) -> bool {
        if depth > 12 || self.budget == 0 {
            self.opaque("analysis limit");
            false
        } else {
            self.budget -= 1;
            true
        }
    }
    fn effect(&mut self, kind: Kind) {
        if kind == Publish {
            self.opaque("publication requires approval");
        }
        self.record_effect(kind)
    }
    fn record_effect(&mut self, kind: Kind) {
        self.report.effects.push(Effect {
            kind,
            source: self.source.clone(),
            target: None,
        })
    }
    fn windows_path(&mut self, s: &State, raw: &str) -> PathBuf {
        let text = raw.replace('\\', "/");
        let bytes = text.as_bytes();
        let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1..3] == *b":/";
        let tail = if drive { &text[3..] } else { &text };
        if tail.starts_with('/')
            || tail.contains(':')
            || tail
                .split('/')
                .any(|p| p.ends_with(' ') || p.ends_with('.') && p != "." && p != "..")
        {
            self.opaque("ambiguous Windows path")
        }
        let mounts = &self.host.windows_drives;
        if mounts.is_empty() && cfg!(windows) {
            return s.cwd.join(raw);
        }
        let mut path = if drive {
            let letter = (bytes[0] as char).to_ascii_uppercase();
            let Some(root) = mounts
                .get(&letter)
                .filter(|p| p.is_absolute() && p.is_dir())
            else {
                self.opaque("unmapped Windows drive");
                return PathBuf::from(format!("/{text}"));
            };
            root.clone()
        } else {
            s.cwd.clone()
        };
        // Resolve each component on a mounted snapshot before the ordinary
        // symlink and deepest-existing-ancestor checks. Reject case collisions.
        for part in tail.split('/') {
            if part.is_empty() || part == "." {
                continue;
            }
            if part == ".." {
                if !mounts.values().any(|root| root == &path) {
                    path.push(part)
                }
                continue;
            }
            if !part.is_ascii() {
                self.opaque("non-ASCII Windows case mapping")
            }
            let mut found = None;
            if let Ok(entries) = fs::read_dir(&path) {
                for entry in entries {
                    if !self.spend(0) {
                        return path;
                    }
                    let Ok(entry) = entry else {
                        self.opaque("unreadable Windows directory");
                        continue;
                    };
                    let file = entry.file_name();
                    if file.eq_ignore_ascii_case(part) && found.replace(file).is_some() {
                        self.opaque("ambiguous Windows case")
                    }
                }
            }
            path.push(found.unwrap_or_else(|| part.into()));
        }
        path
    }

    fn agent_config(&self, path: &Path, recursive: bool) -> bool {
        // A newly created name has no canonical casing yet.
        let under = |path: &Path, root: &Path| {
            let mut parts = path.iter();
            root.iter()
                .all(|part| parts.next().is_some_and(|p| same_component(p, part)))
        };
        self.host
            .config_paths
            .iter()
            .any(|config| under(path, config) || recursive && under(config, path))
    }

    fn data_path(&mut self, s: &State, k: Kind, name: &str) -> PathBuf {
        let start = self.paths.changes.len();
        let target = self.path(s, k, name);
        if target == s.cwd.join(name)
            && !Path::new(name)
                .iter()
                .any(|c| c.to_string_lossy().starts_with('.'))
            && (k != Delete || target.is_file())
        {
            self.paths.ordinary.extend(start..self.paths.changes.len());
        }
        target
    }
    fn path(&mut self, s: &State, k: Kind, name: impl AsRef<Path>) -> PathBuf {
        let name = name.as_ref();
        let raw = name.to_string_lossy();
        if !self.spend(0) {
            return s.cwd.join(name);
        }

        if raw.is_empty() || raw.contains('\0') {
            self.opaque("empty or invalid path")
        }
        let windows = self.host.platform == Platform::Windows;
        let full = if windows {
            self.windows_path(s, &raw)
        } else {
            s.cwd.join(name)
        };
        let mut p = PathBuf::new();
        let mut missing = false;
        let mut link = false;
        for part in full.components() {
            match part {
                Component::ParentDir => {
                    if missing || link {
                        self.opaque("ambiguous parent traversal")
                    }
                    p.pop();
                }
                Component::Normal(x) => {
                    p.push(x);
                    match fs::symlink_metadata(&p) {
                        Ok(m) => {
                            if m.is_symlink() {
                                self.depend(&p);
                            }
                            link |= m.is_symlink();
                            self.hash.update(format!(
                                "{p:?} {:?} {:?}",
                                (!m.is_dir()).then(|| m.modified()),
                                fs::read_link(&p)
                            ));
                            match dunce::canonicalize(&p) {
                                Ok(q) => p = q,
                                Err(_) => self.opaque("unresolved link"),
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing = true,
                        Err(_) => self.opaque("inaccessible path"),
                    }
                }
                _ => p.push(part),
            }
        }
        for path in [&full, &p] {
            self.input_path(
                path,
                !link && (self.git_metadata || matches!(k, Read | List | Write | Delete)),
            );
            if matches!(k, Write | Delete | MoveFrom | MoveTo) {
                self.paths.changes.push(path.clone());
            }
            if full == p {
                break;
            }
        }
        let project = self
            .roots
            .iter()
            .position(|r| p.starts_with(r))
            .or_else(|| {
                // A linked checkout can share its main checkout's installed
                // tools. Scope the resolved path, never a link's spelling.
                if !matches!(k, Read | Execute) || !p.iter().any(|part| part == "node_modules") {
                    return None;
                }
                let (owner, root) = self
                    .roots
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| s.cwd.starts_with(r))
                    .max_by_key(|(_, r)| r.components().count())?;
                let main = crate::git::main_worktree(root)?;
                p.starts_with(main.join("node_modules")).then_some(owner)
            });
        if matches!(k, Delete | MoveFrom | MoveTo)
            && self.roots.iter().any(|root| root.starts_with(&p))
        {
            self.effect(Security)
        }
        if matches!(k, Write | Delete | MoveFrom | MoveTo)
            && [&full, &p]
                .iter()
                .any(|path| self.agent_config(path, k != Write))
        {
            self.effect(Security);
        }
        for x in [&full, &p] {
            if k != List && protected_path(x) {
                self.effect(Secret);
            }
            for c in x.iter() {
                let n = c.to_string_lossy().to_uppercase().to_lowercase();

                if !matches!(k, List | Read)
                    && matches!(
                        n.as_str(),
                        ".gitconfig"
                            | ".bashrc"
                            | ".zshrc"
                            | "authorized_keys"
                            | ".githooks"
                            | ".chord"
                    )
                {
                    self.effect(Security)
                }
            }
            if !self.git_metadata
                && !matches!(k, List | Read)
                && x.iter().any(|part| part.eq_ignore_ascii_case(".git"))
            {
                self.effect(Security)
            }
        }
        self.report.effects.push(Effect {
            kind: k,
            source: self.source.clone(),
            target: Some(Target {
                resolved: p.clone(),
                project,
            }),
        });
        p
    }
    fn body(&mut self, p: &Path) -> Option<String> {
        self.depend(p);
        if let Ok(real) = dunce::canonicalize(p) {
            self.depend(&real);
        }
        self.hash.update(format!(
            "{p:?} {:?}",
            fs::symlink_metadata(p).map(|m| m.modified())
        ));
        match fs::metadata(p) {
            Ok(m) if m.is_file() && m.len() <= 65536 => {
                if let Ok(body) = fs::read_to_string(p) {
                    self.hash.update(body.as_bytes());
                    return Some(body);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !p.is_symlink() => return None,
            _ => {}
        }
        self.opaque("cannot inspect script");
        None
    }
}
