//! OpenCode 1.19.6 merges instructions, plugins and MCP entries across
//! config sources. Only provider settings cross into the scratch profile.
use crate::adapter::{self, Harness};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn read(path: &Path) -> Result<Option<Value>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "isolated OpenCode requires JSON configuration".into()),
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

fn managed(vars: &HashMap<String, String>) -> bool {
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
    h: &dyn Harness,
    home: &Path,
    env: &HashMap<String, String>,
    account: Option<&Path>,
    scratch: &Path,
    cwd: &Path,
    review: Option<(&str, std::time::Instant)>,
) -> Result<Command, String> {
    let unavailable = "no isolated ACP launch for this harness; use a reviewer bridge";
    let manifest = h.reviewer_manifest().ok_or(unavailable)?;
    let acp = manifest
        .conversation
        .as_ref()
        .filter(|a| manifest.binary == "opencode" && a.args == ["acp"])
        .ok_or(unavailable)?;
    let mut timeout = std::time::Duration::from_secs(5);
    if let Some((_, deadline)) = review {
        timeout = timeout.min(deadline.saturating_duration_since(std::time::Instant::now()));
        if timeout.is_zero() {
            return Err("review timed out".into());
        }
    }
    let binary = crate::manifest::locate_with_timeout(
        env,
        &manifest.binary,
        manifest.identity().as_ref(),
        timeout,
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
    if managed(&vars) {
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
    for path in files {
        if !path.is_absolute() {
            return Err("relative OpenCode configuration path".into());
        }
        if let Some(data) = read(&path)? {
            merge(&mut config, provider_settings(data)?);
        }
    }
    if let Some(content) = vars.get("OPENCODE_CONFIG_CONTENT") {
        merge(
            &mut config,
            provider_settings(
                serde_json::from_str(content).map_err(|_| "invalid inline OpenCode config")?,
            )?,
        );
    }
    // OpenCode expands variables before parsing JSON. Escape provider
    // variables here so their contents cannot add unrelated config keys.
    let config = expand_provider_vars(&config, &vars)?;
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
    let mut cmd = adapter::process(&binary, &vars);
    adapter::prepare_process(&mut cmd, cwd, &vars);
    cmd.args(&acp.args);
    for key in [
        "HOME",
        "USERPROFILE",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
    ] {
        cmd.env(key, scratch.join(key));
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
    cmd.env("OPENCODE_CONFIG_CONTENT", config)
        .env("OPENCODE_AUTH_CONTENT", auth.to_string());
    Ok(cmd)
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
    if expanded.contains("{file:") || expanded.contains("{env:") {
        return Err("unresolved OpenCode provider references prevent isolation".into());
    }
    Ok(expanded.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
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
