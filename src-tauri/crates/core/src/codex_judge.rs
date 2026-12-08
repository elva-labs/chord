//! Codex as Chord's judge: one `codex exec` on a small model of Codex's,
//! answering in the judge's JSON shape.
//!
//! The run keeps no session and is held to the question alone. It reads
//! none of the account's configuration, so none of its MCP servers,
//! profiles, providers or hooks, and none of its rules; its sign-in is
//! used. Codex's catalog entry for a model decides which tools the model
//! is given, so the run is given a catalog of its own: the account's entry
//! for the model with the judge's instructions as its base instructions,
//! and with no shell, no code mode, no patches, no web search, no agents
//! of its own and no experimental tools. Every feature that would run
//! something or reach out is turned off besides, no MCP server is named,
//! and the sandbox reads only and asks for nothing, as a guard behind all
//! that. What Codex still gives the model is a way to ask the user, which
//! a run of `codex exec` refuses at once, and, as instructions, the
//! account's own AGENTS.md and the names of its skills, which it has no
//! tool to read. The question goes on its input. The shape it answers in,
//! its catalog and its last message, which is the answer, are files of
//! the run's own beside each other, removed once it ended.
//!
//! The model is the first of the small models Codex's description names
//! for the judge that the account's catalog has. The catalog is read once
//! through `codex debug models` and kept for a while, so that a turn's end
//! starts no read of its own each time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::adapter::{prepare_process, process, CODEX_HOME_VAR};
use crate::codex_harness::CODEX_HARNESS;
use crate::env::find_on_path;
use crate::judge::{RunCtx, Runner};
use crate::short_lived::{Gone, Line, ShortLived};

/// How long an account's catalog is kept before it is read again.
const CATALOG_KEEP: Duration = Duration::from_secs(60 * 60);

/// Codex's features that give the model a tool or run something of the
/// user's, each turned off for the judge.
const FEATURES_OFF: &[&str] = &[
    "shell_tool",
    "unified_exec",
    "shell_snapshot",
    "code_mode",
    "code_mode_host",
    "plugins",
    "apps",
    "hooks",
    "browser_use",
    "browser_use_external",
    "in_app_browser",
    "computer_use",
    "image_generation",
    "view_image",
    "multi_agent",
    "multi_agent_v2",
    "memories",
    "goals",
    "sleep_tool",
    "tool_suggest",
    "skill_mcp_dependency_install",
    "default_mode_request_user_input",
];

/// The entries of an account's catalog, as Codex keeps them.
type Catalog = fn(&RunCtx) -> Result<Vec<Value>, String>;

pub struct CodexJudge {
    catalog: Catalog,
}

pub static CODEX_JUDGE: CodexJudge = CodexJudge {
    catalog: catalog_kept,
};

/// Each account's catalog, by its directory, as last read.
type Kept = HashMap<Option<PathBuf>, (Instant, Vec<Value>)>;
static CATALOGS: Mutex<Option<Kept>> = Mutex::new(None);

/// The catalog of the account of `ctx`, as read within the last
/// [`CATALOG_KEEP`].
fn catalog_kept(ctx: &RunCtx) -> Result<Vec<Value>, String> {
    let key = ctx.config_dir.map(Path::to_path_buf);
    if let Some((at, models)) = CATALOGS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(HashMap::new)
        .get(&key)
    {
        if at.elapsed() < CATALOG_KEEP {
            return Ok(models.clone());
        }
    }
    let models = catalog_read(ctx)?;
    CATALOGS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(key, (Instant::now(), models.clone()));
    Ok(models)
}

/// The account's catalog, from `codex debug models` under its home.
fn catalog_read(ctx: &RunCtx) -> Result<Vec<Value>, String> {
    let binary = find_on_path(ctx.vars, &CODEX_HARNESS.binary).ok_or("Codex is not on the PATH")?;
    let mut command = process(&binary, ctx.vars);
    command.args(["debug", "models"]);
    prepare_process(&mut command, ctx.folder, ctx.vars);
    if let Some(dir) = ctx.config_dir {
        command.env(CODEX_HOME_VAR, dir);
    }
    let mut run = ShortLived::start(command, ctx.deadline, |_| None)?;
    run.close_input();
    loop {
        match run.next() {
            Ok(Line::Whole(text)) => {
                if let Ok(Value::Array(models)) =
                    serde_json::from_str::<Value>(&text).map(|value| value["models"].clone())
                {
                    return Ok(models);
                }
            }
            Ok(Line::Long(_)) => return Err("its catalog was too long to read".into()),
            Err(Gone::Late) => return Err("its catalog was not read in time".into()),
            Err(Gone::Ended) => return Err("it said no catalog".into()),
        }
    }
}

/// The entry of the first of `small`, most preferred first, that
/// `catalog` has.
fn pick<'a>(
    small: &[std::borrow::Cow<'static, str>],
    catalog: &'a [Value],
) -> Result<&'a Value, String> {
    small
        .iter()
        .find_map(|model| {
            catalog
                .iter()
                .find(|entry| entry["slug"].as_str() == Some(model.as_ref()))
        })
        .ok_or_else(|| {
            let names: Vec<&str> = small.iter().map(|model| model.as_ref()).collect();
            format!(
                "Codex offers this account none of the small models Chord judges on ({})",
                names.join(", ")
            )
        })
}

/// The catalog the judge runs on: `entry` alone, with `policy` as its
/// base instructions and none of the tools an entry can give.
fn judge_catalog(entry: &Value, policy: &str) -> Value {
    let mut entry = entry.clone();
    if let Some(fields) = entry.as_object_mut() {
        for field in [
            "tool_mode",
            "multi_agent_version",
            "apply_patch_tool_type",
            "web_search_tool_type",
            "model_messages",
        ] {
            fields.remove(field);
        }
        for (field, value) in [
            ("base_instructions", json!(policy)),
            ("shell_type", json!("disabled")),
            ("experimental_supported_tools", json!([])),
            ("supports_search_tool", json!(false)),
            ("node_repl_disabled", json!(true)),
            ("include_skills_usage_instructions", json!(false)),
            ("include_plugin_usage_instructions", json!(false)),
            ("include_apps_usage_instructions", json!(false)),
        ] {
            fields.insert(field.to_string(), value);
        }
    }
    json!({ "models": [entry] })
}

/// A TOML string of `text`: JSON's string escapes are TOML's.
fn toml_string(text: &str) -> String {
    Value::String(text.to_string()).to_string()
}

/// What `codex` is started with to judge on `model` from the catalog in
/// the file `catalog`, given the schema's file and the file its last
/// message goes to.
fn args(model: &str, catalog: &str, schema: &str, answer: &str) -> Vec<String> {
    let mut args: Vec<String> = [
        "exec",
        "--ephemeral",
        "--skip-git-repo-check",
        "--ignore-user-config",
        "--ignore-rules",
        "--sandbox",
        "read-only",
        "--color",
        "never",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let settings = [
        format!("model_catalog_json={}", toml_string(catalog)),
        "approval_policy=\"never\"".to_string(),
        "web_search=\"disabled\"".to_string(),
        "mcp_servers={}".to_string(),
        "include_apply_patch_tool=false".to_string(),
        "project_doc_max_bytes=0".to_string(),
        "model_reasoning_effort=\"low\"".to_string(),
    ];
    for setting in settings.into_iter().chain(
        FEATURES_OFF
            .iter()
            .map(|feature| format!("features.{feature}=false")),
    ) {
        args.push("-c".into());
        args.push(setting);
    }
    args.extend(
        [
            "--model",
            model,
            "--output-schema",
            schema,
            "--output-last-message",
            answer,
            "-",
        ]
        .map(str::to_string),
    );
    args
}

/// The run's own files, removed when it is dropped.
struct Files(PathBuf);

impl Files {
    fn new(folder: &Path) -> Result<Self, String> {
        let dir = folder.join(format!("judge-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Self(dir))
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The answer in Codex's last message, which is the JSON it was held to
/// and nothing around it.
pub(crate) fn answer_of(message: &str) -> Result<Value, String> {
    serde_json::from_str(message.trim()).map_err(|_| "Codex answered in no shape".to_string())
}

impl Runner for CodexJudge {
    fn answer(
        &self,
        ctx: &RunCtx,
        policy: &str,
        prompt: &str,
        schema: &str,
    ) -> Result<Value, String> {
        let binary =
            find_on_path(ctx.vars, &CODEX_HARNESS.binary).ok_or("Codex is not on the PATH")?;
        let catalog = (self.catalog)(ctx)
            .map_err(|error| format!("Codex's models could not be read: {error}"))?;
        let entry = pick(ctx.models, &catalog)?;
        let model = entry["slug"].as_str().unwrap_or_default().to_string();
        let files = Files::new(ctx.folder)?;
        let (schema_file, catalog_file, answer_file) = (
            files.0.join("schema.json"),
            files.0.join("catalog.json"),
            files.0.join("answer.json"),
        );
        std::fs::write(&schema_file, schema).map_err(|e| e.to_string())?;
        std::fs::write(&catalog_file, judge_catalog(entry, policy).to_string())
            .map_err(|e| e.to_string())?;
        let mut command = process(&binary, ctx.vars);
        command.args(args(
            &model,
            &catalog_file.to_string_lossy(),
            &schema_file.to_string_lossy(),
            &answer_file.to_string_lossy(),
        ));
        prepare_process(&mut command, ctx.folder, ctx.vars);
        if let Some(dir) = ctx.config_dir {
            command.env(CODEX_HOME_VAR, dir);
        }
        let mut run = ShortLived::start_with_errors(command, ctx.deadline)?;
        if run.send_input(prompt) == Err(Gone::Late) {
            return Err("Codex did not take the question in time".into());
        }
        let mut said = None;
        loop {
            match run.next() {
                Ok(Line::Whole(text)) => said = Some(text),
                Ok(Line::Long(_)) => {}
                Err(Gone::Late) => return Err("Codex did not answer in time".into()),
                Err(Gone::Ended) => break,
            }
        }
        match std::fs::read_to_string(&answer_file) {
            Ok(message) if !message.trim().is_empty() => answer_of(&message),
            _ => Err(said.unwrap_or_else(|| "Codex ended before it answered".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    #[test]
    fn the_answer_is_the_last_message_as_json_and_nothing_else() {
        assert_eq!(
            answer_of(" {\"verdict\":\"met\",\"reason\":\"done\"}\n"),
            Ok(json!({"verdict": "met", "reason": "done"}))
        );
        for wrong in [
            "It is met.",
            "```json\n{\"verdict\":\"met\",\"reason\":\"done\"}\n```",
            "{\"verdict\":\"met\",\"reason\":\"done\"} and more",
            "{\"verdict\":\"met\",\"reason\":\"done\"}{\"verdict\":\"not_met\",\"reason\":\"x\"}",
        ] {
            assert!(answer_of(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn it_runs_with_no_config_rules_tools_or_servers_of_the_account() {
        let args = args("small", "c.json", "s.json", "a.json");
        let pair = |a: &str, b: &str| args.windows(2).any(|pair| pair == [a, b]);
        assert!(pair("--model", "small"));
        assert!(pair("--sandbox", "read-only"));
        assert!(pair("--output-schema", "s.json"));
        assert!(pair("--output-last-message", "a.json"));
        assert!(pair("-c", "model_catalog_json=\"c.json\""));
        for flag in ["--ephemeral", "--ignore-user-config", "--ignore-rules"] {
            assert!(args.iter().any(|arg| arg == flag), "{flag}");
        }
        for setting in [
            "approval_policy=\"never\"",
            "web_search=\"disabled\"",
            "mcp_servers={}",
            "features.shell_tool=false",
            "features.unified_exec=false",
            "features.code_mode=false",
            "features.hooks=false",
            "features.plugins=false",
            "features.apps=false",
            "features.computer_use=false",
            "features.browser_use=false",
            "features.multi_agent_v2=false",
        ] {
            assert!(pair("-c", setting), "{setting}");
        }
        assert!(!args.iter().any(|arg| arg.starts_with("--dangerously")));
        assert_eq!(args.last().map(String::as_str), Some("-"));
    }

    /// The account's entry decides the tools; the judge's has none of
    /// them, and the policy as its base instructions.
    #[test]
    fn the_judge_s_catalog_entry_gives_no_tool() {
        let entry = json!({"slug": "mini", "display_name": "Mini", "tool_mode": "code_mode_only",
            "multi_agent_version": "v2", "shell_type": "unified_exec", "apply_patch_tool_type": "freeform",
            "web_search_tool_type": "text_and_image", "experimental_supported_tools": ["clock"],
            "supports_search_tool": true, "node_repl_disabled": false, "base_instructions": "You are Codex",
            "model_messages": {"x": 1}, "context_window": 1000});
        let catalog = judge_catalog(&entry, "the policy");
        let judged = &catalog["models"][0];
        assert_eq!(catalog["models"].as_array().unwrap().len(), 1);
        assert_eq!(judged["slug"], "mini");
        assert_eq!(judged["context_window"], 1000);
        assert_eq!(judged["base_instructions"], "the policy");
        assert_eq!(judged["shell_type"], "disabled");
        assert_eq!(judged["experimental_supported_tools"], json!([]));
        assert_eq!(judged["supports_search_tool"], false);
        assert_eq!(judged["node_repl_disabled"], true);
        for gone in [
            "tool_mode",
            "multi_agent_version",
            "apply_patch_tool_type",
            "web_search_tool_type",
            "model_messages",
        ] {
            assert!(judged.get(gone).is_none(), "{gone}");
        }
    }

    #[test]
    fn a_path_is_one_toml_string_whatever_it_holds() {
        assert_eq!(
            toml_string("a \"quoted\"\nline\\ more"),
            r#""a \"quoted\"\nline\\ more""#
        );
    }

    #[test]
    fn the_model_is_the_first_small_one_the_account_has() {
        let small = [Cow::Borrowed("mini-2"), Cow::Borrowed("mini-1")];
        let picked = |models: &[&str]| {
            let catalog: Vec<Value> = models.iter().map(|m| json!({ "slug": m })).collect();
            pick(&small, &catalog).map(|entry| entry["slug"].clone())
        };
        assert_eq!(picked(&["big", "mini-1", "mini-2"]), Ok(json!("mini-2")));
        // An account without the preferred model judges on the next.
        assert_eq!(picked(&["big", "mini-1"]), Ok(json!("mini-1")));
        // One offered none of them is told so, and no bigger model is taken.
        assert_eq!(
            picked(&["big", "bigger"]),
            Err(
                "Codex offers this account none of the small models Chord judges on (mini-2, mini-1)"
                    .into()
            )
        );
        assert!(!CODEX_HARNESS.judge_models.is_empty());
    }

    /// A stand-in `codex` that writes its last message answers through the
    /// real run on the small model the account has, from a catalog with
    /// the policy and no tools, and the run's files are gone after.
    #[cfg(unix)]
    #[test]
    fn a_stand_in_codex_answers_through_the_run() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::scratch::Scratch::new("codex-judge");
        let bin = dir.path().join("bin");
        let folder = dir.path().join("folder");
        let seen = dir.path().join("seen");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let script = bin.join("codex");
        // The catalog, the model and the last message's file follow their
        // flags.
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\ncat > '{0}.input'\nfor a in \"$@\"; do case \"$a\" in model_catalog_json=*) f=${{a#model_catalog_json=\\\"}}; cp \"${{f%\\\"}}\" '{0}.catalog';; esac; done\nwhile [ \"$1\" != \"--model\" ]; do shift; done\necho \"$2\" > '{0}.model'\nwhile [ \"$1\" != \"--output-last-message\" ]; do shift; done\necho '{{\"verdict\":\"impossible\",\"reason\":\"needs a key\"}}' > \"$2\"\n",
                seen.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let vars = HashMap::from([(
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", bin.display()),
        )]);
        let judge = CodexJudge {
            catalog: |_| {
                Ok(vec![
                    json!({"slug": "big"}),
                    json!({"slug": "mini-1", "tool_mode": "code_mode_only"}),
                ])
            },
        };
        let answer = judge
            .answer(
                &RunCtx {
                    vars: &vars,
                    config_dir: None,
                    folder: &folder,
                    deadline: Instant::now() + Duration::from_secs(20),
                    models: &[Cow::Borrowed("mini-2"), Cow::Borrowed("mini-1")],
                },
                "the policy",
                "is it met?",
                crate::judge::SCHEMA,
            )
            .unwrap();
        assert_eq!(
            answer,
            json!({"verdict": "impossible", "reason": "needs a key"})
        );
        let read =
            |end: &str| std::fs::read_to_string(format!("{}.{end}", seen.display())).unwrap();
        assert_eq!(read("model").trim(), "mini-1");
        assert_eq!(read("input"), "is it met?");
        let catalog: Value = serde_json::from_str(&read("catalog")).unwrap();
        assert_eq!(catalog["models"][0]["base_instructions"], "the policy");
        assert!(catalog["models"][0].get("tool_mode").is_none());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }
}
