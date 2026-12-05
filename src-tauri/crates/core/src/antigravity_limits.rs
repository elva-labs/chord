//! The usage limits of the Google account Antigravity CLI is signed in
//! with, read by asking `agy` itself.
//!
//! `agy usage --json` answers the CLI's own usage query with no turn: no
//! model is reached and no quota is spent. Older versions before 1.5.22
//! lack the `usage` subcommand and its `--json` flag, so Chord reads
//! `agy --version` first and asks `agy -p /usage --output-format json`
//! directly when the binary is older than 1.5.22. Only when the version
//! cannot be read does Chord try `usage --json` and fall back once to
//! `-p /usage --output-format json` if `agy` rejects it. It starts a
//! process all the same, so it is read as the other harnesses' limits are,
//! on the limits module's schedule and within its deadline. Chord handles
//! no token and calls no provider itself.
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
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::adapter::{prepare_process, process};
use crate::antigravity::{agy_version_within, ANTIGRAVITY_HARNESS};
use crate::env::find_on_path;
use crate::integrated::{kept_windows, now_seconds, Event, LimitKind, LimitWindow};
use crate::short_lived::{Gone, Line, ShortLived};
use crate::transcripts::epoch_seconds;

/// The oldest `agy` version that carries the `usage --json` subcommand.
const USAGE_FROM: (u64, u64, u64) = (1, 5, 22);
/// What `agy` 1.5.22 and later are asked: the `usage` subcommand as JSON.
const ARGS: &[&str] = &["usage", "--json"];
/// What `agy` before 1.5.22 is asked.
const LEGACY_ARGS: &[&str] = &["-p", "/usage", "--output-format", "json"];
/// What `agy` writes on its errors when it has no login, in either case.
const SIGN_IN_ASKED: [&str; 3] = ["authentication required", "please sign in", "please log in"];
/// What its answer says of a failure that is the missing login.
const SIGN_IN_FAILED: &str = "authentication";
/// What an older `agy` writes on its errors when `usage --json` is not a
/// subcommand or flag it knows. Used only when `agy --version` cannot be read.
const UNSUPPORTED_USAGE: [&str; 4] = [
    "flag provided but not defined",
    "flags provided but not defined",
    "unknown flag",
    "unknown command",
];
/// What `agy` says when the login carries no plan quota, as an API key
/// login does. Matched on quota phrasing so an API key error (such as an
/// invalid key) still reads as failed.
const NO_PLAN: [&str; 3] = ["no quota", "quota is not available", "quota not available"];

/// Why a read of the limits came to nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// `agy` is not on the PATH.
    Missing,
    /// `agy` has no login on this machine.
    SignedOut,
    /// The login has no plan limits, as an API key login does.
    NoPlan,
    /// It answered, in a shape not known here.
    Unknown,
    /// It did not answer in time.
    Late,
    /// It could not be started, ended without answering, or said why it
    /// could not answer: its words, or the system's, where there are some.
    Failed(Option<String>),
}

/// Whether a line of `agy`'s errors asks for a sign-in.
fn asks_to_sign_in(line: &str) -> bool {
    let line = line.to_lowercase();
    SIGN_IN_ASKED.iter().any(|asked| line.contains(asked))
}

/// Whether a line of `agy`'s errors says `usage --json` is not known here.
fn unsupported_usage(line: &str) -> bool {
    let line = line.to_lowercase();
    UNSUPPORTED_USAGE.iter().any(|said| line.contains(said))
}

/// Whether a line or error says the login carries no plan quota.
fn says_no_plan(line: &str) -> bool {
    let line = line.to_lowercase();
    NO_PLAN.iter().any(|said| line.contains(said))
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
            } else if says_no_plan(why) {
                Err(Failure::NoPlan)
            } else if why.is_empty() {
                Err(Failure::Unknown)
            } else {
                Err(Failure::Failed(Some(why.to_string())))
            }
        }
        None => Err(Failure::Unknown),
    }
}

enum Attempt {
    /// `agy` rejected `usage --json` as unknown; fall back to `-p /usage`.
    Unsupported,
    Fail(Failure),
}

fn ask_with(
    binary: &Path,
    env: &HashMap<String, String>,
    folder: &Path,
    deadline: Instant,
    args: &[&str],
) -> Result<Event, Attempt> {
    let mut command = process(binary, env);
    command.args(args);
    prepare_process(&mut command, folder, env);
    let mut agy = ShortLived::start_with_errors(command, deadline)
        .map_err(|e| Attempt::Fail(Failure::Failed(Some(e.to_string()))))?;
    agy.close_input();
    let mut unsupported = false;
    let mut no_plan = false;
    loop {
        let line = match agy.next() {
            Ok(Line::Whole(line)) => line,
            Ok(Line::Long(_)) => return Err(Attempt::Fail(Failure::Unknown)),
            Err(Gone::Late) => return Err(Attempt::Fail(Failure::Late)),
            Err(Gone::Ended) => {
                if unsupported {
                    return Err(Attempt::Unsupported);
                }
                if no_plan {
                    return Err(Attempt::Fail(Failure::NoPlan));
                }
                return Err(Attempt::Fail(Failure::Failed(None)));
            }
        };
        if asks_to_sign_in(&line) {
            return Err(Attempt::Fail(Failure::SignedOut));
        }
        if unsupported_usage(&line) {
            unsupported = true;
        }
        if says_no_plan(&line) {
            no_plan = true;
        }
        let Ok(answer) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if !answer.is_object() {
            continue;
        }
        let windows = answered(&answer).map_err(Attempt::Fail)?;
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

fn attempt_error(attempt: Attempt) -> Failure {
    match attempt {
        Attempt::Unsupported => Failure::Failed(None),
        Attempt::Fail(failure) => failure,
    }
}

/// The account's limits, asked of the `agy` on the PATH of `env`, started
/// in `folder` with the captured environment, by `deadline`.
pub fn ask(
    env: &HashMap<String, String>,
    folder: &Path,
    deadline: Instant,
) -> Result<Event, Failure> {
    let binary = find_on_path(env, &ANTIGRAVITY_HARNESS.binary).ok_or(Failure::Missing)?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(Failure::Late);
    }
    let version = agy_version_within(&binary, folder, env, remaining.min(Duration::from_secs(5)));
    if Instant::now() >= deadline {
        return Err(Failure::Late);
    }
    match version.as_deref() {
        Some(v) if !crate::version::older_than(v, USAGE_FROM) => {
            ask_with(&binary, env, folder, deadline, ARGS).map_err(attempt_error)
        }
        Some(_) => ask_with(&binary, env, folder, deadline, LEGACY_ARGS).map_err(attempt_error),
        None => match ask_with(&binary, env, folder, deadline, ARGS) {
            Ok(event) => Ok(event),
            Err(Attempt::Unsupported) => {
                ask_with(&binary, env, folder, deadline, LEGACY_ARGS).map_err(attempt_error)
            }
            Err(Attempt::Fail(failure)) => Err(failure),
        },
    }
}

#[cfg(test)]
#[path = "antigravity_limits_tests.rs"]
mod tests;
