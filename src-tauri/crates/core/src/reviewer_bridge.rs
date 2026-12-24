//! Reviews through a program of the user's own, which speaks to whatever
//! Chord does not.
//!
//! It is started with the arguments the settings give and the model as the
//! last one, no shell between, in an empty folder. It reads one JSON object
//! and writes one:
//!
//! - in: `version`, `model`, `policy`, `input`, `schema`, `maxOutputTokens`
//!   and `timeoutMs`;
//! - out: `model`, the one that answered, with `answer`, the JSON asked for,
//!   or `text`, a model's words that hold it, and `usage` where known; or
//!   `error`, one of the names of [`Failure`].

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use serde::Deserialize;
use serde_json::{json, Value};

use super::services::{Bridge, Services};
use super::{
    text_reply, unstructured_reply, AskUser, Failure, Request, Response, OUTPUT_TOKENS, REPLY_BYTES,
};
use crate::process_tree::{self, Stopped};
use crate::{adapter, cmd_shim};

const MOST_ARGS: usize = 64;
const LONGEST_ARG: usize = 4096;

pub(super) fn check(bridge: &Bridge) -> Result<(), String> {
    let will_do = |text: &str| text.len() <= LONGEST_ARG && !text.contains('\0');
    if !will_do(&bridge.program) || !Path::new(&bridge.program).is_absolute() {
        return Err("a bridge's program is an absolute path".into());
    }
    let args = bridge.args.iter().chain(&bridge.model_arg);
    if bridge.args.len() > MOST_ARGS || !args.into_iter().all(|arg| will_do(arg)) {
        return Err(format!(
            "a bridge's arguments are {MOST_ARGS} at most, none past {LONGEST_ARG} bytes"
        ));
    }
    Ok(())
}

/// The bridge's files as they are now: where they are, how long and since
/// when.
pub(super) fn files(
    services: &Services,
    bridge: &Bridge,
    model: Option<&str>,
) -> Result<String, AskUser> {
    let stood: Vec<_> = started(services, bridge, model)?
        .into_iter()
        .map(|file| {
            let meta = std::fs::metadata(&file).ok();
            let length = meta.as_ref().map(std::fs::Metadata::len);
            (file, length, meta.and_then(|meta| meta.modified().ok()))
        })
        .collect();
    Ok(format!("{stood:?}"))
}

/// The bridge's program, ready to start for `model` where one is given, or
/// why it is not started.
pub(super) fn program(
    services: &Services,
    bridge: &Bridge,
    model: Option<&str>,
) -> Result<Command, AskUser> {
    started(services, bridge, model)?;
    Ok(adapter::process(Path::new(&bridge.program), services.vars))
}

/// The files a bridge is started from, or why it is not started.
fn started(
    services: &Services,
    bridge: &Bridge,
    model: Option<&str>,
) -> Result<Vec<PathBuf>, AskUser> {
    let program = Path::new(&bridge.program);
    if !program.is_file() {
        return Err("the bridge's program is not there".into());
    }
    let mut files: Vec<PathBuf> = vec![program.to_owned()];
    match cmd_shim::launch(program, services.vars) {
        cmd_shim::Launch::Direct => {}
        cmd_shim::Launch::Node { node, script } => files.extend([node, script]),
        cmd_shim::Launch::Interpreter => {
            return Err("a bridge is not started through a command interpreter".into());
        }
    }
    // An interpreter's script is as much the program as the interpreter.
    files.extend(
        bridge
            .args
            .iter()
            .map(String::as_str)
            .chain(bridge.model_arg.as_deref())
            .chain(model)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute() && path.exists()),
    );
    if files.iter().any(|file| in_a_project(services, file)) {
        return Err("a bridge is not started from a project's folder".into());
    }
    Ok(files)
}

/// Whether `file`, or what it links to, is in a project. The home folder
/// and those above it hold every program of the user's, so one opened as a
/// project counts for nothing here.
fn in_a_project(services: &Services, file: &Path) -> bool {
    let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let home = real(services.home);
    let resolved = real(file);
    services.projects.iter().any(|project| {
        let root = real(project);
        !home.starts_with(&root)
            && (file.starts_with(project) || file.starts_with(&root) || resolved.starts_with(&root))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    model: Option<String>,
    answer: Option<Value>,
    text: Option<String>,
    usage: Option<Value>,
    error: Option<Value>,
}

pub(super) fn send(
    services: &Services,
    bridge: &Bridge,
    model: &str,
    request: &Request,
) -> Result<Response, AskUser> {
    let mut command = program(services, bridge, Some(model))?;
    let scratch = tempfile::tempdir().map_err(|_| "could not create a folder for the bridge")?;
    adapter::prepare_process(&mut command, scratch.path(), services.vars);
    command
        .args(&bridge.args)
        .args(&bridge.model_arg)
        .arg(model);
    let left = request.deadline.saturating_duration_since(Instant::now());
    let input = json!({
        "version": 1,
        "model": model,
        "policy": request.policy,
        "input": request.input,
        "schema": request.schema,
        "maxOutputTokens": OUTPUT_TOKENS,
        "timeoutMs": u64::try_from(left.as_millis()).unwrap_or(u64::MAX),
    });
    if request.is_over() {
        return Err(AskUser::timed_out());
    }
    let ran = process_tree::run(
        command,
        input.to_string().into_bytes(),
        request.deadline,
        REPLY_BYTES,
        request.cancel.as_ref(),
    )
    .map_err(|stopped| match stopped {
        Stopped::Late => AskUser::timed_out(),
        Stopped::NotStarted => "the bridge could not be started".into(),
        Stopped::TooLong => AskUser::malformed("review reply too large"),
        Stopped::Unreadable => AskUser::malformed("the bridge's reply cannot be read"),
    })?;
    let malformed = || AskUser::malformed("the bridge's reply is not in the shape asked for");
    let reply = String::from_utf8(ran.output)
        .ok()
        .and_then(|text| text_reply(&text).ok())
        .and_then(|value| serde_json::from_value::<Reply>(value).ok());
    if let Some(error) = reply.as_ref().and_then(|reply| reply.error.as_ref()) {
        return Err(told(error));
    }
    if !ran.success {
        return Err("the bridge ended with an error".into());
    }
    let reply = reply.ok_or_else(malformed)?;
    let answer = match (reply.answer, reply.text) {
        (Some(answer), None) => answer,
        (None, Some(text)) => unstructured_reply(&text).map_err(AskUser::malformed)?,
        _ => return Err(malformed()),
    };
    Ok(Response {
        model: reply
            .model
            .ok_or_else(|| AskUser::malformed("the bridge did not say which model answered"))?,
        answer,
        usage: reply.usage,
    })
}

/// The failure a bridge names, in Chord's words. One it does not know is a
/// plain failure.
fn told(error: &Value) -> AskUser {
    let failure = serde_json::from_value(error.clone()).unwrap_or(Failure::Unavailable);
    let reason = match failure {
        Failure::Offline => "the bridge cannot reach its reviewer",
        Failure::SignedOut => "the bridge's reviewer is signed out",
        Failure::UnknownModel => "the bridge does not have the model",
        Failure::AnotherModel => "the bridge was answered by another model",
        Failure::TimedOut => "the bridge gave up on the review",
        Failure::Limited => "the bridge's rate or quota is used up",
        Failure::Malformed => "the bridge could not read its reviewer's reply",
        // Whether the bridge is still the one chosen is not its to say.
        Failure::Changed | Failure::Unavailable => {
            return "the bridge could not review".into();
        }
    };
    AskUser::new(failure, reason)
}
