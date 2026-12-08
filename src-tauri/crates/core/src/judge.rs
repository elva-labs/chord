//! Chord's judge: whether a session's goal is met, asked of a small model
//! after a turn ends.
//!
//! No key is kept for it. The judge is a harness the user is signed in to,
//! started once for the question on its smallest model and ended: the
//! first harness, in the order they are offered, whose adapter has a
//! [`Runner`], whose binary is on the PATH and which is signed in under the
//! account the session runs under. A harness's runner is its own, so what
//! a harness is started with stays in its own modules.
//!
//! The judge is given the goal's objective, the turn's final text, how the
//! files stand against the last commit and, where the turn ran one, the
//! last check: a command that runs tests, a build, a type check or a
//! linter, with whether it passed. It answers in a JSON shape held to
//! [`SCHEMA`]: met, not met, or impossible, and why. It reads nothing
//! else and can run no tool.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How long the judge has to answer, from its start.
pub const JUDGE_WAIT: Duration = Duration::from_secs(120);

/// The most of the turn's final text the judge is given, in characters:
/// its end, where the turn says what it did.
const TEXT_KEEP: usize = 12_000;

/// The most of the diff stat the judge is given, in characters.
const STAT_KEEP: usize = 4_000;

/// The most of a check's command the judge is given, in characters.
const COMMAND_KEEP: usize = 400;

/// The shape the judge answers in.
pub const SCHEMA: &str = r#"{"type":"object","properties":{"verdict":{"type":"string","enum":["met","not_met","impossible"]},"reason":{"type":"string"}},"required":["verdict","reason"],"additionalProperties":false}"#;

/// What the judge found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Met,
    NotMet,
    Impossible,
}

/// The judge's answer: what it found, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub verdict: Verdict,
    pub reason: String,
}

impl Answer {
    /// The answer in `value`, held to [`SCHEMA`]: a known verdict and a
    /// reason that says something.
    pub fn of(value: &Value) -> Result<Self, String> {
        let answer: Self = serde_json::from_value(value.clone())
            .map_err(|_| "the judge did not answer in the shape asked".to_string())?;
        if answer.reason.trim().is_empty() {
            return Err("the judge gave no reason".into());
        }
        Ok(Self {
            reason: answer.reason.trim().to_string(),
            ..answer
        })
    }
}

/// The last check a turn ran: the command, and its exit code where it is
/// known, or whether it failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub command: String,
    pub exit_code: Option<i32>,
    pub failed: bool,
}

/// Whether a shell command is a check: one that runs tests, a build, a
/// type check or a linter, as its words say.
pub fn is_check(command: &str) -> bool {
    const WORDS: &[&str] = &[
        "test", "tests", "check", "build", "lint", "clippy", "tsc", "vitest", "jest", "pytest",
        "mypy", "ruff", "eslint", "vet",
    ];
    command
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| WORDS.contains(&word.to_ascii_lowercase().as_str()))
}

/// What the judge is asked about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Turn {
    pub objective: String,
    /// The text the turn ended with.
    pub text: String,
    /// How the files stand against the last commit, where that is known.
    pub diff_stat: Option<String>,
    pub check: Option<Check>,
}

/// The end of `text`, at most `keep` characters of it.
fn tail(text: &str, keep: usize) -> String {
    let count = text.chars().count();
    if count <= keep {
        return text.to_string();
    }
    let cut: String = text.chars().skip(count - keep).collect();
    format!("[…]{cut}")
}

/// The start of `text`, at most `keep` characters of it.
fn head(text: &str, keep: usize) -> String {
    if text.chars().count() <= keep {
        return text.to_string();
    }
    let cut: String = text.chars().take(keep).collect();
    format!("{cut}[…]")
}

/// The question the judge is given.
pub fn prompt(turn: &Turn) -> String {
    let text = if turn.text.trim().is_empty() {
        "(the turn ended with no text)".to_string()
    } else {
        tail(turn.text.trim(), TEXT_KEEP)
    };
    let stat = match turn.diff_stat.as_deref().map(str::trim) {
        Some("") => "No file differs from the last commit.".to_string(),
        Some(stat) => head(stat, STAT_KEEP),
        None => "Not known.".to_string(),
    };
    let check = match &turn.check {
        None => "The turn ran no test, build, type check or linter.".to_string(),
        Some(check) => {
            let outcome = match (check.exit_code, check.failed) {
                (Some(code), _) => format!("exited with code {code}"),
                (None, true) => "failed".to_string(),
                (None, false) => "passed".to_string(),
            };
            format!("`{}` {outcome}.", head(&check.command, COMMAND_KEEP))
        }
    };
    format!(
        "You judge whether a coding agent has met the goal it was given. You see only what is below; you cannot run anything or read files.\n\n\
         Answer met only where the evidence below shows the goal is done. Answer not_met where work is left or the evidence does not show it is done, and say in one or two sentences what is left, written to the agent. Answer impossible only where the agent cannot meet the goal by working on: it needs something only the user can give, or the goal contradicts itself.\n\n\
         <goal>\n{}\n</goal>\n\n<final_message>\n{text}\n</final_message>\n\n<files_changed>\n{stat}\n</files_changed>\n\n<last_check>\n{check}\n</last_check>",
        turn.objective.trim()
    )
}

/// Where and how a judge runs: the environment it is started with, the
/// account's directory for its harness where one is named, and the folder
/// it is started in.
pub struct RunCtx<'a> {
    pub vars: &'a HashMap<String, String>,
    pub config_dir: Option<&'a Path>,
    pub folder: &'a Path,
    pub deadline: Instant,
}

/// How a harness answers the judge's question in one run on its smallest
/// model: started on its own, given `prompt`, and ended once it answered
/// with JSON held to `schema`, which is what it hands back.
pub trait Runner: Send + Sync {
    /// The model it runs on, as the harness names it.
    fn model(&self) -> &str;

    fn answer(&self, ctx: &RunCtx, prompt: &str, schema: &str) -> Result<Value, String>;
}

/// The harness that judges for a session, and the account directory it
/// runs under: the session's own where the judge is the session's harness,
/// else the directory the session's account names for the judge's
/// harness, else that harness's own.
pub struct Chosen<'a> {
    pub harness: &'a dyn crate::adapter::Harness,
    pub runner: &'a dyn Runner,
    pub config_dir: Option<PathBuf>,
}

/// The judge for a session of `harness` running under `config_dir`, from
/// `accounts`, the accounts the user keeps: the first harness with a
/// runner that is installed and signed in under the session's account.
/// `signed_in` says whether a harness is signed in under a directory.
pub fn choose<'a>(
    registry: &'a crate::adapter::Registry,
    vars: &HashMap<String, String>,
    harness: &str,
    config_dir: Option<&Path>,
    accounts: &[crate::account::Dirs],
    home: &Path,
    signed_in: &dyn Fn(&dyn crate::adapter::Harness, Option<&Path>) -> bool,
) -> Result<Chosen<'a>, String> {
    // The account the session runs under, where the user keeps it: the one
    // that names the session's directory for the session's harness.
    let account = config_dir.and_then(|dir| {
        accounts.iter().find(|account| {
            account
                .of(harness)
                .is_some_and(|named| crate::account::expand(home, named) == dir)
        })
    });
    for adapter in registry.adapters() {
        let Some(runner) = adapter.judge() else {
            continue;
        };
        if adapter.detect(vars).is_none() {
            continue;
        }
        let dir = if adapter.id() == harness {
            config_dir.map(Path::to_path_buf)
        } else {
            account
                .and_then(|account| account.of(adapter.id()))
                .map(|dir| crate::account::expand(home, dir))
        };
        if !signed_in(adapter, dir.as_deref()) {
            continue;
        }
        return Ok(Chosen {
            harness: adapter,
            runner,
            config_dir: dir,
        });
    }
    Err("no harness that judges a goal is installed and signed in".into())
}

/// The judge's answer for `turn`, from `runner`.
pub fn ask(runner: &dyn Runner, ctx: &RunCtx, turn: &Turn) -> Result<Answer, String> {
    Answer::of(&runner.answer(ctx, &prompt(turn), SCHEMA)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_answer_is_held_to_the_schema() {
        let met = Answer::of(&json!({"verdict": "met", "reason": " done "})).unwrap();
        assert_eq!(met.verdict, Verdict::Met);
        assert_eq!(met.reason, "done");
        assert_eq!(
            Answer::of(&json!({"verdict": "not_met", "reason": "tests fail"}))
                .unwrap()
                .verdict,
            Verdict::NotMet
        );
        assert_eq!(
            Answer::of(&json!({"verdict": "impossible", "reason": "needs a key"}))
                .unwrap()
                .verdict,
            Verdict::Impossible
        );
        assert!(Answer::of(&json!({"verdict": "maybe", "reason": "x"})).is_err());
        assert!(Answer::of(&json!({"verdict": "met", "reason": "  "})).is_err());
        assert!(Answer::of(&json!({"verdict": "met"})).is_err());
        assert!(Answer::of(&json!("met")).is_err());
    }

    #[test]
    fn the_schema_is_json_and_names_the_three_verdicts() {
        let schema: Value = serde_json::from_str(SCHEMA).unwrap();
        assert_eq!(
            schema["properties"]["verdict"]["enum"],
            json!(["met", "not_met", "impossible"])
        );
    }

    #[test]
    fn the_prompt_carries_what_the_judge_is_given() {
        let turn = Turn {
            objective: "make the tests pass".into(),
            text: "I fixed the parser.".into(),
            diff_stat: Some(" src/parse.rs | 4 ++--".into()),
            check: Some(Check {
                command: "cargo test".into(),
                exit_code: Some(101),
                failed: true,
            }),
        };
        let asked = prompt(&turn);
        assert!(asked.contains("<goal>\nmake the tests pass\n</goal>"));
        assert!(asked.contains("I fixed the parser."));
        assert!(asked.contains("src/parse.rs | 4 ++--"));
        assert!(asked.contains("`cargo test` exited with code 101."));

        let bare = prompt(&Turn {
            objective: "x".into(),
            ..Turn::default()
        });
        assert!(bare.contains("(the turn ended with no text)"));
        assert!(bare.contains("Not known."));
        assert!(bare.contains("ran no test"));
    }

    #[test]
    fn a_long_final_text_keeps_its_end() {
        let text = format!("{}the end", "a".repeat(TEXT_KEEP * 2));
        let asked = prompt(&Turn {
            objective: "x".into(),
            text,
            ..Turn::default()
        });
        assert!(asked.contains("[…]"));
        assert!(asked.contains("the end"));
        assert!(asked.len() < TEXT_KEEP * 2);
    }

    #[test]
    fn a_check_is_told_by_its_words() {
        assert!(is_check("cargo test -p core"));
        assert!(is_check("npm run check"));
        assert!(is_check("cargo clippy --workspace"));
        assert!(is_check("npx tsc --noEmit"));
        assert!(!is_check("git status"));
        assert!(!is_check("ls tests_data"));
        assert!(!is_check("cat contest.txt"));
    }
}
