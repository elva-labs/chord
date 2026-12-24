//! OpenCode merges instructions, plugins and MCP entries across
//! config sources. Only provider settings cross into the scratch profile.
use crate::adapter::{self, Harness};
use crate::short_lived::ShortLived;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use std::{
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

fn read(path: &Path) -> Result<Option<Value>, String> {
    match fs::read(path) {
        Ok(bytes) => jsonc(&bytes).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("cannot read OpenCode profile".into()),
    }
}

fn provider_settings(mut data: Value) -> Result<Value, String> {
    let fields = data.as_object_mut().ok_or("invalid OpenCode config")?;
    fields.retain(|k, _| {
        matches!(
            k.as_str(),
            "model" | "provider" | "enabled_providers" | "disabled_providers"
        )
    });
    Ok(data)
}

pub(crate) fn managed(vars: &HashMap<String, String>) -> bool {
    let dir = if cfg!(windows) {
        PathBuf::from(
            vars.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("ProgramData"))
                .map(|(_, v)| v.as_str())
                .unwrap_or(r"C:\ProgramData"),
        )
        .join("opencode")
    } else if cfg!(target_os = "macos") {
        // Device and user preferences both have precedence over inline config.
        let root = Path::new("/Library/Managed Preferences");
        if root.try_exists().unwrap_or(true) {
            let plist = "ai.opencode.managed.plist";
            if root.join(plist).try_exists().unwrap_or(true)
                || fs::read_dir(root)
                    .map(|mut entries| {
                        entries.any(|entry| {
                            entry
                                .map(|e| e.path().join(plist).is_file())
                                .unwrap_or(true)
                        })
                    })
                    .unwrap_or(true)
            {
                return true;
            }
        }
        PathBuf::from("/Library/Application Support/opencode")
    } else {
        PathBuf::from("/etc/opencode")
    };
    ["opencode.json", "opencode.jsonc"]
        .iter()
        .any(|file| dir.join(file).try_exists().unwrap_or(true))
}

pub(super) fn launch(
    routes: &super::Harnesses,
    h: &dyn Harness,
    account: Option<&Path>,
    scratch: &Path,
    cwd: &Path,
    review: Option<(&str, &super::Request)>,
) -> Result<Launch, String> {
    prepare(routes, h, account, scratch, cwd, review, None)?.verified()
}

/// An isolated profile that no process has confirmed yet.
pub(crate) struct Prepared {
    binary: PathBuf,
    vars: HashMap<String, String>,
    persistent: PathBuf,
    scratch: PathBuf,
    cwd: PathBuf,
    config: Value,
    auth: Value,
    hash: Sha256,
    deadline: Instant,
    cancel: Option<crate::short_lived::Cancel>,
}

/// Reads the binary, the configuration and the login a reviewer would run
/// with. Once the binary's identity is known this starts no process.
pub(crate) fn prepare(
    routes: &super::Harnesses,
    h: &dyn Harness,
    account: Option<&Path>,
    scratch: &Path,
    cwd: &Path,
    review: Option<(&str, &super::Request)>,
    discovery: Option<crate::short_lived::Cancel>,
) -> Result<Prepared, String> {
    let cancel = discovery.or_else(|| review.and_then(|(_, request)| request.cancel.clone()));
    let home = routes.home;
    let env = routes.vars;
    let deadline = review.map_or_else(
        || Instant::now() + Duration::from_secs(30),
        |(_, r)| r.deadline,
    );
    let unavailable = "no isolated ACP launch for this harness; use a reviewer bridge";
    let manifest = h.reviewer_manifest().ok_or(unavailable)?;
    let acp = manifest
        .conversation
        .as_ref()
        .filter(|a| manifest.binary == "opencode" && a.args == ["acp"])
        .ok_or(unavailable)?;
    let timeout = Duration::from_secs(5).min(deadline.saturating_duration_since(Instant::now()));
    if timeout.is_zero() {
        return Err("review timed out".into());
    }
    let binary = crate::manifest::locate_with_timeout(
        env,
        &manifest.binary,
        manifest.identity().as_ref(),
        timeout,
        cancel.as_ref(),
    )
    .program(&manifest.binary, &manifest.product)?;
    if !binary.is_absolute() {
        return Err("reviewer requires an absolute executable path".into());
    }
    let mut vars = env.clone();
    vars.extend(acp.env.iter().cloned());
    if let Some(dir) = account {
        let key = h.describe().dir_var.as_ref();
        if !matches!(
            key,
            "XDG_DATA_HOME" | "XDG_CONFIG_HOME" | "OPENCODE_CONFIG_DIR"
        ) || !dir.is_absolute()
        {
            return Err("unsupported OpenCode account directory; use a reviewer bridge".into());
        }
        vars.insert(key.into(), dir.to_string_lossy().into_owned());
    }
    let managed = (routes.managed)(&vars);
    if managed {
        return Err("managed OpenCode config can override reviewer isolation".into());
    }
    let base = |key: &str, default: &str| {
        vars.get(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(default))
            .join("opencode")
    };
    let source = base("XDG_CONFIG_HOME", ".config");
    let mut files = vec![
        source.join("config.json"),
        source.join("opencode.json"),
        source.join("opencode.jsonc"),
    ];
    if let Some(path) = vars.get("OPENCODE_CONFIG") {
        files.push(path.into());
    }
    if let Some(dir) = vars.get("OPENCODE_CONFIG_DIR") {
        files.extend(["opencode.json", "opencode.jsonc"].map(|file| Path::new(dir).join(file)));
    }
    // The build agent grants access to truncated output unless this
    // specific glob is denied. A wildcard denial hides the tools themselves.
    let output = scratch
        .join("XDG_DATA_HOME")
        .join("opencode")
        .join("tool-output")
        .join("*");
    let glob = output.to_str().ok_or("invalid OpenCode scratch path")?;
    let mut config = json!({"permission":{"*":"deny","external_directory":{(glob):"deny"}},"agent":{"title":{"disable":true}},
        "share":"disabled","snapshot":false,"autoupdate":false});
    let agent = &mut config["agent"]["chord-review"];
    *agent = json!({"mode":"primary","permission":{"*":"deny"},"prompt":"Review only."});
    if let Some((model, request)) = review {
        if [request.policy, model]
            .iter()
            .any(|text| text.contains("{env:") || text.contains("{file:"))
        {
            return Err("OpenCode substitutions are forbidden in review policy or model".into());
        }
        agent["prompt"] = json!(request.policy);
        agent["model"] = json!(model);
    }
    config["default_agent"] = json!("chord-review");
    for path in files {
        if !path.is_absolute() {
            return Err("relative OpenCode configuration path".into());
        }
        if let Some(data) = read(&path)? {
            merge(
                &mut config,
                resolve(
                    data,
                    path.parent().ok_or("missing config directory")?,
                    home,
                    &vars,
                )?,
            );
        }
    }
    if let Some(content) = vars.get("OPENCODE_CONFIG_CONTENT") {
        merge(
            &mut config,
            resolve(jsonc(content.as_bytes())?, cwd, home, &vars)?,
        );
    }
    let mut auth = match vars.get("OPENCODE_AUTH_CONTENT") {
        Some(content) => {
            serde_json::from_str(content).map_err(|_| "invalid OpenCode credentials")?
        }
        None => {
            read(&base("XDG_DATA_HOME", ".local/share").join("auth.json"))?.unwrap_or(json!({}))
        }
    };
    let entries = auth.as_object_mut().ok_or("invalid OpenCode credentials")?;
    if entries.values().any(|v| v["type"] == "wellknown") {
        return Err("remote OpenCode configuration prevents isolation".into());
    }
    if let Some((provider, _)) = review.and_then(|(m, _)| m.split_once('/')) {
        if entries.get(provider).is_some_and(|v| v["type"] != "api") {
            return Err("this OpenCode login requires plugins; use a reviewer bridge".into());
        }
    }
    entries.retain(|_, v| v["type"] == "api");
    vars.retain(|k, _| !k.to_ascii_uppercase().starts_with("OPENCODE_") || k == "OPENCODE_API_KEY");
    let persistent = crate::home::dir(home).join("reviewer-opencode");
    check_folder(&persistent, deadline)?;
    // Only the generated output glob changes with every scratch folder.
    // Hash resolved provider and login values so replacements invalidate
    // discovery without retaining credentials in the cache.
    let mut stable = config.clone();
    stable["permission"]["external_directory"] = json!({"<scratch>":"deny"});
    let mut hash = Sha256::new();
    let meta = fs::metadata(&binary).map_err(|e| e.to_string())?;
    let ordered: std::collections::BTreeMap<_, _> = vars.iter().collect();
    hash.update(format!(
        "{binary:?} {:?} {:?} {} {managed} {persistent:?} {account:?}",
        meta.modified().map_err(|e| e.to_string())?,
        meta.len(),
        stable
    ));
    hash.update(serde_json::to_vec(&ordered).unwrap());
    hash.update(auth.to_string());
    Ok(Prepared {
        binary,
        vars,
        persistent,
        scratch: scratch.to_owned(),
        cwd: cwd.to_owned(),
        config,
        auth,
        hash,
        deadline,
        cancel,
    })
}

impl Prepared {
    /// Consent follows provider settings and credentials across binary updates.
    pub(crate) fn identity(&self) -> Option<String> {
        let mut hash = Sha256::new();
        hash.update(self.auth.to_string());
        hash.update(self.config["provider"].to_string());
        let provider_vars: std::collections::BTreeMap<_, _> = self
            .vars
            .iter()
            .filter(|(name, _)| {
                let key = name.to_ascii_uppercase();
                [
                    "_API_KEY",
                    "_TOKEN",
                    "_BASE_URL",
                    "_ENDPOINT",
                    "_CREDENTIALS",
                    "_API_URL",
                ]
                .iter()
                .any(|suffix| key.ends_with(suffix))
                    || ["AWS_", "GOOGLE_", "AZURE_", "ANTHROPIC_", "OPENAI_"]
                        .iter()
                        .any(|prefix| key.starts_with(prefix))
            })
            .collect();
        hash.update(serde_json::to_vec(&provider_vars).unwrap());
        if provider_vars.is_empty()
            && self.auth.as_object()?.is_empty()
            && self.config["provider"].is_null()
        {
            return None;
        }
        Some(super::digest(hash))
    }

    pub fn key(&self) -> [u8; 32] {
        self.hash.clone().finalize().into()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = adapter::process(&self.binary, &self.vars);
        adapter::prepare_process(&mut cmd, &self.cwd, &self.vars);
        cmd.args(args).env("XDG_CONFIG_HOME", &self.persistent);
        for key in [
            "HOME",
            "USERPROFILE",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
        ] {
            cmd.env(key, self.scratch.join(key));
        }
        for key in [
            "PURE",
            "DISABLE_DEFAULT_PLUGINS",
            "DISABLE_PROJECT_CONFIG",
            "DISABLE_CLAUDE_CODE",
            "DISABLE_EXTERNAL_SKILLS",
            "DISABLE_AUTOUPDATE",
            "DISABLE_MODELS_FETCH",
            "DISABLE_AUTOCOMPACT",
        ] {
            cmd.env(format!("OPENCODE_{key}"), "1");
        }
        cmd.env(
            "OPENCODE_EXPERIMENTAL_OUTPUT_TOKEN_MAX",
            super::OUTPUT_TOKENS.to_string(),
        );
        cmd.env("OPENCODE_CONFIG_CONTENT", self.config.to_string())
            .env("OPENCODE_AUTH_CONTENT", self.auth.to_string());
        cmd
    }

    /// Has the binary itself say that the profile isolates the reviewer.
    pub fn verified(self) -> Result<Launch, String> {
        let deadline = self.deadline;
        let probe =
            |args: &[&str]| ShortLived::probe(self.command(args), deadline, self.cancel.clone());
        let version = probe(&["--version"])?;
        if !crate::acp::reviewer::supported(version.trim()) {
            return Err("OpenCode reviewer requires >=1.19.6 and <2".into());
        }
        let mut hash = self.hash.clone();
        hash.update(version);
        let key: [u8; 32] = hash.finalize().into();
        if !CACHE.lock().unwrap().contains_key(&key) {
            let probe = |args: &[&str]| -> Result<Value, String> {
                serde_json::from_str(&probe(args)?)
                    .map_err(|_| "invalid OpenCode debug output".into())
            };
            let resolved = probe(&["debug", "config"])?;
            verify_config(&self.config, &resolved)?;
            verify_agent(&self.config, &probe(&["debug", "agent", "chord-review"])?)?;
            let mut cache = CACHE.lock().unwrap();
            if cache.len() >= 128 {
                cache.clear();
            }
            cache.entry(key).or_default();
        }
        Ok(Launch {
            command: self.command(&["acp"]),
            key,
            cancel: self.cancel,
            deadline,
        })
    }
}

fn merge(target: &mut Value, source: Value) {
    match (target, source) {
        (Value::Object(dst), Value::Object(src)) => {
            for (k, v) in src {
                merge(dst.entry(k).or_insert(Value::Null), v);
            }
        }
        (dst, src) => *dst = src,
    }
}

fn expand_provider_vars(config: &Value, vars: &HashMap<String, String>) -> Result<String, String> {
    let pattern = regex::Regex::new(r"\{env:([^}]+)\}").unwrap();
    let raw = config.to_string();
    let expanded = pattern.replace_all(&raw, |caps: &regex::Captures| {
        let quoted = Value::String(vars.get(&caps[1]).cloned().unwrap_or_default()).to_string();
        quoted[1..quoted.len() - 1].to_owned()
    });
    if expanded.contains("{env:") {
        return Err("unresolved OpenCode provider references prevent isolation".into());
    }
    Ok(expanded.into_owned())
}

type Cache = HashMap<[u8; 32], Option<Vec<String>>>;
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);

pub(crate) struct Launch {
    cancel: Option<crate::short_lived::Cancel>,
    pub command: Command,
    key: [u8; 32],
    deadline: Instant,
}

impl Launch {
    pub fn discover(self, cwd: &Path, list: &mut Vec<String>) -> Result<(), String> {
        let hit = CACHE.lock().unwrap().get(&self.key).cloned().flatten();
        let models = match hit {
            Some(models) => models,
            None => {
                let mut models = vec![];
                crate::acp::reviewer::discover(
                    self.command,
                    cwd,
                    self.deadline,
                    self.cancel,
                    &mut models,
                )?;
                CACHE.lock().unwrap().insert(self.key, Some(models.clone()));
                models
            }
        };
        for model in models {
            if !list.contains(&model) {
                list.push(model);
            }
        }
        Ok(())
    }
}

// OpenCode checks for node_modules and compares declared dependency names
// against the lockfile's root package. PURE never loads the plugin.
const PACKAGE: &str = r#"{"dependencies":{"@opencode-ai/plugin":"*"}}"#;
const LOCKFILE: &str =
    r#"{"lockfileVersion":3,"packages":{"":{"dependencies":{"@opencode-ai/plugin":"*"}}}}"#;
const IGNORE: &str = "node_modules\npackage.json\npackage-lock.json\nbun.lock\n.gitignore";
const DEPENDENCY_FILES: [(&str, &str); 3] = [
    ("package.json", PACKAGE),
    ("package-lock.json", LOCKFILE),
    (".gitignore", IGNORE),
];

fn dependencies_ready(dir: &Path) -> bool {
    DEPENDENCY_FILES.iter().all(|(name, contents)| {
        let path = dir.join(name);
        path.is_file() && fs::read(path).is_ok_and(|bytes| bytes == contents.as_bytes())
    }) && fs::read_dir(dir.join("node_modules")).is_ok_and(|mut entries| entries.next().is_none())
}

fn check_folder(root: &Path, deadline: Instant) -> Result<(), String> {
    let dir = root.join("opencode");
    let bad = "unexpected contents in Chord's OpenCode config directory";
    let failed = |e: std::io::Error| format!("cannot prepare OpenCode reviewer dependencies: {e}");
    fs::create_dir_all(root).map_err(failed)?;
    if root.is_symlink() || root.join("prepare.lock").is_symlink() {
        return Err(bad.into());
    }
    // Chord processes share this folder even when their agent state and
    // OpenCode's own installation locks are in separate scratch directories.
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("prepare.lock"))
        .map_err(failed)?;
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::Error(e)) => return Err(failed(e)),
            Err(std::fs::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err("review timed out".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    if dir.is_symlink() {
        return Err(bad.into());
    }
    let exists = dir.try_exists().map_err(failed)?;
    if exists {
        for entry in fs::read_dir(&dir).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            if entry.path().is_symlink()
                || !matches!(
                    entry.file_name().to_str(),
                    Some(
                        ".gitignore"
                            | "node_modules"
                            | "package.json"
                            | "bun.lock"
                            | "bun.lockb"
                            | "package-lock.json"
                    )
                )
            {
                return Err(bad.into());
            }
        }
        if dependencies_ready(&dir) {
            return Ok(());
        }
    }

    // Publish a complete directory on the same filesystem. A crash before
    // publication leaves either the previous directory or a missing one.
    let stage = tempfile::tempdir_in(root).map_err(failed)?;
    let ready = stage.path().join("ready");
    fs::create_dir_all(ready.join("node_modules")).map_err(failed)?;
    for (name, contents) in DEPENDENCY_FILES {
        fs::write(ready.join(name), contents).map_err(failed)?;
    }
    if exists {
        fs::rename(&dir, stage.path().join("old")).map_err(failed)?;
    }
    fs::rename(ready, dir).map_err(failed)?;
    drop(lock);
    Ok(())
}

fn verify_config(expected: &Value, data: &Value) -> Result<(), String> {
    let agent = &data["agent"]["chord-review"];
    let wanted = &expected["agent"]["chord-review"];
    if data["plugin"] != json!([])
        || data.get("mcp").is_some()
        || data.get("instructions").is_some()
        || data["permission"] != expected["permission"]
        || data["default_agent"] != "chord-review"
        || data["agent"]["title"]["disable"] != true
        || ["mode", "permission", "prompt", "model"]
            .iter()
            .any(|k| agent[*k] != wanted[*k])
    {
        return Err("OpenCode configuration does not isolate the reviewer".into());
    }
    Ok(())
}

fn verify_agent(expected: &Value, data: &Value) -> Result<(), String> {
    let wanted = &expected["agent"]["chord-review"];
    let denied = json!({"permission":"*","action":"deny","pattern":"*"});
    let tools = data["tools"].as_object();
    if data["name"] != "chord-review"
        || data["mode"] != "primary"
        || data["prompt"] != wanted["prompt"]
        || data["permission"].as_array().and_then(|a| a.last()) != Some(&denied)
        || !tools.is_some_and(|t| !t.is_empty() && t.values().all(|v| v == false))
    {
        return Err("OpenCode review agent has unexpected permissions or tools".into());
    }
    if let Some(model) = wanted["model"].as_str() {
        let actual = &data["model"];
        if !model.contains('/')
            || model.split_once('/')
                != actual["providerID"]
                    .as_str()
                    .zip(actual["modelID"].as_str())
        {
            return Err("OpenCode could not verify the pinned model; use provider/model without a variant suffix".into());
        }
    }
    Ok(())
}

// Strip comments and trailing commas only outside JSON strings.
fn jsonc(bytes: &[u8]) -> Result<Value, String> {
    let mut out = bytes.to_vec();
    let mut i = 0;
    let mut comma = None;
    let invalid = "invalid OpenCode JSONC configuration";
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                comma = None;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
                    out[i] = b' ';
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = bytes[i + 2..]
                    .windows(2)
                    .position(|w| w == b"*/")
                    .ok_or(invalid)?
                    + i
                    + 4;
                out[i..end].fill(b' ');
                i = end;
            }
            c => {
                if !c.is_ascii_whitespace() {
                    if matches!(c, b'}' | b']') {
                        if let Some(pos) = comma.take() {
                            out[pos] = b' ';
                        }
                    }
                    comma = (c == b',').then_some(i);
                }
                i += 1;
            }
        }
    }
    serde_json::from_slice(&out).map_err(|_| invalid.into())
}

fn resolve(
    data: Value,
    dir: &Path,
    home: &Path,
    vars: &HashMap<String, String>,
) -> Result<Value, String> {
    let expanded = expand_provider_vars(&provider_settings(data)?, vars)?;
    let re = regex::Regex::new(r"\{file:([^}]+)\}").unwrap();
    let mut output = String::new();
    let mut offset = 0;
    for caps in re.captures_iter(&expanded) {
        let token = caps.get(0).unwrap();
        output.push_str(&expanded[offset..token.start()]);
        let path: String = serde_json::from_str(&format!("\"{}\"", &caps[1]))
            .map_err(|_| "invalid provider path")?;
        let path = path
            .strip_prefix("~/")
            .map_or_else(|| dir.join(&path), |v| home.join(v));
        let content = fs::read_to_string(path).map_err(|_| "cannot read OpenCode provider file")?;
        let quoted = json!(content.trim()).to_string();
        output.push_str(&quoted[1..quoted.len() - 1]);
        offset = token.end();
    }
    output.push_str(&expanded[offset..]);
    if output.contains("{file:") || output.contains("{env:") {
        return Err("nested OpenCode substitutions are not supported".into());
    }
    serde_json::from_str(&output).map_err(|_| "invalid OpenCode provider configuration".into())
}

#[test]
#[ignore = "requires an installed OpenCode binary"]
fn real_opencode_reviewer_isolation() {
    use crate::{adapter::Registry, manifest, manifest_harness::ManifestHarness};
    let home = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let cwd = scratch.path().join("work");
    fs::create_dir(&cwd).unwrap();
    let mut m = manifest::parse(manifest::tests::FULL, "kestrel").unwrap();
    m.binary = "opencode".into();
    m.conversation.as_mut().unwrap().args = vec!["acp".into()];
    let harness = ManifestHarness::new("kestrel.toml", m);
    let vars = HashMap::from([("PATH".into(), std::env::var("PATH").unwrap())]);
    let routes = super::Harnesses {
        home: home.path(),
        vars: &vars,
        accounts: &Default::default(),
        registry: &Registry::for_test(vec![]),
        managed,
    };
    launch(&routes, &harness, None, scratch.path(), &cwd, None).unwrap();
    assert!(dependencies_ready(
        &crate::home::dir(home.path()).join("reviewer-opencode/opencode")
    ));
}

#[test]
fn jsonc_preserves_strings_and_resolves_files_from_their_config() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("custom");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("key"), "  a\"b\n").unwrap();
    let config = jsonc(
        br#"{
        // provider setup
        "provider":{"p":{"options":{
            "apiKey":"{file:key}",
            "baseURL":"https://example.test/\"/* literal */,}", /* comment */
        },},},
        "enabled_providers":["p", // trailing
        ],
    }"#,
    )
    .unwrap();
    let resolved = resolve(config, &dir, home.path(), &HashMap::new()).unwrap();
    assert_eq!(
        resolved["provider"]["p"]["options"],
        json!({"apiKey":"a\"b","baseURL":"https://example.test/\"/* literal */,}"})
    );
    assert_eq!(resolved["enabled_providers"], json!(["p"]));
    assert!(jsonc(b"{} /*").is_err());
    assert!(resolve(
        json!({"model":"{file:missing}"}),
        &dir,
        home.path(),
        &HashMap::new()
    )
    .is_err());
}

#[test]
fn resolved_config_and_agent_must_both_be_isolated() {
    let expected = json!({"permission":{"*":"deny"},"default_agent":"chord-review","agent":{
        "title":{"disable":true},"chord-review":{"mode":"primary","prompt":"policy","permission":{"*":"deny"}}
    }});
    let mut resolved = expected.clone();
    resolved["plugin"] = json!([]);
    verify_config(&expected, &resolved).unwrap();
    for (key, value) in [
        ("plugin", json!(["external"])),
        ("mcp", json!({})),
        ("instructions", json!(["file"])),
        ("permission", json!({"*":"deny","read":"allow"})),
    ] {
        let mut bad = resolved.clone();
        bad[key] = value;
        assert!(verify_config(&expected, &bad).is_err());
    }
    let mut agent = json!({"name":"chord-review","prompt":"policy","mode":"primary","permission":[{"action":"deny","permission":"*","pattern":"*"}],"tools":{"read":false}});
    verify_agent(&expected, &agent).unwrap();
    for tools in [
        json!({"bash":false,"read":true}),
        json!({}),
        json!(null),
        json!({"read":"false"}),
    ] {
        agent["tools"] = tools;
        assert!(verify_agent(&expected, &agent).is_err());
    }
}

#[cfg(unix)]
#[test]
fn failed_debug_command_cannot_supply_a_result() {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "echo '{}'; exit 1"]);
    assert!(ShortLived::probe(command, Instant::now() + Duration::from_secs(30), None).is_err());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_launches_publish_complete_dependencies_and_repair_damage() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("reviewer-opencode");
        let dir = root.join("opencode");
        let launch_pair = || {
            let start = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                for _ in 0..2 {
                    scope.spawn(|| {
                        start.wait();
                        check_folder(&root, Instant::now() + Duration::from_secs(30)).unwrap();
                        assert!(dependencies_ready(&dir));
                        let package: Value =
                            serde_json::from_slice(&fs::read(dir.join("package.json")).unwrap())
                                .unwrap();
                        let lock: Value = serde_json::from_slice(
                            &fs::read(dir.join("package-lock.json")).unwrap(),
                        )
                        .unwrap();
                        assert_eq!(package["dependencies"]["@opencode-ai/plugin"], "*");
                        assert_eq!(
                            lock["packages"][""]["dependencies"],
                            package["dependencies"]
                        );
                    });
                }
            });
        };
        launch_pair();
        fs::write(dir.join("package-lock.json"), "{}").unwrap();
        launch_pair();
        fs::write(dir.join("package.json"), "truncated").unwrap();
        launch_pair();
        fs::write(dir.join("node_modules/partial"), "unfinished").unwrap();
        launch_pair();
        fs::remove_dir(dir.join("node_modules")).unwrap();
        launch_pair();
        fs::remove_dir_all(&dir).unwrap();
        launch_pair();
        fs::write(dir.join("opencode.json"), "{}").unwrap();
        assert!(check_folder(&root, Instant::now() + Duration::from_secs(30)).is_err());
        assert!(dir.join("opencode.json").exists());
    }

    #[test]
    fn only_provider_settings_cross_profiles() {
        let mut settings = json!({"permission":{"*":"deny"}});
        merge(
            &mut settings,
            provider_settings(json!({
                "permission":{"*":"allow"},"instructions":["elsewhere"],"mcp":{"x":{}},
                "agent":{"build":{"prompt":"other"}},"plugin":["other"],
                "provider":{"local":{"options":{"apiKey":"{env:KEY}"}}}
            }))
            .unwrap(),
        );
        let value = r#"a","other":"b"#;
        let expanded =
            expand_provider_vars(&settings, &HashMap::from([("KEY".into(), value.into())]))
                .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&expanded).unwrap(),
            json!({
                "permission":{"*":"deny"},"provider":{"local":{"options":{"apiKey":value}}}
            })
        );
    }
}
