//! Claude Code as Chord's judge: one print-mode run on Haiku, answering
//! in the judge's JSON shape.
//!
//! The run keeps no session, starts no MCP server and loads none of the
//! user's hooks, plugins or a project's settings, and it is given no tool,
//! so it only reads the question on its input and answers. Its answer is
//! the result line's structured output.

use serde_json::Value;

use crate::adapter::{prepare_process, process, CLAUDE_CONFIG_VAR};
use crate::claude_harness::CLAUDE_CODE_HARNESS;
use crate::env::find_on_path;
use crate::judge::{RunCtx, Runner};
use crate::short_lived::{Gone, Line, ShortLived};

/// Claude Code's smallest model, by the name it takes for it.
const MODEL: &str = "haiku";

/// Safe mode as Claude Code's environment has it.
const SAFE_MODE_VAR: &str = "CLAUDE_CODE_SAFE_MODE";

pub struct ClaudeCodeJudge;

pub static CLAUDE_CODE_JUDGE: ClaudeCodeJudge = ClaudeCodeJudge;

/// What `claude` is started with to judge, before the schema.
fn args(schema: &str) -> Vec<&str> {
    vec![
        "-p",
        "--model",
        MODEL,
        "--output-format",
        "json",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--safe-mode",
        "--setting-sources",
        "user",
        "--tools",
        "",
        "--json-schema",
        schema,
    ]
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

impl Runner for ClaudeCodeJudge {
    fn model(&self) -> &str {
        MODEL
    }

    fn answer(&self, ctx: &RunCtx, prompt: &str, schema: &str) -> Result<Value, String> {
        let binary = find_on_path(ctx.vars, &CLAUDE_CODE_HARNESS.binary)
            .ok_or("Claude Code is not on the PATH")?;
        let mut command = process(&binary, ctx.vars);
        command.args(args(schema));
        prepare_process(&mut command, ctx.folder, ctx.vars);
        command.env(SAFE_MODE_VAR, "1");
        if let Some(dir) = ctx.config_dir {
            command.env(CLAUDE_CONFIG_VAR, dir);
        }
        let mut run = ShortLived::start(command, ctx.deadline, |_| None)?;
        run.write(prompt)?;
        run.close_input();
        loop {
            match run.next() {
                Ok(Line::Whole(text)) => {
                    let Ok(line) = serde_json::from_str::<Value>(&text) else {
                        continue;
                    };
                    if let Some(answer) = answer_of(&line) {
                        return answer;
                    }
                }
                Ok(Line::Long(_)) => {}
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
    fn it_runs_on_haiku_with_no_tools_and_the_schema() {
        let args = args("{}");
        assert!(args.windows(2).any(|pair| pair == ["--model", "haiku"]));
        assert!(args.windows(2).any(|pair| pair == ["--tools", ""]));
        assert!(args.windows(2).any(|pair| pair == ["--json-schema", "{}"]));
        assert!(args.contains(&"--no-session-persistence"));
    }

    /// A stand-in `claude` that prints a result line answers through the
    /// real run.
    #[cfg(unix)]
    #[test]
    fn a_stand_in_claude_answers_through_the_run() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::scratch::Scratch::new("claude-judge");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = bin.join("claude");
        std::fs::write(
            &script,
            "#!/bin/sh\ncat > /dev/null\necho '{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"structured_output\":{\"verdict\":\"not_met\",\"reason\":\"tests fail\"}}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let vars = std::collections::HashMap::from([(
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", bin.display()),
        )]);
        let answer = CLAUDE_CODE_JUDGE
            .answer(
                &RunCtx {
                    vars: &vars,
                    config_dir: None,
                    folder: dir.path(),
                    deadline: std::time::Instant::now() + std::time::Duration::from_secs(20),
                },
                "is it met?",
                crate::judge::SCHEMA,
            )
            .unwrap();
        assert_eq!(
            answer,
            json!({"verdict": "not_met", "reason": "tests fail"})
        );
    }
}
