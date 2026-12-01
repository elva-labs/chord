//! The usage limits of the Google account Antigravity CLI is signed in
//! with, read by asking `agy` itself.
//!
//! `agy -p /usage --output-format json` answers the CLI's own `/usage`
//! command with no turn: no model is reached and no quota is spent. It
//! starts a process all the same, so it is read as the other harnesses'
//! limits are, on the limits module's schedule and within its deadline.
//! Chord handles no token and calls no provider itself.
//!
//! The answer is one JSON line. Its `status` is `SUCCESS`, and its
//! `command.data.groups` are groups of models, each with `buckets`: an
//! `id`, a `window` of `weekly` or `5h`, the `remaining_fraction` of it
//! and its `reset_time`. A bucket never used resets at the epoch, which
//! says nothing of when it will.
//!
//! The group of Antigravity's own Gemini models, whose buckets' ids begin
//! with `gemini-`, or else the first group, gives the account's week and
//! session windows. The week of each other group is a week of its models
//! alone, named by the group. Their five hours are left out, since the
//! window draws one session window and no other group's would be told
//! apart from it.
//!
//! Without its login, `agy` starts a sign-in in the browser, says so on
//! its errors, and waits a minute for it before it answers. So the limits
//! module reads it only once a session of the account has ended a turn,
//! which proves a login, and the read ends as soon as `agy` says it has
//! none. Three ways a read comes to nothing are told apart: `agy` is not
//! there, it is not signed in, and it answered in a shape not known here.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::time::Instant;

use serde_json::Value;

use crate::adapter::{prepare_process, process};
use crate::antigravity::ANTIGRAVITY_HARNESS;
use crate::env::find_on_path;
use crate::integrated::{kept_windows, now_seconds, Event, LimitKind, LimitWindow};
use crate::short_lived::{Gone, Line, ShortLived};
use crate::transcripts::epoch_seconds;

/// What `agy` is asked: its `/usage` command, answered as JSON.
const ARGS: &[&str] = &["-p", "/usage", "--output-format", "json"];
/// What `agy` writes on its errors when it has no login, in either case.
const SIGN_IN_ASKED: [&str; 3] = ["authentication required", "please sign in", "please log in"];
/// What its answer says of a failure that is the missing login.
const SIGN_IN_FAILED: &str = "authentication";

/// Why a read of the limits came to nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// `agy` is not on the PATH.
    Missing,
    /// `agy` has no login on this machine.
    SignedOut,
    /// It answered, in a shape not known here.
    Unknown,
    /// It did not answer in time.
    Late,
    /// It could not be started, ended without answering, or said why it
    /// could not answer.
    Failed(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "agy is not on your PATH"),
            Self::SignedOut => write!(
                f,
                "Antigravity CLI is not signed in. Run agy in a terminal to sign in."
            ),
            Self::Unknown => write!(
                f,
                "Antigravity CLI answered /usage in a shape Chord does not know"
            ),
            Self::Late => write!(f, "Antigravity CLI did not answer /usage in time"),
            Self::Failed(why) => write!(f, "{why}"),
        }
    }
}

/// Whether a line of `agy`'s errors asks for a sign-in.
fn asks_to_sign_in(line: &str) -> bool {
    let line = line.to_lowercase();
    SIGN_IN_ASKED.iter().any(|asked| line.contains(asked))
}

/// A bucket's window, where it is one of those Chord shows.
fn window_of(bucket: &Value, main: bool) -> Option<(LimitKind, bool)> {
    match (bucket["window"].as_str()?, main) {
        ("weekly", true) => Some((LimitKind::Weekly, false)),
        ("5h", true) => Some((LimitKind::Session, false)),
        ("weekly", false) => Some((LimitKind::WeeklyScoped, true)),
        _ => None,
    }
}

/// The windows of a successful answer. None where it holds none Chord
/// can read.
pub(crate) fn windows(answer: &Value) -> Option<Vec<LimitWindow>> {
    let groups = answer["command"]["data"]["groups"].as_array()?;
    let own = |group: &Value| {
        group["buckets"].as_array().is_some_and(|buckets| {
            buckets.iter().any(|bucket| {
                bucket["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("gemini-"))
            })
        })
    };
    let main = groups.iter().position(own).unwrap_or(0);
    let mut found = Vec::new();
    for (at, group) in groups.iter().enumerate() {
        for bucket in group["buckets"].as_array().into_iter().flatten() {
            let Some((kind, named)) = window_of(bucket, at == main) else {
                continue;
            };
            let Some(left) = bucket["remaining_fraction"]
                .as_f64()
                .filter(|f| f.is_finite())
            else {
                continue;
            };
            let model = if named {
                let Some(name) = group["name"].as_str().filter(|name| !name.is_empty()) else {
                    continue;
                };
                Some(name.to_string())
            } else {
                None
            };
            found.push(LimitWindow {
                kind,
                model,
                percent: ((1.0 - left) * 100.0).clamp(0.0, 100.0),
                resets_at: bucket["reset_time"]
                    .as_str()
                    .and_then(epoch_seconds)
                    .filter(|at| *at > 0),
                severity: None,
            });
        }
    }
    (!found.is_empty()).then(|| kept_windows(found))
}

/// What an answer says: its windows, or why it has none.
pub(crate) fn answered(answer: &Value) -> Result<Vec<LimitWindow>, Failure> {
    match answer["status"].as_str() {
        Some("SUCCESS") => windows(answer).ok_or(Failure::Unknown),
        Some(_) => {
            let why = answer["error"].as_str().unwrap_or_default();
            if why.to_lowercase().contains(SIGN_IN_FAILED) {
                Err(Failure::SignedOut)
            } else if why.is_empty() {
                Err(Failure::Unknown)
            } else {
                Err(Failure::Failed(format!(
                    "Antigravity CLI could not answer /usage: {why}"
                )))
            }
        }
        None => Err(Failure::Unknown),
    }
}

/// The account's limits, asked of the `agy` on the PATH of `env`, started
/// in `folder` with the captured environment, by `deadline`.
pub fn ask(
    env: &HashMap<String, String>,
    folder: &Path,
    deadline: Instant,
) -> Result<Event, Failure> {
    let binary = find_on_path(env, ANTIGRAVITY_HARNESS.binary).ok_or(Failure::Missing)?;
    let mut command = process(&binary, env);
    command.args(ARGS);
    prepare_process(&mut command, folder, env);
    let mut agy = ShortLived::start_with_errors(command, deadline)
        .map_err(|e| Failure::Failed(format!("agy could not be started: {e}")))?;
    agy.close_input();
    loop {
        let line = match agy.next() {
            Ok(Line::Whole(line)) => line,
            Ok(Line::Long(_)) => return Err(Failure::Unknown),
            Err(Gone::Late) => return Err(Failure::Late),
            Err(Gone::Ended) => {
                return Err(Failure::Failed(
                    "Antigravity CLI ended without answering /usage".into(),
                ))
            }
        };
        if asks_to_sign_in(&line) {
            return Err(Failure::SignedOut);
        }
        let Ok(answer) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if !answer.is_object() {
            continue;
        }
        let windows = answered(&answer)?;
        let now = now_seconds();
        return Ok(Event::Limits {
            agent: ANTIGRAVITY_HARNESS.id.to_string(),
            plan: None,
            windows,
            read_at: Some(now),
            taken_at: now,
        });
    }
}

#[cfg(test)]
#[path = "antigravity_limits_tests.rs"]
mod tests;
