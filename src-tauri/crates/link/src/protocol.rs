//! The wire between a window and a core that is somewhere else: the
//! messages each side sends and the protocol numbers they agree on.
//!
//! One JSON object a line, both ways. The window sends requests; the core
//! answers each by id and, in between, sends events, the same ones it would
//! emit to a window of its own, plus one more for a pty's bytes. Method
//! names and parameters are the desktop app's own command names and
//! arguments, so the app can forward what its window asked for as it is.
//! The core's dispatcher answers them.

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The event that carries a pty's bytes, base64 in `data`, since a line of
/// JSON cannot hold them raw.
pub const PTY_OUTPUT: &str = "pty_output";

/// The event that says a pty ended: `{ id, code, clean }`.
pub const SESSION_ENDED: &str = "session_ended";

/// The event that says which clients are there, whenever that changes:
/// `{ clients }`, each with its client id, its label and since when.
pub const CLIENTS: &str = "clients";

/// A pty's output as it arrives, raw: a read can land in the middle of a
/// UTF-8 sequence and the terminal's decoder is the one that handles that.
/// Returns false once nobody is listening any more, which ends the reader.
pub type Output = Box<dyn FnMut(&[u8]) -> bool + Send>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Request {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// What the core sends: an answer to a request, or news.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Message {
    Response {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Event {
        event: String,
        payload: Value,
        /// The event's number where a hub numbered it: a client resumes
        /// from the last one it applied.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
    },
}

impl Message {
    pub fn ok(id: u64, result: Value) -> Self {
        Message::Response {
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, error: impl Into<String>) -> Self {
        Message::Response {
            id,
            result: None,
            error: Some(error.into()),
        }
    }

    pub fn event(event: &str, payload: Value) -> Self {
        Message::Event {
            event: event.to_string(),
            payload,
            seq: None,
        }
    }

    /// The event for a pty's bytes.
    pub fn output(id: &str, bytes: &[u8]) -> Self {
        Message::event(
            PTY_OUTPUT,
            json!({ "id": id, "data": base64::engine::general_purpose::STANDARD.encode(bytes) }),
        )
    }
}

/// The bytes of a `pty_output` event, or None for anything else.
pub fn output_bytes(event: &str, payload: &Value) -> Option<(String, Vec<u8>)> {
    if event != PTY_OUTPUT {
        return None;
    }
    let id = payload.get("id")?.as_str()?.to_string();
    let data = payload.get("data")?.as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    Some((id, bytes))
}

/// The protocol this build speaks best. It is its own number, not the
/// app's version: it changes only when a method, an event or a field
/// changes shape or goes, never when one is added.
pub const PROTOCOL: u32 = 1;

/// The oldest protocol this build still speaks, so that a machine nobody
/// has updated for a while still connects.
pub const PROTOCOL_OLDEST: u32 = 1;

const _: () = assert!(PROTOCOL_OLDEST <= PROTOCOL);

/// The protocol a `hello` agreed, from its answer; None for any other
/// method or a refusal.
pub fn agreed(method: &str, answer: &Result<Value, String>) -> Option<u32> {
    if method != "hello" {
        return None;
    }
    let picked = answer.as_ref().ok()?.get("protocol")?.as_u64()?;
    u32::try_from(picked).ok()
}

/// The start of the error for a method this core does not have. A caller
/// of a method that a peer may not have yet reads it as "not there".
pub const NO_SUCH_METHOD: &str = "no such method";

/// Whether an error says the far end does not have the method asked for.
pub fn unknown_method(error: &str) -> bool {
    error.starts_with(NO_SUCH_METHOD)
}

/// What a core can do that a peer cannot tell from its protocol or from a
/// method it lacks, such as a parameter an older core passes over: the
/// names in the `can` of its answer to a hello. This one says it takes a
/// change of permission mode and a compaction from a phone.
pub const PHONE_COMPOSER: &str = "phoneComposer";
/// The host checks and runs a command offered by the main agent.
pub const PHONE_COMMANDS: &str = "phoneCommands";
/// The host offers open projects and accepts a text-only start.
pub const PHONE_START: &str = "phoneStart";

/// Read and answer approvals in a held team run.
pub const PHONE_APPROVALS: &str = "phoneApprovals";
pub const PHONE_MAKE_PROJECTS: &str = "phoneMakeProjects";
/// A phone can list and open existing folders in the offered places.
pub const PHONE_OPEN_FOLDERS: &str = "phoneOpenFolders";
/// Held history includes presentations and the phone can read their files.
pub const PHONE_PRESENTATIONS: &str = "phonePresentations";
/// A followed phone receives one journal description per presentation.
pub const PRESENTATION_EVENTS: &str = "phonePresentationEvents";
pub const PRESENTATION_EVENT: &str = "phone_presentation";
/// The phone can request 96 KiB parts of presented files.
pub const PHONE_PRESENTED_LARGE_PARTS: &str = "phonePresentedLargeParts";
/// The phone can request HTML parts as UTF-8 where the range is valid text.
pub const PHONE_PRESENTED_UTF8: &str = "phonePresentedUtf8";
/// A phone and host exchange marked start questions on held sessions.
pub const CONDUCT_QUESTIONS: &str = "conductQuestions";

pub const CREATE_PROJECT: &str = "createProject";
pub const WATCH_HELD: &str = "watchHeld";
/// Signed discovery bit. A regular hello to an older host replaces an open desktop.
pub const WATCH_HERE: u8 = 1 << 2;
// A probe with a reserved id, carried in the same ordered stream as calls.
pub(crate) const SCREEN_PING: &str = r#"{"id":18446744073709551614,"method":"ping","params":"#;
pub const ON_SCREEN: &str = "onScreen";
/// Only pieces whose whole follows may wait for a screen.
pub fn stream_piece(payload: &Value) -> Option<&'static str> {
    let kind = payload["type"].as_str()?;
    let (key, field) = match kind {
        "text" | "thinking" if payload["done"] == false => ("block", "text"),
        "toolInput" | "toolOutput" => ("call", "delta"),
        "commandOutput" => ("command", "delta"),
        _ => return None,
    };
    payload[field].as_str()?;
    payload[key].as_str()?;
    Some(field)
}

pub const FRAME_REPAIR: &str = "frameRepair";
pub const NOTIFICATIONS: &str = "notifications";
pub const NOTIFICATION_REFRESH: &str = "notificationRefresh";

/// Says a history and its images are read by the name of their account.
pub const HISTORY_BY_ACCOUNT: &str = "historyByAccount";

/// The core answers bounded, turn-aligned history parts with item cursors.
pub const HISTORY_PARTS: &str = "historyParts";

/// Whether the answer to a hello names `what` among what its core can do.
pub fn can(answer: &Value, what: &str) -> bool {
    answer["can"]
        .as_array()
        .is_some_and(|names| names.iter().any(|name| name == what))
}

/// The methods a phone calls on a machine it follows: to list the
/// sessions the machine holds, start one in an open project and mark one read, start one that ended
/// again from its conversation, read a conversation and the images in it,
/// send to it, send a queued message now or take one back, change its
/// settings, answer what it asks, run an offered command, stop a user
/// command or stop the turn. The phone app keeps
/// itself to these methods, and the host refuses a phone any other. A
/// machine that answers `sessions_held` with
/// [`NO_SUCH_METHOD`] runs a build from before it.
pub const PHONE_METHODS: &[&str] = &[
    "hello",
    "ping",
    "running",
    "sessions_held",
    "sessions_held_read",
    "notification_choices_changed",
    "sessions_held_seen",
    "sessions_held_open",
    "sessions_held_unread",
    "sessions_held_resume",
    "phone_projects",
    "phone_project",
    "phone_start",
    "phone_approvals",
    "phone_approvals_allow_round",
    "phone_approvals_waive",
    "phone_browser",
    "phone_presentation_follow",
    "phone_presentations",
    "phone_presented_file",
    "phone_command_offers",
    "phone_command_run",
    "phone_command_state",
    "integrated_stop_command",
    "integrated_snapshot",
    "integrated_history",
    "history_images",
    "integrated_send",
    "integrated_send_now",
    "integrated_withdraw",
    "integrated_taken",
    "integrated_configure",
    "integrated_compact",
    "integrated_answer",
    "integrated_reply",
    "integrated_interrupt",
];

/// The side of a connection that runs the build to update, when the two
/// speak no protocol in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behind {
    /// The daemon on the machine reached.
    Daemon,
    /// The app that reached it.
    App,
}

/// The protocol a daemon and an app speak, the highest number in both
/// ranges, each given as its oldest and newest. Ranges that do not meet
/// say which side is behind.
pub fn pick(daemon: [u32; 2], app: [u32; 2]) -> Result<u32, Behind> {
    let oldest = daemon[0].max(app[0]);
    let newest = daemon[1].min(app[1]);
    if oldest <= newest {
        Ok(newest)
    } else if daemon[1] < app[0] {
        Err(Behind::Daemon)
    } else {
        Err(Behind::App)
    }
}

/// Why a daemon and an app do not connect, as the app's user reads it:
/// both ranges and the side to update.
pub fn refusal(version: &str, daemon: [u32; 2], app: [u32; 2], behind: Behind) -> String {
    let update = match behind {
        Behind::Daemon => "update chord-remote there",
        Behind::App => "update this app",
    };
    format!(
        "chord-remote {version} there speaks protocol {} to {} and this app speaks {} to {}; {update}",
        daemon[0], daemon[1], app[0], app[1]
    )
}

/// The daemon's version and the side to update that a [`refusal`] names,
/// read back from its words; None for any other error.
pub fn refused(error: &str) -> Option<(String, Behind)> {
    let (version, _) = error.strip_prefix("chord-remote ")?.split_once(' ')?;
    let behind = if error.ends_with("; update chord-remote there") {
        Behind::Daemon
    } else if error.ends_with("; update this app") {
        Behind::App
    } else {
        return None;
    };
    Some((version.to_string(), behind))
}
