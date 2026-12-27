//! Claude Code answers goal checks and permission reviews in print mode.
//! Goals use the first small model. Reviews use the pinned id and require
//! a single matching model in the result. A control-only initialization
//! lists resolved model ids without sending a question.
//!
//! The run keeps no session and is given no tool. Safe mode starts it with
//! the user's customizations off: CLAUDE.md, skills, plugins, hooks, MCP
//! servers, custom commands and agents; MCP servers are held to none
//! besides, and skills and commands are off. Only the user's own settings
//! are read, for how it signs in, never a project's; an administrator's
//! managed settings still apply, as they do to every run of it. The
//! judge's instructions replace Claude Code's own system prompt, and the
//! question goes on its input. Its answer is the result line's structured
//! output.

use serde_json::Value;

use crate::adapter::{prepare_process, process, CLAUDE_CONFIG_VAR};
use crate::claude_harness::CLAUDE_CODE_HARNESS;
use crate::env::find_on_path;
use crate::judge::{Ran, RunCtx, Runner};
use crate::short_lived::{Gone, Line, ShortLived};

/// Safe mode as Claude Code's environment has it.
const SAFE_MODE_VAR: &str = "CLAUDE_CODE_SAFE_MODE";

pub struct ClaudeCodeJudge;

pub static CLAUDE_CODE_JUDGE: ClaudeCodeJudge = ClaudeCodeJudge;

/// What `claude` is started with to judge on `model`, with `policy` as
/// its system prompt and answering in `schema`.
fn args<'a>(model: &'a str, policy: &'a str, schema: &'a str, stream: bool) -> Vec<&'a str> {
    vec![
        "-p",
        "--model",
        model,
        "--output-format",
        if stream { "stream-json" } else { "json" },
        "--no-session-persistence",
        "--strict-mcp-config",
        "--safe-mode",
        "--disable-slash-commands",
        "--setting-sources",
        "user",
        "--tools",
        "",
        "--system-prompt",
        policy,
        "--json-schema",
        schema,
    ]
}

/// A control request alone lists the account's models without starting a turn.
pub(crate) fn catalogue(
    ctx: &crate::models::ModelsCtx,
    cancel: &crate::short_lived::Cancel,
) -> Result<Vec<String>, String> {
    let binary = find_on_path(ctx.env, &CLAUDE_CODE_HARNESS.binary)
        .ok_or("Claude Code is not on the PATH")?;
    let mut command = process(&binary, ctx.env);
    command.args([
        "-p",
        "--verbose",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--safe-mode",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--setting-sources",
        "user",
        "--tools",
        "",
    ]);
    prepare_process(&mut command, ctx.project, ctx.env);
    command.env(SAFE_MODE_VAR, "1");
    if let Some(dir) = ctx.config_dir {
        command.env(CLAUDE_CONFIG_VAR, dir);
    }
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("Discovery cancelled.".into());
    }
    let mut run = ShortLived::start(
        command,
        std::time::Instant::now() + crate::limits::READ_WAIT,
        |_| None,
    )?
    .cancelled_by(Some(cancel.clone()));
    run.write(
        r#"{"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}"#,
    )?;
    while let Ok(Line::Whole(text)) = run.next() {
        if let Ok(line) = serde_json::from_str::<Value>(&text) {
            let response = &line["response"];
            if line["type"] == "control_response"
                && response["request_id"] == "models"
                && response["subtype"] == "success"
            {
                return Ok(model_ids(&response["response"]));
            }
        }
    }
    Err("Claude Code did not report its models".into())
}

fn model_ids(body: &Value) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    body["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            m["resolvedModel"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| m["value"].as_str())
        })
        .filter(|id| seen.insert(*id))
        .map(str::to_owned)
        .collect()
}

/// The structured answer in Claude Code's result line, or why there is
/// none.
pub(crate) fn answer_of(line: &Value) -> Option<Result<Value, String>> {
    if line["type"] != "result" {
        return None;
    }
    if line["is_error"] == true || line["subtype"] != "success" {
        let why = line["result"]
            .as_str()
            .filter(|why| !why.trim().is_empty())
            .unwrap_or("Claude Code could not answer");
        return Some(Err(why.to_string()));
    }
    Some(match &line["structured_output"] {
        Value::Null => Err("Claude Code answered in no shape".into()),
        answer => Ok(answer.clone()),
    })
}

/// A model family's name as said to the user: "haiku" as "Haiku".
fn family(model: &str) -> String {
    let mut chars = model.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn reviewed(line: &Value) -> Result<Ran, String> {
    if (line["is_error"] == true || line["type"] == "error")
        && crate::reviewer::quota(&line.to_string())
    {
        return Err(crate::reviewer::QUOTA.into());
    }
    let answer = answer_of(line)
        .ok_or("Claude Code returned extra output")?
        .map_err(|_| "Claude Code did not return a structured review")?;
    let mut ids = line["modelUsage"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
        .map(String::as_str)
        .chain(line["model"].as_str());
    let model = ids.next().ok_or("Claude Code did not identify its model")?;
    if ids.any(|id| id != model) {
        return Err("Claude Code reported conflicting models".into());
    }
    if !line["result"].is_null()
        && line["result"] != ""
        && line["result"]
            .as_str()
            .and_then(|s| crate::reviewer::text_reply(s).ok())
            .as_ref()
            != Some(&answer)
    {
        return Err("Claude Code returned extra output".into());
    }
    Ok(Ran {
        answer,
        model: model.into(),
        usage: line
            .get("usage")
            .or_else(|| line.get("modelUsage"))
            .cloned(),
    })
}

fn invocation(
    ctx: &RunCtx,
    model: &str,
    policy: &str,
    schema: &str,
    stream: bool,
) -> Result<std::process::Command, String> {
    let binary = find_on_path(ctx.vars, &CLAUDE_CODE_HARNESS.binary)
        .ok_or("Claude Code is not on the PATH")?;
    let mut command = process(&binary, ctx.vars);
    let mut options = args(model, policy, schema, stream);
    if stream {
        options.extend(["--verbose", "--input-format", "stream-json"]);
    }
    command.args(options);
    prepare_process(&mut command, ctx.folder, ctx.vars);
    command.env(SAFE_MODE_VAR, "1");
    if let Some(dir) = ctx.config_dir {
        command.env(CLAUDE_CONFIG_VAR, dir);
    }
    if ctx.exact {
        command
            .env(
                "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
                crate::reviewer::OUTPUT_TOKENS.to_string(),
            )
            .env("MAX_THINKING_TOKENS", "0");
    }
    Ok(command)
}

/// A print stream serves one question. Closing its input seals that turn
/// and lets us require exactly one result through EOF.
struct Waiting {
    run: ShortLived,
    _folder: tempfile::TempDir,
}

impl Waiting {
    fn start(
        ctx: &RunCtx,
        folder: tempfile::TempDir,
    ) -> Result<Box<dyn crate::judge::Waiting>, String> {
        let model = ctx.models.first().ok_or("missing Claude model")?;
        let command = invocation(
            ctx,
            model,
            crate::command_review::POLICY,
            &crate::command_review::schema().to_string(),
            true,
        )?;

        // Initialization lists every model. The verdict itself remains
        // subject to the much smaller review reply limit.
        let mut run = ShortLived::review(command, ctx.deadline, false, 512 * 1024)?
            .cancelled_by(ctx.cancel.clone());
        run.write_until(
            r#"{"type":"control_request","request_id":"ready","request":{"subtype":"initialize"}}"#
                .into(),
        )
        .map_err(|_| "Claude Code could not initialize")?;
        let Ok(Line::Whole(text)) = run.next() else {
            return Err("Claude Code did not initialize".into());
        };
        let line: Value = serde_json::from_str(&text).map_err(|_| "invalid initialization")?;
        if line["type"] != "control_response"
            || line["response"]["request_id"] != "ready"
            || line["response"]["subtype"] != "success"
        {
            return Err("Claude Code refused initialization".into());
        }
        Ok(Box::new(Self {
            run,
            _folder: folder,
        }))
    }
}

impl crate::judge::Waiting for Waiting {
    fn review(
        &mut self,
        request: &crate::reviewer::Request,
    ) -> Result<crate::reviewer::Response, String> {
        self.run
            .wait_until(request.deadline, request.cancel.clone());
        let message = serde_json::json!({"type":"user","message":{"role":"user","content":request.input.to_string()}});
        self.run
            .send_input(&format!("{message}\n"))
            .map_err(|_| "Claude Code did not take the question")?;
        let mut result = None;
        loop {
            match self.run.next() {
                Ok(Line::Whole(text)) if result.is_none() => {
                    let event: Value =
                        serde_json::from_str(&text).map_err(|_| "invalid Claude Code event")?;
                    match event["type"].as_str() {
                        Some("system" | "assistant" | "user") => (),
                        Some("rate_limit_event") => {
                            if matches!(
                                event["rate_limit_info"]["status"].as_str(),
                                Some("rejected" | "allowed_warning")
                            ) {
                                return Err(crate::reviewer::QUOTA.into());
                            }
                        }
                        Some("result") => {
                            result = Some(reviewed(&crate::reviewer::text_reply(&text)?)?)
                        }
                        _ => return Err("unexpected Claude Code event".into()),
                    }
                }
                Err(Gone::Ended) => {
                    let ran = result.ok_or("Claude Code ended without a review")?;
                    return Ok(crate::reviewer::Response {
                        model: ran.model,
                        answer: ran.answer,
                        usage: ran.usage,
                    });
                }
                Err(Gone::Late) => return Err("Claude Code did not answer in time".into()),
                _ => return Err("Claude Code returned extra output".into()),
            }
        }
    }
}

impl Runner for ClaudeCodeJudge {
    fn preparation(&self) -> Option<crate::judge::Preparation> {
        Some(crate::judge::Preparation {
            files: &["settings.json", ".credentials.json"],
            start: Waiting::start,
        })
    }

    /// Runs on the first small model the harness names: Claude Code takes
    /// a model family's name for the account's current model of it, which
    /// is said with its first letter in capitals.
    fn answer(
        &self,
        ctx: &RunCtx,
        policy: &str,
        prompt: &str,
        schema: &str,
    ) -> Result<Ran, String> {
        let model = ctx
            .models
            .first()
            .ok_or("Claude Code names no small model to judge on")?;
        let command = invocation(ctx, model, policy, schema, false)?;
        let mut run = if ctx.exact {
            ShortLived::review(command, ctx.deadline, false, crate::reviewer::REPLY_BYTES)?
                .cancelled_by(ctx.cancel.clone())
        } else {
            ShortLived::start(command, ctx.deadline, |_| None)?
        };
        match run.send_input(prompt) {
            Err(Gone::Late) => return Err("Claude Code did not take the question in time".into()),
            Err(Gone::Ended) | Ok(()) => {}
        }
        let mut reply = None;
        loop {
            match run.next() {
                Ok(Line::Whole(text)) => {
                    if ctx.exact {
                        if reply.is_some() {
                            return Err("Claude Code returned extra output".into());
                        }
                        reply = Some(reviewed(&crate::reviewer::text_reply(&text)?)?);
                        continue;
                    }
                    let Ok(line) = serde_json::from_str::<Value>(&text) else {
                        continue;
                    };
                    if let Some(answer) = answer_of(&line) {
                        return answer.map(|answer| Ran {
                            answer,
                            model: family(model),
                            usage: None,
                        });
                    }
                }
                Ok(Line::Long(_)) if ctx.exact => return Err("Claude Code output too long".into()),
                Ok(Line::Long(_)) => {}
                Err(Gone::Ended) if ctx.exact => {
                    return reply.ok_or_else(|| "Claude Code ended without a review".into())
                }
                Err(Gone::Late) => return Err("Claude Code did not answer in time".into()),
                Err(Gone::Ended) => return Err("Claude Code ended before it answered".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reviewer_reports_quota_without_echoing_provider_output() {
        let error =
            reviewed(&json!({"type":"result","is_error":true,"result":"Usage limit reached"}))
                .err()
                .unwrap();
        let why = crate::reviewer::AskUser::from(error);
        assert_eq!(why.failure, crate::reviewer::Failure::Limited);
        assert_eq!(why.reason, crate::reviewer::QUOTA);
    }

    #[test]
    fn reviewer_uses_the_resolved_id_and_checks_the_result() {
        assert_eq!(
            model_ids(
                &json!({"models":[{"value":"default","resolvedModel":"exact"},{"value":"opus","resolvedModel":"exact"},{"value":"custom"}]})
            ),
            ["exact", "custom"]
        );
        let mut line = json!({"type":"result","subtype":"success","structured_output":{"choice":"yes"},"modelUsage":{"exact":{}}});
        assert_eq!(reviewed(&line).unwrap().model, "exact");
        line["result"] = json!("extra");
        assert!(reviewed(&line).is_err());
        line["result"] = Value::Null;
        line["modelUsage"]["other"] = json!({});
        assert!(reviewed(&line).is_err());
        line["modelUsage"] = Value::Null;
        assert!(reviewed(&line).is_err());
    }

    #[test]
    fn the_answer_is_the_result_line_s_structured_output() {
        let line = json!({"type": "result", "subtype": "success", "is_error": false,
            "result": "{}", "structured_output": {"verdict": "met", "reason": "done"}});
        assert_eq!(
            answer_of(&line),
            Some(Ok(json!({"verdict": "met", "reason": "done"})))
        );
        assert_eq!(answer_of(&json!({"type": "system"})), None);
        let failed = json!({"type": "result", "subtype": "error_during_execution",
            "is_error": true, "result": "Not logged in"});
        assert_eq!(answer_of(&failed), Some(Err("Not logged in".into())));
        let shapeless = json!({"type": "result", "subtype": "success", "is_error": false,
            "result": "met"});
        assert!(matches!(answer_of(&shapeless), Some(Err(_))));
    }

    #[test]
    fn it_runs_on_the_model_given_with_no_tools_the_policy_and_the_schema() {
        let args = args("haiku", "the policy", "{}", false);
        assert!(args.windows(2).any(|pair| pair == ["--model", "haiku"]));
        assert!(args.windows(2).any(|pair| pair == ["--tools", ""]));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--system-prompt", "the policy"]));
        assert!(args.windows(2).any(|pair| pair == ["--json-schema", "{}"]));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--setting-sources", "user"]));
        for flag in [
            "--no-session-persistence",
            "--strict-mcp-config",
            "--safe-mode",
            "--disable-slash-commands",
        ] {
            assert!(args.contains(&flag), "{flag}");
        }
        assert!(!args.contains(&"--mcp-config"));
        assert_eq!(CLAUDE_CODE_HARNESS.judge_models[0], "haiku");
    }

    /// A stand-in `claude` running `body`, on a PATH of its own.
    #[cfg(unix)]
    fn stand_in(
        dir: &crate::scratch::Scratch,
        body: &str,
    ) -> std::collections::HashMap<String, String> {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = bin.join("claude");
        std::fs::write(&script, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::collections::HashMap::from([(
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", bin.display()),
        )])
    }

    #[cfg(unix)]
    fn ctx<'a>(
        vars: &'a std::collections::HashMap<String, String>,
        folder: &'a std::path::Path,
        wait: std::time::Duration,
    ) -> RunCtx<'a> {
        RunCtx {
            exact: false,
            cancel: None,
            vars,
            home: folder,
            config_dir: None,
            folder,
            deadline: std::time::Instant::now() + wait,
            models: &CLAUDE_CODE_HARNESS.judge_models,
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_prepared_judge_rejects_an_extra_result_even_without_a_final_newline() {
        let dir = crate::scratch::Scratch::new("review-extra");
        let vars = stand_in(
            &dir,
            r#"set -eu
read -r init
echo '{"type":"control_response","response":{"request_id":"ready","subtype":"success"}}'
read -r question
result='{"type":"result","subtype":"success","structured_output":{"verdict":"allow","reason":"Fine."},"modelUsage":{"haiku":{}}}'
echo "$result"
printf %s "$result"
"#,
        );
        let run = RunCtx {
            exact: true,
            ..ctx(&vars, dir.path(), std::time::Duration::from_secs(30))
        };
        let prep = CLAUDE_CODE_JUDGE.preparation().unwrap();
        let mut judge = (prep.start)(&run, tempfile::tempdir().unwrap()).unwrap();
        let err = judge
            .review(&crate::reviewer::Request {
                policy: crate::command_review::POLICY,
                schema: &crate::command_review::schema(),
                input: &json!({}),
                deadline: run.deadline,
                cancel: None,
            })
            .unwrap_err();
        assert_eq!(err, "Claude Code returned extra output");
    }

    #[cfg(unix)]
    #[test]
    fn exact_claude_run_uses_the_pin_and_returns_structured_usage() {
        let dir = crate::scratch::Scratch::new("claude-review");
        let vars = stand_in(
            &dir,
            r#"set -eu
[ "$CLAUDE_CODE_SAFE_MODE" = 1 ]
[ "$(cat)" = '{}' ]
[ "$2" = "--model" ]
[ "$3" = "claude-opus-5-5" ]
echo '{"type":"result","subtype":"success","structured_output":{"choice":"yes"},"modelUsage":{"claude-opus-5-5":{}},"usage":{"output_tokens":5}}'
"#,
        );
        let run = RunCtx {
            exact: true,
            models: &[std::borrow::Cow::Borrowed("claude-opus-5-5")],
            ..ctx(&vars, dir.path(), std::time::Duration::from_secs(30))
        };
        let ran = CLAUDE_CODE_JUDGE
            .answer(&run, "policy", "{}", "{}")
            .unwrap();
        assert_eq!(ran.model, "claude-opus-5-5");
        assert_eq!(ran.answer, json!({"choice":"yes"}));
        assert_eq!(ran.usage, Some(json!({"output_tokens":5})));
    }

    /// A stand-in `claude` that prints a result line answers through the
    /// real run, given the policy as its system prompt and the question
    /// on its input alone.
    #[cfg(unix)]
    #[test]
    fn a_stand_in_claude_answers_through_the_run() {
        let dir = crate::scratch::Scratch::new("claude-judge");
        let seen = dir.path().join("seen");
        let vars = stand_in(
            &dir,
            &format!(
                "while [ \"$1\" != \"--system-prompt\" ]; do shift; done\nprintf '%s' \"$2\" > '{0}.policy'\ncat > '{0}.input'\necho '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"structured_output\":{{\"verdict\":\"not_met\",\"reason\":\"tests fail\"}}}}'\n",
                seen.display()
            ),
        );
        let answer = CLAUDE_CODE_JUDGE
            .answer(
                &ctx(&vars, dir.path(), std::time::Duration::from_secs(20)),
                "the policy",
                "is it met?",
                crate::judge::SCHEMA,
            )
            .unwrap();
        assert_eq!(
            answer,
            Ran {
                usage: None,
                answer: json!({"verdict": "not_met", "reason": "tests fail"}),
                model: "Haiku".into(),
            }
        );
        let read =
            |end: &str| std::fs::read_to_string(format!("{}.{end}", seen.display())).unwrap();
        assert_eq!(read("policy"), "the policy");
        assert_eq!(read("input"), "is it met?");
    }

    /// A `claude` that never reads its input cannot hold the judge past
    /// its deadline with a question bigger than a pipe holds, and what it
    /// started is ended after.
    #[cfg(unix)]
    #[test]
    fn a_stand_in_that_never_reads_its_input_is_given_up_on_and_ended() {
        let dir = crate::scratch::Scratch::new("claude-judge-stuck");
        // A sleep no other process runs, so what is left of it is found
        // by its arguments, whether or not the stand-in started it before
        // the deadline.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let sleep = format!("sleep 60.{nanos:09}");
        let vars = stand_in(&dir, &format!("{sleep} &\nwait\n"));
        // Characters of three bytes, past any pipe's buffer.
        let prompt = "€".repeat(200_000);
        let started = std::time::Instant::now();
        let answer = CLAUDE_CODE_JUDGE.answer(
            &ctx(&vars, dir.path(), std::time::Duration::from_millis(800)),
            "the policy",
            &prompt,
            crate::judge::SCHEMA,
        );
        assert_eq!(
            answer,
            Err("Claude Code did not take the question in time".into())
        );
        // Far short of the sleep, which a write held past the deadline
        // would wait out.
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
        let running = |pattern: &str| {
            std::process::Command::new("pgrep")
                .args(["-f", pattern])
                .output()
                .is_ok_and(|out| !out.stdout.is_empty())
        };
        let left = || running(&sleep) || running(&dir.path().to_string_lossy());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while left() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(!running(&sleep), "the stand-in's sleep still runs");
        assert!(
            !running(&dir.path().to_string_lossy()),
            "the stand-in still runs"
        );
    }
}
