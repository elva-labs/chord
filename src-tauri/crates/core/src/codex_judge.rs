//! Codex as Chord's judge: one `codex exec` on its small model, answering
//! in the judge's JSON shape.
//!
//! The run keeps no session, may only read, and loads no plugin. The
//! question goes on its input; the shape it answers in and its last
//! message, which is the answer, are files of the run's own beside each
//! other, removed once it ended.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::adapter::{prepare_process, process, CODEX_HOME_VAR};
use crate::codex_harness::CODEX_HARNESS;
use crate::env::find_on_path;
use crate::judge::{RunCtx, Runner};
use crate::short_lived::{Gone, Line, ShortLived};

/// Codex's small model for easier tasks.
const MODEL: &str = "gpt-6-luna";

pub struct CodexJudge;

pub static CODEX_JUDGE: CodexJudge = CodexJudge;

/// What `codex` is started with to judge, given the schema's file and
/// the file its last message goes to.
fn args<'a>(schema: &'a str, answer: &'a str) -> Vec<&'a str> {
    vec![
        "exec",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--color",
        "never",
        "-c",
        "features.plugins=false",
        "--model",
        MODEL,
        "--output-schema",
        schema,
        "--output-last-message",
        answer,
        "-",
    ]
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

/// The answer in Codex's last message, which is the JSON it was held to.
pub(crate) fn answer_of(message: &str) -> Result<Value, String> {
    serde_json::from_str(message.trim()).map_err(|_| "Codex answered in no shape".to_string())
}

impl Runner for CodexJudge {
    fn model(&self) -> &str {
        MODEL
    }

    fn answer(&self, ctx: &RunCtx, prompt: &str, schema: &str) -> Result<Value, String> {
        let binary =
            find_on_path(ctx.vars, &CODEX_HARNESS.binary).ok_or("Codex is not on the PATH")?;
        let files = Files::new(ctx.folder)?;
        let (schema_file, answer_file) = (files.0.join("schema.json"), files.0.join("answer.json"));
        std::fs::write(&schema_file, schema).map_err(|e| e.to_string())?;
        let mut command = process(&binary, ctx.vars);
        let (schema_arg, answer_arg) = (
            schema_file.to_string_lossy().into_owned(),
            answer_file.to_string_lossy().into_owned(),
        );
        command.args(args(&schema_arg, &answer_arg));
        prepare_process(&mut command, ctx.folder, ctx.vars);
        if let Some(dir) = ctx.config_dir {
            command.env(CODEX_HOME_VAR, dir);
        }
        let mut run = ShortLived::start_with_errors(command, ctx.deadline)?;
        run.write(prompt)?;
        run.close_input();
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
    use serde_json::json;

    #[test]
    fn the_answer_is_the_last_message_as_json() {
        assert_eq!(
            answer_of(" {\"verdict\":\"met\",\"reason\":\"done\"}\n"),
            Ok(json!({"verdict": "met", "reason": "done"}))
        );
        assert!(answer_of("It is met.").is_err());
    }

    #[test]
    fn it_runs_ephemeral_and_read_only_on_the_small_model() {
        let args = args("s.json", "a.json");
        assert!(args.windows(2).any(|pair| pair == ["--model", MODEL]));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--sandbox", "read-only"]));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--output-schema", "s.json"]));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--output-last-message", "a.json"]));
        assert!(args.contains(&"--ephemeral"));
    }

    /// A stand-in `codex` that writes its last message answers through the
    /// real run, and the run's files are gone after.
    #[cfg(unix)]
    #[test]
    fn a_stand_in_codex_answers_through_the_run() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::scratch::Scratch::new("codex-judge");
        let bin = dir.path().join("bin");
        let folder = dir.path().join("folder");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let script = bin.join("codex");
        // The last message's file follows --output-last-message.
        std::fs::write(
            &script,
            "#!/bin/sh\ncat > /dev/null\nwhile [ \"$1\" != \"--output-last-message\" ]; do shift; done\necho '{\"verdict\":\"impossible\",\"reason\":\"needs a key\"}' > \"$2\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let vars = std::collections::HashMap::from([(
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", bin.display()),
        )]);
        let answer = CODEX_JUDGE
            .answer(
                &RunCtx {
                    vars: &vars,
                    config_dir: None,
                    folder: &folder,
                    deadline: std::time::Instant::now() + std::time::Duration::from_secs(20),
                },
                "is it met?",
                crate::judge::SCHEMA,
            )
            .unwrap();
        assert_eq!(
            answer,
            json!({"verdict": "impossible", "reason": "needs a key"})
        );
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }
}
