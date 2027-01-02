//! The wire between a window and a core that is somewhere else.
//!
//! One JSON object a line, both ways. The window sends requests; the core
//! answers each by id and, in between, sends events, the same ones it would
//! emit to a window of its own, plus one more for a pty's bytes. Method
//! names and parameters are the desktop app's own command names and
//! arguments, so the app can forward what its window asked for as it is.
//! The messages and the protocol numbers are chord-link's, so a phone
//! speaks them too; the dispatcher that answers them is here.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::account::Dirs;
use crate::events::Output;
use crate::Core;

pub use chord_link::protocol::{
    agreed, can, output_bytes, pick, refusal, refused, unknown_method, Behind, Message, Request,
    FRAME_REPAIR, HISTORY_BY_ACCOUNT, HISTORY_PARTS, NO_SUCH_METHOD, ON_SCREEN, PHONE_METHODS,
    PROTOCOL, PROTOCOL_OLDEST, PTY_OUTPUT,
};

/// How long a terminal hung up on by `sessions_stop_all` has to go before
/// it is killed outright.
const STOP_ALL_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// The newest protocol each release spoke, oldest release first. Setting
/// a release's version adds its row, and a test holds `PROTOCOL_OLDEST` to
/// the rule of the release doc: until stable 1.0 a build speaks every
/// number from the first row's on, and after that every number of the last
/// four releases. Releases up to `UNNUMBERED_LAST` have no protocol
/// numbers and no row.
pub const RELEASES: &[(&str, u32)] = &[
    ("1.0.0-beta.21", 1),
    ("1.0.0-beta.22", 1),
    ("1.0.0-beta.23", 1),
    ("1.0.0-beta.24", 1),
    ("1.0.0-beta.25", 1),
    ("1.0.0-beta.26", 1),
    ("1.0.0-beta.27", 1),
    ("1.0.0-beta.28", 1),
    ("1.0.0-beta.29", 1),
    ("1.0.0-beta.30", 1),
    ("1.0.0-beta.31", 1),
    ("1.0.0-beta.32", 1),
    ("1.0.0-beta.33", 1),
    ("1.0.0-beta.34", 1),
    ("1.0.0-beta.35", 1),
    ("1.0.0-beta.36", 1),
    ("1.0.0-beta.37", 1),
    ("1.0.0-beta.38", 1),
    ("1.0.0-beta.39", 1),
    ("1.0.0-beta.40", 1),
    ("1.0.0-beta.41", 1),
    ("1.0.0-beta.42", 1),
    ("1.0.0-beta.43", 1),
    ("1.0.0-beta.44", 1),
    ("1.0.0-beta.45", 1),
    ("1.0.0-beta.46", 1),
    ("1.0.0-beta.48", 1),
    ("1.0.0-beta.49", 1),
    ("1.0.0-beta.50", 1),
    ("1.0.0-beta.51", 1),
    ("1.0.0-beta.52", 1),
    ("1.0.0-beta.54", 1),
    ("1.0.0-beta.55", 1),
];

/// The last release from before protocol numbers, which knows no `hello`.
pub const UNNUMBERED_LAST: &str = "1.0.0-beta.20";

#[derive(Deserialize)]
struct HelloParams {
    protocol: [u32; 2],
}

/// The answer to the first request on a connection: the protocol picked
/// from the app's range and this one, and the daemon's build version.
fn hello(core: &Core, params: Value) -> Result<Value, String> {
    let phone = params["phoneList"] == true;
    let conduct = can(&params, chord_link::protocol::CONDUCT_QUESTIONS);
    let p: HelloParams = parse(params)?;
    if p.protocol[0] > p.protocol[1] {
        return Err(format!(
            "bad parameters: protocol range {} to {} runs backwards",
            p.protocol[0], p.protocol[1]
        ));
    }
    let version = env!("CARGO_PKG_VERSION");
    let ours = [PROTOCOL_OLDEST, PROTOCOL];
    let mut can = vec![
        chord_link::protocol::FRAME_REPAIR,
        chord_link::protocol::WATCH_HELD,
        chord_link::protocol::CREATE_PROJECT,
        HISTORY_BY_ACCOUNT,
        HISTORY_PARTS,
        chord_link::protocol::PHONE_APPROVALS,
        chord_link::protocol::PHONE_COMPOSER,
        chord_link::protocol::PHONE_COMMANDS,
        chord_link::protocol::PHONE_START,
        chord_link::protocol::PHONE_MAKE_PROJECTS,
        chord_link::protocol::PHONE_OPEN_FOLDERS,
        chord_link::protocol::PHONE_PRESENTATIONS,
        chord_link::protocol::PRESENTATION_EVENTS,
        chord_link::protocol::PHONE_PRESENTED_LARGE_PARTS,
        chord_link::protocol::PHONE_PRESENTED_UTF8,
        chord_link::protocol::NOTIFICATIONS,
        chord_link::protocol::NOTIFICATION_REFRESH,
    ];
    if conduct {
        can.push(chord_link::protocol::CONDUCT_QUESTIONS);
    }
    if !phone {
        can.push("cloneRepository");
    }
    match pick(ours, p.protocol) {
        Ok(protocol) => Ok(json!({
            "protocol": protocol,
            "version": version,
            "resumed": false,
            "can": can,
            "composerHarnesses": core.harnesses().iter().map(|h| json!({
                "id": h.id, "modes": h.modes, "readsOnly": h.reads_only,
                "compact": h.caps.compacts_when_asked,
            })).collect::<Vec<_>>(),
        })),
        Err(behind) => Err(refusal(version, ours, p.protocol, behind)),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpawnParams {
    agent: String,
    project: PathBuf,
    #[serde(default)]
    cwd: Option<PathBuf>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    /// The mode it goes no further than where it names none.
    #[serde(default)]
    most_mode: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    config_dir: Option<String>,
    /// The Codex profile a Codex session runs under, by name.
    #[serde(default)]
    profile: Option<String>,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    start_only: bool,
    #[serde(default)]
    afresh: bool,
    #[serde(default)]
    compact_at: Option<u64>,
    #[serde(default)]
    cache_ttl: Option<String>,
    /// The user agreed to bring back what a conversation held at the point
    /// it went back to left out.
    #[serde(default)]
    bring_back: bool,
    /// The agent session id of the session that started this one.
    #[serde(default)]
    starter: Option<String>,
    /// The conductor asks about folder trust before this terminal starts.
    #[serde(default)]
    delegated: bool,
    /// Whether `cwd` is a worktree the window had made for this session.
    #[serde(default)]
    made_worktree: bool,
    /// The request of the plugin's start the user allowed, for a session a
    /// plugin asked for.
    #[serde(default)]
    plugin_start: Option<String>,
    /// The agent's id of the session this one goes on from the notes of,
    /// for the plugins.
    #[serde(default)]
    continues: Option<String>,
    /// What the session's row reads as in the window, for the plugins.
    #[serde(default)]
    name: Option<String>,
    /// The harness's own agent the session runs as, by name, for a harness
    /// that runs its agents as themselves.
    #[serde(default)]
    harness_agent: Option<String>,
    /// The agent's own settings the session starts on, by key.
    #[serde(default)]
    agent_settings: crate::integrated::AgentValues,
    cols: u16,
    rows: u16,
    /// What the window says of the terminal, for a window that did not
    /// start it.
    #[serde(default)]
    about: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IntegratedStartParams {
    briefing: Option<crate::briefings::Briefing>,
    policy: Option<crate::conversation_policy::Selection>,
    agent: String,
    project: PathBuf,
    #[serde(default)]
    cwd: Option<PathBuf>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    /// The mode it goes no further than where it names none.
    #[serde(default)]
    most_mode: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    config_dir: Option<String>,
    /// The Codex profile a Codex session runs under, by name.
    #[serde(default)]
    profile: Option<String>,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    start_only: bool,
    #[serde(default)]
    afresh: bool,
    #[serde(default)]
    compact_at: Option<u64>,
    #[serde(default)]
    cache_ttl: Option<String>,
    /// Whether the session reads only. None leaves it to the run the
    /// session is a member of.
    #[serde(default)]
    reads_only: Option<bool>,
    /// The agent session id of the session that started this one.
    #[serde(default)]
    starter: Option<String>,
    /// Whether `cwd` is a worktree the window had made for this session.
    #[serde(default)]
    made_worktree: bool,
    /// The request of the plugin's start the user allowed, for a session a
    /// plugin asked for.
    #[serde(default)]
    plugin_start: Option<String>,
    /// The agent's id of the session this one goes on from the notes of,
    /// for the plugins.
    #[serde(default)]
    continues: Option<String>,
    /// What the session's row reads as in the window, for the plugins.
    #[serde(default)]
    name: Option<String>,
    /// The harness's own agent the session runs as, by name, for a harness
    /// that runs its agents as themselves.
    #[serde(default)]
    harness_agent: Option<String>,
    /// The team a lead is started with, by name.
    #[serde(default)]
    team: Option<String>,
    /// Whether the lead is started again leading `team`, as its row says.
    #[serde(default)]
    again: bool,
    /// Whether the lead takes `team` up partway through its conversation.
    #[serde(default)]
    from_here: bool,
    /// Which of `model` and `effort` are the user's last choice for the
    /// agent rather than picked for this session.
    #[serde(default)]
    last_chosen: crate::api::LastChosen,
    /// The agent's own settings the session starts on, by key.
    #[serde(default)]
    agent_settings: crate::integrated::AgentValues,
    /// What the session that asked for this one says of it, for a session
    /// the start tool starts.
    #[serde(default)]
    joining: Option<crate::run::Joining>,
    /// The context past which a Claude Code session is told to bring its
    /// notes up to date and end its turn.
    #[serde(default)]
    wrap_up_at: Option<u64>,
    /// The whole account the session runs under: each harness's
    /// directory.
    #[serde(default)]
    account: Option<crate::account::Dirs>,
    /// What the window says of the session, for a window that did not
    /// start it.
    #[serde(default)]
    about: Value,
    /// The running session whose conversation the new one forks, and the
    /// message it forks before.
    #[serde(default)]
    fork: Option<crate::api::ForkFrom>,
    /// For a fork nothing was said in yet, started again, where it was
    /// forked from.
    #[serde(default)]
    forked: Option<crate::api::UnsaidFork>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountLimitsParams {
    agent: String,
    #[serde(default)]
    config_dir: Option<String>,
    #[serde(default)]
    read: bool,
    #[serde(default)]
    worked: bool,
    #[serde(default)]
    since: Option<u64>,
    #[serde(default)]
    turn_ends: Option<u64>,
    /// The id of the window's run, which the count belongs to.
    #[serde(default)]
    turn_run: Option<String>,
    /// Answer where the account's reads stand beside its figures.
    #[serde(default)]
    state: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefreshLimitsParams {
    agent: String,
    #[serde(default)]
    config_dir: Option<String>,
    #[serde(default)]
    turn_ends: Option<u64>,
    /// The id of the window's run, which the count belongs to.
    #[serde(default)]
    turn_run: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IntegratedHistoryParams {
    agent: String,
    project: PathBuf,
    #[serde(default)]
    cwd: Option<PathBuf>,
    session: String,
    #[serde(default)]
    config_dir: Option<String>,
    /// The name of the account whose directory holds the history, for a
    /// client that knows the session only by its row; a `configDir` wins.
    #[serde(default)]
    account: Option<String>,
    /// The images are sent apart, each with a ref `history_images` takes.
    #[serde(default)]
    images_apart: bool,
    #[serde(default)]
    part: Option<crate::history_part::Read>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryImagesParams {
    agent: String,
    project: PathBuf,
    #[serde(default)]
    cwd: Option<PathBuf>,
    session: String,
    #[serde(default)]
    config_dir: Option<String>,
    /// The name of the account whose directory holds the history; a
    /// `configDir` wins.
    #[serde(default)]
    account: Option<String>,
    refs: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HarnessModelsParams {
    agent: String,
    project: PathBuf,
    #[serde(default)]
    config_dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HarnessProfilesParams {
    agent: String,
    #[serde(default)]
    config_dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountsHereParams {
    agent: String,
    #[serde(default)]
    accounts: std::collections::BTreeMap<String, Dirs>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstalledAgentsParams {
    project: PathBuf,
    #[serde(default)]
    account: Dirs,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwitchesParams {
    notes_on: bool,
    agents_on: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettleRowParams {
    agent: String,
    project: PathBuf,
    session: String,
    by_hand: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoingOnParams {
    agent: String,
    project: PathBuf,
    #[serde(default)]
    cwd: Option<PathBuf>,
    session: String,
    #[serde(default)]
    config_dir: Option<String>,
    token: String,
    #[serde(default)]
    always: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageLogParams {
    token: String,
    entry: serde_json::Map<String, Value>,
    #[serde(default)]
    transcript: Option<UsageTranscriptParams>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageTranscriptParams {
    agent: String,
    project: PathBuf,
    #[serde(default)]
    cwd: Option<PathBuf>,
    session: String,
    #[serde(default)]
    config_dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignInParams {
    id: String,
    agent: String,
    #[serde(default)]
    config_dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IntegratedTrustParams {
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    move_from: Option<crate::account_here::MoveFrom>,
    expected: Option<PathBuf>,
    agent: String,
    project: PathBuf,
    #[serde(default)]
    cwd: Option<PathBuf>,
    #[serde(default)]
    config_dir: Option<String>,
}

#[derive(Deserialize)]
struct IntegratedSendParams {
    #[serde(rename = "userRequest")]
    user_request: Option<String>,
    #[serde(default)]
    sender: Option<Value>,
    id: String,
    message: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    images: Vec<crate::integrated::Image>,
    #[serde(default)]
    answering: Vec<String>,
    /// When the message was written, in milliseconds, by the device's
    /// clock. Absent from one that predates it.
    #[serde(default)]
    written: Option<u64>,
    /// What the account knows the message by, for one the phone leaves in
    /// the account's mailbox too.
    #[serde(default)]
    signed: Option<crate::taken::Signed>,
    /// The message the phone wrote before it, where that may still wait on
    /// its way to the agent.
    #[serde(default)]
    after: Option<String>,
}

#[derive(Deserialize)]
struct IntegratedTakenParams {
    token: String,
    messages: Vec<String>,
}

#[derive(Deserialize)]
struct IntegratedWithdrawParams {
    id: String,
    message: String,
    /// The message's session and what the account knows the message by, for
    /// one its phone leaves in the account's mailbox too.
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    signed: Option<crate::taken::Signed>,
}

#[derive(Deserialize)]
struct IntegratedRunParams {
    id: String,
    command: String,
    text: String,
    /// A peer that predates it sends none: the command counts as typed.
    #[serde(default)]
    offered: bool,
}

#[derive(Deserialize)]
struct IntegratedCommandParams {
    id: String,
    command: String,
}

#[derive(Deserialize)]
struct IntegratedRewindParams {
    id: String,
    message: String,
    #[serde(default)]
    conversation: bool,
    /// The files the user was shown, to put back; none leaves them.
    #[serde(default)]
    files: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct IntegratedReviewParams {
    id: String,
    target: crate::integrated::ReviewTarget,
}

#[derive(Deserialize)]
struct IntegratedCompactParams {
    id: String,
    #[serde(default)]
    instructions: Option<String>,
}

#[derive(Deserialize)]
struct IntegratedMcpAppParams {
    id: String,
    token: String,
    action: Value,
}

#[derive(Deserialize)]
struct IntegratedSignInParams {
    id: String,
    server: String,
}

#[derive(Deserialize)]
struct IntegratedAnswerParams {
    id: String,
    request: String,
    choice: crate::integrated::Choice,
    #[serde(default)]
    message: Option<String>,
    #[serde(flatten)]
    put: AnswerPutParams,
}

/// The one time its request was put that an answer is for, from a device
/// that names it.
#[derive(Deserialize)]
struct AnswerPutParams {
    #[serde(default)]
    mark: Option<String>,
    /// The answer's id and what the account knows it by, for one its phone
    /// leaves in the account's mailbox too.
    #[serde(default)]
    answer: Option<String>,
    #[serde(default)]
    signed: Option<crate::taken::Signed>,
}

impl AnswerPutParams {
    fn of<'a>(
        &'a self,
        request: &'a str,
        given: crate::integrated::Given<'a>,
    ) -> Option<crate::api::answers::Sent<'a>> {
        Some(crate::api::answers::Sent {
            request,
            given,
            mark: self.mark.as_deref()?,
            signed: self.answer.as_deref().zip(self.signed.as_ref()),
        })
    }
}

#[derive(Deserialize)]
struct IntegratedReplyParams {
    id: String,
    request: String,
    answers: Option<Vec<Vec<String>>>,
    #[serde(flatten)]
    put: AnswerPutParams,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IntegratedConfigureParams {
    policy: Option<crate::conversation_policy::Policy>,
    id: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    reads_only: Option<bool>,
    /// The agent's own settings to change, by key.
    #[serde(default)]
    agent: crate::integrated::AgentValues,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShellParams {
    project: PathBuf,
    cols: u16,
    rows: u16,
    /// What the window says of the shell, for a window that did not
    /// start it.
    #[serde(default)]
    about: Value,
}

/// A session's notes, by its token.
#[derive(Deserialize)]
struct NotesParams {
    token: String,
    #[serde(default)]
    page: bool,
}

#[derive(Deserialize)]
struct RunParams {
    token: String,
}

#[derive(Deserialize)]
struct ReviewParams {
    token: String,
    #[serde(default)]
    held: bool,
    #[serde(default)]
    retry: bool,
}

#[derive(Deserialize)]
struct TeamCheckParams {
    draft: Value,
    #[serde(default)]
    editing: Option<String>,
    #[serde(default)]
    folders: Vec<PathBuf>,
}

#[derive(Deserialize)]
struct RunAllowRoundParams {
    token: String,
    gate: i64,
    /// What the window showed of the run when the user allowed the round,
    /// checked as a waiver's is; see [`crate::run::allow_round`].
    #[serde(default)]
    seen: crate::run::Seen,
}

#[derive(Deserialize)]
struct RunWaiveParams {
    token: String,
    gate: i64,
    reason: String,
    /// What the window showed of the run when the user was asked why. A
    /// window that sends none names no folder, and its waiver is refused;
    /// see [`crate::run::waive`] for what else is checked.
    #[serde(default)]
    seen: crate::run::Seen,
}

#[derive(Deserialize)]
struct MediaFilesParams {
    files: Vec<String>,
}

#[derive(Deserialize)]
struct MediaKeepParams {
    files: Vec<String>,
    project: PathBuf,
}

#[derive(Deserialize)]
struct NotesForgetParams {
    tokens: Vec<String>,
}

/// An endpoint or a bridge, and an endpoint's key: left out it stays as it
/// is, and null removes it.
#[derive(Deserialize)]
struct ReviewerServiceParams {
    #[serde(default)]
    id: Option<String>,
    service: Value,
    #[serde(default, deserialize_with = "present")]
    key: Option<Value>,
}

impl ReviewerServiceParams {
    fn key(&mut self) -> Result<crate::reviewer::services::KeyChange, String> {
        crate::reviewer::services::KeyChange::read(self.key.take())
    }
}

#[derive(Deserialize)]
struct ReviewerServiceIdParams {
    id: String,
}

/// A field that is there, null too.
fn present<'de, D: serde::Deserializer<'de>>(value: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(value).map(Some)
}

/// Parameters that may hold a key, which the reason for refusing them does
/// not quote.
fn reviewer_params<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, String> {
    serde_json::from_value(params).map_err(|_| "bad reviewer parameters".into())
}

/// The user's answer to a secret ask: the value, or none where they did
/// not give it.
#[derive(Deserialize)]
struct SecretGiveParams {
    id: String,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Deserialize)]
struct SecretForgetParams {
    session: String,
    name: String,
}

#[derive(Deserialize)]
struct SecretSwapParams {
    session: String,
    text: String,
}

#[derive(Deserialize)]
struct PathParams {
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageFileParams {
    page: PathBuf,
    file: String,
    from: Option<u64>,
    to: Option<u64>,
}

#[derive(Deserialize)]
struct PageAnyhowParams {
    page: PathBuf,
    root: Option<PathBuf>,
}

#[derive(Deserialize)]
struct PageFileAnyhowParams {
    page: PathBuf,
    root: Option<PathBuf>,
    file: String,
    from: Option<u64>,
    to: Option<u64>,
}

#[derive(Deserialize)]
struct DocumentImageParams {
    root: PathBuf,
    document: String,
    file: String,
}

/// A call's answer, however it is named: the conductor's tools and the
/// browser's both answer through the one underlying method, which just
/// writes where the tool server named `id` waits.
#[derive(Deserialize)]
struct AnswerParams {
    id: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
struct WorkPackParams {
    checkout: PathBuf,
}

#[derive(Deserialize)]
struct WorkPieceParams {
    pack: String,
    #[serde(default)]
    from: u64,
}

#[derive(Deserialize)]
struct WorkWriteParams {
    #[serde(default)]
    pack: Option<String>,
    data: String,
}

#[derive(Deserialize)]
struct WorkTakeParams {
    into: PathBuf,
    #[serde(flatten)]
    take: crate::take_work::Take,
}

#[derive(Deserialize)]
struct WorktreeParams {
    project: PathBuf,
    name: String,
    #[serde(default)]
    accounts: Vec<Dirs>,
}

/// The worktrees asked for by name, or every one when it names none, as an
/// older window asks.
#[derive(Deserialize)]
struct WorktreesParams {
    project: PathBuf,
    #[serde(default)]
    names: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct SelectionParams {
    selection: Option<crate::selection::Selection>,
}

#[derive(Deserialize)]
struct SessionStoreHandOverParams {
    held: crate::session_store::SessionData,
}

#[derive(Deserialize)]
struct SessionStoreUpdateParams {
    change: crate::session_store::Change,
    #[serde(default, rename = "baseVersion")]
    base_version: Option<u64>,
}

/// A request about a conversation's goal: the conversation, the harness it
/// runs on and the integrated session running it, where one is, with the
/// objective and budget a set gives, and the setting of the goal a clear,
/// pause or resume is for.
#[derive(Deserialize)]
struct GoalParams {
    conversation: String,
    harness: String,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    generation: Option<String>,
    #[serde(default)]
    objective: String,
    #[serde(default)]
    budget: Option<u64>,
}

impl GoalParams {
    /// The setting of the goal a request about an existing goal is for.
    fn generation(&self) -> Result<&str, String> {
        self.generation
            .as_deref()
            .ok_or_else(|| "name the setting of the goal the request is for".to_string())
    }
}

/// A project and the user's accounts, for what is written into each
/// account's agent state for the project.
#[derive(Deserialize)]
struct HookParams {
    project: PathBuf,
    #[serde(default)]
    accounts: Vec<Dirs>,
}

#[derive(Deserialize)]
struct HookManyParams {
    projects: Vec<PathBuf>,
    #[serde(default)]
    accounts: Vec<Dirs>,
}

#[derive(Deserialize)]
struct RootParams {
    root: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TreeParams {
    root: PathBuf,
    status_since: Option<u64>,
    files_since: Option<u64>,
    #[serde(default)]
    all: bool,
}

#[derive(Deserialize)]
struct ShownParams {
    #[serde(default)]
    files: Vec<PathBuf>,
}

#[derive(Deserialize)]
struct IdParams {
    id: String,
}

#[derive(Deserialize)]
struct TokenParams {
    token: String,
}

#[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
#[derive(Deserialize)]
struct MoveBackParams {
    token: String,
    /// The claim it was sent under.
    claim: String,
}

#[derive(Deserialize)]
struct SeenParams {
    token: String,
    turn: Option<u64>,
    #[serde(default)]
    requests: Vec<String>,
}
#[derive(Deserialize)]
struct OpenParams {
    #[serde(default)]
    snapshot: bool,
    token: String,
    open: bool,
}
#[derive(Deserialize)]
struct StopChild {
    project: String,
    conversation: String,
    starter: String,
}
#[derive(Deserialize)]
struct ReadParams {
    token: String,
    /// When the last turn the reader saw was, in milliseconds.
    #[serde(default)]
    turn: Option<u64>,
}

#[derive(Deserialize)]
struct ProcessParams {
    id: String,
    pid: u32,
}

#[derive(Deserialize)]
struct PluginAddParams {
    location: String,
    reference: Option<String>,
}

#[derive(Deserialize)]
struct PluginEnableParams {
    id: String,
    name: String,
    on: bool,
}

#[derive(Deserialize)]
struct PluginProjectsParams {
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct PluginPalettePickParams {
    source: String,
    plugin: String,
    command: String,
    project: String,
    /// The token of the session on screen, when it is the project's.
    #[serde(default)]
    session: Option<String>,
}

#[derive(Deserialize)]
struct PluginActionParams {
    source: String,
    plugin: String,
    section: String,
    action: String,
    #[serde(default)]
    row: Option<String>,
    #[serde(default)]
    input: Value,
    project: String,
    /// The token of the session whose rows the action is on.
    #[serde(default)]
    session: Option<String>,
}

#[derive(Deserialize)]
struct PluginViewMessageParams {
    source: String,
    plugin: String,
    project: String,
    #[serde(default)]
    payload: Value,
    /// The message came of the user's click or key on the page.
    #[serde(default)]
    acted: bool,
}

#[derive(Deserialize)]
struct PluginSentParams {
    request: String,
    outcome: String,
}

#[derive(Deserialize)]
struct PluginSessionsToldParams {
    project: String,
    sessions: Vec<crate::plugins::SessionNews>,
}

#[derive(Deserialize)]
struct PluginStartSettledParams {
    request: String,
    started: bool,
}

#[derive(Deserialize)]
struct AgentParams {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionsParams {
    project: PathBuf,
    agent: String,
    #[serde(default)]
    config_dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionsManyParams {
    #[serde(default)]
    checked: bool,
    projects: Vec<PathBuf>,
    agent: String,
    #[serde(default)]
    config_dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TitleParams {
    agent: String,
    id: String,
    #[serde(default)]
    config_dir: Option<String>,
}

#[derive(Deserialize)]
struct GrepParams {
    root: PathBuf,
    query: String,
    scope: String,
}

#[derive(Deserialize)]
struct FileParams {
    root: PathBuf,
    file: String,
}

#[derive(Deserialize)]
struct RangeParams {
    root: PathBuf,
    range: crate::git::Range,
}

#[derive(Deserialize)]
struct RangeFileParams {
    root: PathBuf,
    range: crate::git::Range,
    file: String,
}

#[derive(Deserialize)]
struct FileWriteParams {
    root: PathBuf,
    file: String,
    text: String,
    #[serde(default)]
    stamp: Option<String>,
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize)]
struct CopyFileParams {
    from: PathBuf,
    to: PathBuf,
}

#[derive(Deserialize)]
struct RenameParams {
    root: PathBuf,
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct TreePathParams {
    root: PathBuf,
    path: String,
}

#[derive(Deserialize)]
struct WriteParams {
    id: String,
    data: String,
}

#[derive(Deserialize)]
struct ResizeParams {
    id: String,
    cols: u16,
    rows: u16,
}

#[derive(Deserialize)]
struct CreateProjectParams {
    path: String,
    name: String,
}

#[derive(Deserialize)]
struct DirsParams {
    #[serde(default)]
    path: String,
}

/// Fields the phone needs to draw the list and address a run.
fn phone_row(row: &crate::sessions_held::HeldRow) -> Value {
    let mut summary = json!({
        "token": row.token,
        "project": row.project,
        "title": row.title,
        "harness": row.harness,
        "starter": row.starter,
        "started": row.started,
        "lastTurn": row.last_turn,
        "running": row.running,
        "run": row.run,
        "terminal": row.terminal,
        "unread": row.unread,
        "earlier": row.earlier.then_some(true),
        "inactive": row.inactive,
        "waits": row.waits,
        "waitsFor": row.waits_for,
        "teamRun": row.team_run,
        "historyByToken": row.conversation.is_some()
    });
    if !row.conduct.is_empty() {
        summary["conduct"] = json!(row.conduct);
    }
    summary
        .as_object_mut()
        .unwrap()
        .retain(|_, value| !value.is_null());
    summary
}

/// The phone resolves transcript locations only when reading a conversation.
/// The token belongs to a row this machine currently holds.
fn history_params(core: &Core, mut params: Value) -> Result<Value, String> {
    let Some(token) = params.get("heldToken").and_then(Value::as_str) else {
        return Ok(params);
    };
    let row = core
        .sessions_held()
        .into_iter()
        .find(|row| row.token == token)
        .ok_or("That session is no longer listed.")?;
    params["agent"] = json!(row.harness);
    params["project"] = json!(row.project);
    params["cwd"] = json!(row.cwd);
    params["account"] = json!(row.harness_account);
    params["configDir"] = Value::Null;
    params["session"] = json!(row
        .conversation
        .ok_or("The session has no conversation to read.")?);
    Ok(params)
}

/// The directory a history is read from: the one given, else the named
/// account's for the harness.
fn history_dir(
    core: &Core,
    agent: &str,
    config_dir: Option<String>,
    account: Option<&str>,
) -> Result<Option<String>, String> {
    match (config_dir, account) {
        (None, Some(account)) => core.account_dir(account, agent),
        (given, _) => Ok(given),
    }
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, String> {
    serde_json::from_value(params).map_err(|e| format!("bad parameters: {e}"))
}

fn value<T: Serialize>(result: T) -> Result<Value, String> {
    serde_json::to_value(result).map_err(|e| format!("could not encode the result: {e}"))
}

/// A manifest's file, whether to turn it on, and the hash its listing
/// gave, which turning it on needs.
#[derive(Debug, Deserialize)]
pub struct ManifestSwitchParams {
    pub file: String,
    pub on: bool,
    #[serde(default)]
    pub hash: Option<String>,
}

/// A manifest's file to remove, and the hash its listing gave.
#[derive(Debug, Deserialize)]
pub struct ManifestRemoveParams {
    pub file: String,
    pub hash: String,
}

/// A manifest an agent asked to save, as its keys, the file a change
/// replaces, and the day it is written on.
#[derive(Debug, Deserialize)]
pub struct ManifestCheckParams {
    pub fields: Value,
    #[serde(default)]
    pub replaces: Option<String>,
    pub today: String,
}

/// A checked manifest to write: its file, its text and the hash of it, and
/// for a change the hash of the file it replaces.
#[derive(Debug, Deserialize)]
pub struct ManifestWriteParams {
    pub file: String,
    pub text: String,
    pub hash: String,
    #[serde(default)]
    pub previous: Option<String>,
}

/// A written manifest to take back: its file, the hash of what was
/// written, and the text it had before, for a change.
#[derive(Debug, Deserialize)]
pub struct ManifestUndoParams {
    pub file: String,
    pub hash: String,
    #[serde(default)]
    pub previous: Option<String>,
}

/// Runs one request against the core, with no client as its caller. A
/// pty started here gets its output from `make_output`, given the new
/// pty's id.
pub fn dispatch(
    core: &Core,
    method: &str,
    params: Value,
    make_output: impl FnOnce(&str) -> Output,
) -> Result<Value, String> {
    dispatch_by(core, method, params, None, make_output)
}

/// Runs one request against the core as [`dispatch`] does, with `by` as
/// its caller: the client of a daemon that asked, which the events of what
/// it does name.
pub fn dispatch_by(
    core: &Core,
    method: &str,
    params: Value,
    by: Option<crate::caller::By>,
    make_output: impl FnOnce(&str) -> Output,
) -> Result<Value, String> {
    crate::caller::acting(by, || run(core, method, params, make_output))
}

/// Run ids are unique within a process. A restarted host can reuse them.
#[derive(Serialize, Deserialize)]
struct StopPreview {
    run: String,
    integrated: Vec<String>,
    agents: Vec<String>,
    terminals: Vec<String>,
}

impl StopPreview {
    fn here(core: &Core) -> Self {
        static RUN: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(|| uuid::Uuid::new_v4().to_string());
        let mut preview = Self {
            run: RUN.clone(),
            integrated: core
                .integrated_standings()
                .into_iter()
                .map(|s| s.id)
                .collect(),
            agents: Vec::new(),
            terminals: Vec::new(),
        };
        for pty in core.pty_standings() {
            if pty.shell {
                preview.terminals.push(pty.id);
            } else {
                preview.agents.push(pty.id);
            }
        }
        preview
    }

    /// A quit can only name runs this client started. Check the current
    /// run, since a conversation can be resumed by another computer.
    fn leaving(&mut self, core: &Core, selection: Option<&Self>) {
        let client = crate::caller::current()
            .map(|by| by.client)
            .filter(|id| !id.is_empty());
        let ours = |id: &String| {
            client.as_ref().is_some_and(|client| {
                core.started_entry(id)
                    .and_then(|entry| entry.started_by)
                    .is_some_and(|by| by.client == *client)
            })
        };
        self.integrated.retain(|id| {
            ours(id)
                && selection.is_none_or(|seen| seen.integrated.contains(id))
                && crate::integrated::standing(&core.integrated, id)
                    .is_ok_and(|(state, _)| state != crate::integrated::SessionState::Idle)
        });
        self.agents
            .retain(|id| ours(id) && selection.is_none_or(|seen| seen.agents.contains(id)));
        self.terminals
            .retain(|id| ours(id) && selection.is_none_or(|seen| seen.terminals.contains(id)));
    }

    fn covers(&self, now: &Self) -> bool {
        self.run == now.run
            && now.integrated.iter().all(|id| self.integrated.contains(id))
            && now.agents.iter().all(|id| self.agents.contains(id))
            && now.terminals.iter().all(|id| self.terminals.contains(id))
    }
}

fn run(
    core: &Core,
    method: &str,
    params: Value,
    make_output: impl FnOnce(&str) -> Output,
) -> Result<Value, String> {
    #[cfg(test)]
    if method == "relay_test_history" {
        let mut answer: Value =
            serde_json::from_str(&chord_link::relay::fake_broker::large_history()).unwrap();
        return Ok(answer["result"].take());
    }
    match method {
        "hello" => hello(core, params),
        "ping" => Ok(json!({ "version": env!("CARGO_PKG_VERSION") })),
        "home" => Ok(json!(core
            .home()
            .map(|home| home.to_string_lossy().to_string()))),
        "agent_harnesses" => value(core.harnesses()),
        "agent_detect" => {
            let p: AgentParams = parse(params)?;
            value(core.detect(&p.id)?)
        }
        "manifest_harnesses" => value(core.manifest_harnesses()?),
        "manifest_folder" => value(core.manifest_folder()?),
        "manifest_harness_set" => {
            let p: ManifestSwitchParams = parse(params)?;
            value(core.manifest_harness_set(&p.file, p.on, p.hash.as_deref())?)
        }
        "manifest_harness_remove" => {
            let p: ManifestRemoveParams = parse(params)?;
            value(core.manifest_harness_remove(&p.file, &p.hash)?)
        }
        "manifest_check" => {
            let p: ManifestCheckParams = parse(params)?;
            value(core.manifest_check(&p.fields, p.replaces.as_deref(), &p.today)?)
        }
        "manifest_write" => {
            let p: ManifestWriteParams = parse(params)?;
            value(core.manifest_write(&p.file, &p.text, &p.hash, p.previous.as_deref())?)
        }
        "manifest_undo" => {
            let p: ManifestUndoParams = parse(params)?;
            value(core.manifest_undo(&p.file, &p.hash, p.previous.as_deref())?)
        }
        "setup_checks" => {
            let fresh = params
                .get("fresh")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            value(core.setup_checks(fresh)?)
        }
        "pty_spawn" => {
            let p: SpawnParams = parse(params)?;
            let spawned = core.spawn(
                &p.agent,
                &p.project,
                p.cwd.as_deref(),
                p.session,
                p.token.as_deref(),
                p.prompt.as_deref(),
                p.model.as_deref(),
                p.mode.as_deref(),
                p.effort.as_deref(),
                p.config_dir.as_deref(),
                p.profile.as_deref(),
                p.instructions.as_deref(),
                p.start_only,
                p.afresh,
                p.compact_at,
                p.cache_ttl.as_deref(),
                p.bring_back,
                p.delegated,
                p.starter.as_deref(),
                p.made_worktree,
                p.plugin_start.as_deref(),
                p.continues.as_deref(),
                p.name.as_deref(),
                p.harness_agent.as_deref(),
                &p.agent_settings,
                crate::api::StartHold {
                    kept: None,
                    most: p.most_mode,
                    precaution: false,
                },
                p.cols,
                p.rows,
                make_output,
            )?;
            core.started("pty", &spawned.pty_id, p.about);
            value(spawned)
        }
        "integrated_start" => {
            crate::caller::computer_only(method)?;
            let p: IntegratedStartParams = parse(params)?;
            let fork = p
                .fork
                .map(crate::api::Forking::From)
                .or(p.forked.map(crate::api::Forking::Again));
            let started = core.integrated_start(
                p.briefing,
                &p.agent,
                &p.project,
                p.cwd.as_deref(),
                p.session,
                p.token.as_deref(),
                p.model.as_deref(),
                p.mode.as_deref(),
                p.effort.as_deref(),
                p.config_dir.as_deref(),
                p.profile.as_deref(),
                p.instructions.as_deref(),
                p.start_only,
                p.afresh,
                p.compact_at,
                p.cache_ttl.as_deref(),
                p.reads_only,
                p.starter.as_deref(),
                p.made_worktree,
                p.plugin_start.as_deref(),
                p.continues.as_deref(),
                p.name.as_deref(),
                p.team.as_deref(),
                p.again,
                p.from_here,
                p.last_chosen,
                p.joining,
                p.wrap_up_at,
                p.account,
                fork,
                p.harness_agent.as_deref(),
                p.agent_settings,
                p.policy,
                crate::api::StartHold {
                    kept: None,
                    most: p.most_mode,
                    precaution: false,
                },
            )?;
            core.started("integrated", &started.id, p.about);
            value(started)
        }
        "integrated_trust_status" => {
            let p: IntegratedTrustParams = parse(params)?;
            #[cfg(all(
                any(target_os = "macos", target_os = "windows", target_os = "linux"),
                not(target_env = "musl")
            ))]
            if let Some(source) = p.move_from {
                return source.trust_status(core, &p.agent, &p.project, p.config_dir.as_deref());
            }
            core.integrated_trust_status(
                &p.agent,
                p.cwd.as_deref().unwrap_or(&p.project),
                p.config_dir.as_deref(),
            )
        }
        "integrated_trust" => {
            let p: IntegratedTrustParams = parse(params)?;
            if crate::caller::current().is_some() && p.expected.is_none() {
                return Err("Remote trust requires the folder shown to the user".into());
            }
            core.integrated_trust(
                &p.agent,
                p.cwd.as_deref().unwrap_or(&p.project),
                p.config_dir.as_deref(),
                p.expected.as_deref(),
            )?;
            Ok(Value::Null)
        }
        "sign_in" => {
            let p: SignInParams = parse(params)?;
            let outcome = core.sign_in(&p.id, &p.agent, p.config_dir.as_deref())?;
            serde_json::to_value(outcome).map_err(|e| e.to_string())
        }
        "sign_in_cancel" => {
            let p: IdParams = parse(params)?;
            Ok(Value::Bool(core.sign_in_cancel(&p.id)))
        }
        "integrated_send" => {
            let p: IntegratedSendParams = parse(params)?;
            let request = p.user_request.as_deref().filter(|_| p.sender.is_none());
            core.integrated_take_in(
                &p.id,
                &p.message,
                &p.text,
                &p.images,
                &p.answering,
                crate::integrated::MessageSender::read(p.sender),
                p.written,
                p.signed.as_ref(),
                p.after.as_deref(),
                request,
            )?;
            Ok(Value::Null)
        }
        "integrated_taken" => {
            let p: IntegratedTakenParams = parse(params)?;
            value(core.integrated_taken(&p.token, &p.messages)?)
        }
        "integrated_interrupt" => {
            let p: IdParams = parse(params)?;
            core.integrated_interrupt(&p.id)?;
            Ok(Value::Null)
        }
        "integrated_send_now" => {
            let p: IdParams = parse(params)?;
            core.integrated_send_now(&p.id)
        }
        "integrated_withdraw" => {
            let p: IntegratedWithdrawParams = parse(params)?;
            match (&p.token, &p.signed) {
                (Some(token), Some(signed)) => {
                    core.integrated_take_back(&p.id, token, &p.message, signed)?;
                }
                _ => core.integrated_withdraw(&p.id, &p.message)?,
            }
            Ok(Value::Null)
        }
        "integrated_run" => {
            crate::caller::computer_only(method)?;
            let p: IntegratedRunParams = parse(params)?;
            core.integrated_run(&p.id, &p.command, &p.text, p.offered)?;
            Ok(Value::Null)
        }
        "integrated_stop_command" => {
            if crate::caller::computer_only(method).is_err() {
                core.run_device()?;
            }
            let p: IntegratedCommandParams = parse(params)?;
            core.integrated_stop_command(&p.id, &p.command)?;
            Ok(Value::Null)
        }
        "integrated_compact" => {
            let p: IntegratedCompactParams = parse(params)?;
            core.integrated_compact(&p.id, p.instructions.as_deref())?;
            Ok(Value::Null)
        }
        "integrated_review" => {
            let p: IntegratedReviewParams = parse(params)?;
            core.integrated_review(&p.id, p.target)?;
            Ok(Value::Null)
        }
        "integrated_mcp_app" => {
            let p: IntegratedMcpAppParams = parse(params)?;
            core.integrated_mcp_app(&p.id, p.token, p.action)
        }
        "integrated_sign_in" => {
            let p: IntegratedSignInParams = parse(params)?;
            Ok(Value::String(core.integrated_sign_in(&p.id, &p.server)?))
        }
        "integrated_answer" => {
            let p: IntegratedAnswerParams = parse(params)?;
            let given = crate::integrated::Given::Choice(p.choice, p.message.as_deref());
            match p.put.of(&p.request, given) {
                Some(sent) => core.integrated_answer_put(&p.id, &sent)?,
                None => {
                    core.integrated_answer(
                        &p.id,
                        &p.request,
                        p.choice,
                        p.message.as_deref(),
                        None,
                    )?;
                }
            }
            Ok(Value::Null)
        }
        "integrated_reply" => {
            let p: IntegratedReplyParams = parse(params)?;
            let given = crate::integrated::Given::Answers(p.answers.as_deref());
            match p.put.of(&p.request, given) {
                Some(sent) => core.integrated_answer_put(&p.id, &sent)?,
                None => core.integrated_reply(&p.id, &p.request, p.answers.as_deref(), None)?,
            }
            Ok(Value::Null)
        }
        "integrated_configure" => {
            let p: IntegratedConfigureParams = parse(params)?;
            value(core.integrated_configure(
                &p.id,
                p.model.as_deref(),
                p.mode.as_deref(),
                p.effort.as_deref(),
                p.reads_only,
                &p.agent,
                p.policy,
            )?)
        }
        "phone_command_offers" => core.phone_command_offers(parse(params)?),
        "phone_command_run" => core.phone_command_run(parse(params)?),
        "phone_command_state" => core.phone_command_state(parse(params)?),
        "integrated_snapshot" => {
            let p: IdParams = parse(params)?;
            let mut answer = value(core.integrated_snapshot(&p.id)?)?;
            if crate::caller::phone() {
                core.phone_snapshot(&p.id, &mut answer);
            }
            Ok(answer)
        }
        "switches" => {
            let p: SwitchesParams = parse(params)?;
            value(core.switches_set(p.notes_on, p.agents_on)?)
        }
        "going_on" => {
            let p: GoingOnParams = parse(params)?;
            value(core.taken_up(
                &p.agent,
                &p.project,
                p.cwd.as_deref(),
                &p.session,
                p.config_dir.as_deref(),
                &p.token,
                p.always,
            )?)
        }
        "settle_row" => {
            let p: SettleRowParams = parse(params)?;
            value(core.settle_row(&p.agent, &p.project, &p.session, p.by_hand)?)
        }
        "history_lineage" => {
            let p: IntegratedHistoryParams = parse(params)?;
            value(core.history_lineage(
                &p.agent,
                &p.project,
                p.cwd.as_deref(),
                &p.session,
                p.config_dir.as_deref(),
            )?)
        }
        "integrated_history" => {
            let token = params
                .get("heldToken")
                .and_then(Value::as_str)
                .filter(|_| {
                    crate::caller::phone()
                        && can(&params, chord_link::protocol::PHONE_PRESENTATIONS)
                })
                .map(str::to_owned);
            let linked = params["heldToken"].is_string() && can(&params, "historyContinuations");
            let mut p: IntegratedHistoryParams = parse(history_params(core, params)?)?;
            let config_dir = history_dir(core, &p.agent, p.config_dir, p.account.as_deref())?;
            if let Some(part) = p.part.take_if(|_| linked) {
                let presentations =
                    token.and_then(|token| crate::presentations::history(core, &token).ok());
                if part.before.is_none() {
                    let _ = core.history_lineage(
                        &p.agent,
                        &p.project,
                        p.cwd.as_deref(),
                        &p.session,
                        config_dir.as_deref(),
                    );
                }
                return crate::history_chain::read(
                    core,
                    &p.session,
                    part,
                    presentations,
                    |session| {
                        core.integrated_history_apart(
                            &p.agent,
                            &p.project,
                            p.cwd.as_deref(),
                            session,
                            config_dir.as_deref(),
                        )
                    },
                    |session| {
                        core.records(&core.registry(), &p.agent, config_dir.as_deref())
                            .is_some_and(|(records, ctx)| {
                                records.missing(&ctx, &p.project, p.cwd.as_deref(), session)
                            })
                    },
                );
            }
            let read = if p.images_apart || p.part.is_some() {
                Core::integrated_history_apart
            } else {
                Core::integrated_history
            };
            let history = read(
                core,
                &p.agent,
                &p.project,
                p.cwd.as_deref(),
                &p.session,
                config_dir.as_deref(),
            )?;
            let presentations = token
                .filter(|_| history.is_some())
                .and_then(|token| crate::presentations::history(core, &token).ok());
            match (history, p.part) {
                (Some(history), Some(part)) => {
                    crate::history_part::with_presentations(history, part, presentations)
                }
                (history, _) => {
                    let mut answer = value(history)?;
                    if let Some(rows) = presentations {
                        if answer.is_object() {
                            answer["presentations"] = rows;
                        }
                    }
                    Ok(answer)
                }
            }
        }
        "history_images" => {
            if params.get("picture").is_some() {
                return core.pictures.read(core, parse(params)?);
            }
            let held = params["heldToken"].is_string();
            let p: HistoryImagesParams = parse(history_params(core, params)?)?;
            let config_dir = history_dir(core, &p.agent, p.config_dir, p.account.as_deref())?;
            if held && p.refs.iter().any(|r| r.starts_with("chord:")) {
                return value(crate::history_chain::images(
                    core,
                    &p.session,
                    &p.refs,
                    |id, refs| {
                        core.history_images(
                            &p.agent,
                            &p.project,
                            p.cwd.as_deref(),
                            id,
                            config_dir.as_deref(),
                            refs,
                        )
                    },
                )?);
            }
            value(core.history_images(
                &p.agent,
                &p.project,
                p.cwd.as_deref(),
                &p.session,
                config_dir.as_deref(),
                &p.refs,
            )?)
        }
        "reviewer_status" => core.reviewer_status(
            reviewer_params::<Option<_>>(params.get("context").cloned().unwrap_or_default())?
                .unwrap_or_default(),
        ),
        "reviewer_configure" => {
            core.reviewer_configure(reviewer_params(
                params.get("change").cloned().unwrap_or_default(),
            )?)?;
            Ok(Value::Null)
        }
        "reviewer_routes" => value(core.reviewer_routes()?),
        "reviewer_get" => value(core.reviewer_get()?),
        "reviewer_set" => {
            let pin = parse(params.get("pin").ok_or("missing reviewer pin")?.clone())?;
            value(core.reviewer_set(pin)?)
        }
        "reviewer_services" => value(core.reviewer_services()?),
        "reviewer_service_add" => {
            let mut p: ReviewerServiceParams = reviewer_params(params)?;
            value(core.reviewer_service_add(p.service.take(), p.key()?)?)
        }
        "reviewer_service_change" => {
            let mut p: ReviewerServiceParams = reviewer_params(params)?;
            let id = p.id.take().ok_or("missing reviewer id")?;
            value(core.reviewer_service_change(&id, p.service.take(), p.key()?)?)
        }
        "reviewer_service_remove" => {
            let p: ReviewerServiceIdParams = parse(params)?;
            core.reviewer_service_remove(&p.id)?;
            Ok(Value::Null)
        }
        "harness_models" => {
            let p: HarnessModelsParams = parse(params)?;
            value(core.harness_models(&p.agent, &p.project, p.config_dir.as_deref())?)
        }
        "harness_profiles" => {
            let p: HarnessProfilesParams = parse(params)?;
            value(core.harness_profiles(&p.agent, p.config_dir.as_deref()))
        }
        "accounts_here" => {
            let p: AccountsHereParams = parse(params)?;
            value(core.accounts_here(&p.agent, &p.accounts))
        }
        "installed_agents" => {
            let p: InstalledAgentsParams = parse(params)?;
            value(core.installed_agents(&p.project, &p.account))
        }
        "integrated_rewind_points" => {
            let p: IdParams = parse(params)?;
            value(core.integrated_rewind_points(&p.id)?)
        }
        "integrated_rewind_preview" => {
            let p: IntegratedWithdrawParams = parse(params)?;
            value(core.integrated_rewind_preview(&p.id, &p.message)?)
        }
        "integrated_rewind" => {
            let p: IntegratedRewindParams = parse(params)?;
            let went =
                core.integrated_rewind(&p.id, &p.message, p.conversation, p.files.as_deref())?;
            // A session started again to go back runs on as the one it
            // replaces, as its start said of it.
            if let Some(again) = went.id.as_deref().filter(|again| *again != p.id) {
                if let Some(entry) = core.started_entry(&p.id) {
                    core.started("integrated", again, entry.about);
                }
            }
            value(went)
        }
        "integrated_held" => {
            let p: IntegratedHistoryParams = parse(params)?;
            value(core.integrated_held(
                &p.agent,
                &p.project,
                p.cwd.as_deref(),
                &p.session,
                p.config_dir.as_deref(),
            ))
        }
        "integrated_rewind_undo" => {
            let p: IdParams = parse(params)?;
            value(core.integrated_rewind_undo(&p.id)?)
        }
        "account_limits" => {
            let p: AccountLimitsParams = parse(params)?;
            if p.state {
                value(core.account_limits_told(
                    &p.agent,
                    p.config_dir.as_deref(),
                    p.read,
                    p.worked,
                    p.since,
                    crate::limits::Turns::told(p.turn_run, p.turn_ends),
                ))
            } else {
                value(core.account_limits(
                    &p.agent,
                    p.config_dir.as_deref(),
                    p.read,
                    p.worked,
                    p.since,
                    crate::limits::Turns::told(p.turn_run, p.turn_ends),
                ))
            }
        }
        "refresh_limits" => {
            let p: RefreshLimitsParams = parse(params)?;
            value(core.refresh_limits(
                &p.agent,
                p.config_dir.as_deref(),
                crate::limits::Turns::told(p.turn_run, p.turn_ends),
            ))
        }
        "integrated_stop" => {
            let p: IdParams = parse(params)?;
            core.integrated_stop(&p.id)?;
            Ok(Value::Null)
        }
        "running" => Ok(json!(core.running())),
        "session_hold" => {
            #[cfg(all(
                any(target_os = "macos", target_os = "windows", target_os = "linux"),
                not(target_env = "musl")
            ))]
            {
                if params["sessionTransfer"] != true {
                    return Err("The other machine needs a newer Chord.".into());
                }
                return value(core.session_hold(&parse(params)?)?);
            }
            #[allow(unreachable_code)]
            Err("This machine cannot hold a move.".into())
        }
        "session_move_back" => {
            #[cfg(all(
                any(target_os = "macos", target_os = "windows", target_os = "linux"),
                not(target_env = "musl")
            ))]
            {
                let p: MoveBackParams = parse(params)?;
                return value(core.move_back_of(&p.token, &p.claim)?);
            }
            #[allow(unreachable_code)]
            Err("This machine takes no sessions in.".into())
        }
        "session_take_in" => {
            #[cfg(all(
                any(target_os = "macos", target_os = "windows", target_os = "linux"),
                not(target_env = "musl")
            ))]
            {
                if params["sessionTransfer"] != true {
                    return Err("The other machine needs a newer Chord.".into());
                }
                return value(core.session_take_in(&parse(params)?)?);
            }
            #[allow(unreachable_code)]
            Err("This machine takes no sessions in.".into())
        }
        "sessions_held" => {
            if params["watchHeld"] == true {
                core.tell_sessions_held();
                let rows = core.sessions_held();
                return Ok(json!({"rows":core.phone_rows(&rows),"projects":core.projects_held()}));
            }
            let rows = core.sessions_held();
            let rows = if params["phoneList"] == true {
                let rows = core.phone_rows(&rows);
                json!(rows.iter().map(phone_row).collect::<Vec<_>>())
            } else if crate::caller::phone() {
                json!(core.phone_rows(&rows))
            } else {
                json!(rows)
            };
            let mut answer = json!({"rows":rows});
            if crate::caller::phone() {
                if let Ok(jobs) = core.phone_jobs() {
                    answer["projectJobs"] = jobs;
                }
            }
            #[cfg(all(
                any(target_os = "macos", target_os = "windows", target_os = "linux"),
                not(target_env = "musl")
            ))]
            if let Ok(account) = core.account() {
                let removed = account.removed_sessions();
                if !removed.is_empty() {
                    answer["removed"] = json!(removed);
                }
            }
            Ok(answer)
        }
        "phone_approvals" => core.phone_approvals(parse(params)?),
        "phone_approvals_allow_round" => core.phone_decide(parse(params)?, false),
        "phone_approvals_waive" => core.phone_decide(parse(params)?, true),
        "phone_project" => core.phone_project(params),
        "phone_projects" => core.phone_projects(),
        "browser_card" => {
            use base64::{engine::general_purpose::STANDARD, Engine};
            #[derive(Deserialize)]
            struct Card {
                token: String,
                title: String,
                address: String,
                source: String,
                picture: String,
            }
            let card: Card = parse(params)?;
            let bytes = STANDARD
                .decode(card.picture)
                .map_err(|_| "Invalid picture")?;
            core.present_browser(
                &card.token,
                &card.title,
                &card.address,
                &bytes,
                &format!("remote:{}", card.source),
            )?;
            Ok(Value::Null)
        }
        "phone_browser" => core.streams.pull(core, parse(params)?),
        "phone_presentation_follow" => crate::presentations::follow(core, parse(params)?),
        "phone_presentations" => crate::presentations::list(core, parse(params)?),
        "phone_presented_file" => core.presentations.read(core, parse(params)?),
        "phone_start" => core.phone_start(parse(params)?),
        "sessions_held_resume" => {
            let p: TokenParams = parse(params)?;
            value(core.sessions_held_resume(&p.token)?)
        }
        "sessions_held_unread" => {
            let p: TokenParams = parse(params)?;
            core.sessions_held_unread(&p.token)?;
            Ok(Value::Null)
        }
        "notification_choices_changed" => {
            if let Some(host) = &core.integrated.notifications {
                host.choices_changed();
            }
            Ok(Value::Null)
        }
        "sessions_held_seen" => {
            let p: SeenParams = parse(params)?;
            core.sessions_held_seen(&p.token, p.turn, &p.requests)?;
            Ok(Value::Null)
        }
        "sessions_held_open" => {
            let p: OpenParams = parse(params)?;
            core.sessions_held_open(&p.token, p.open, p.snapshot)
        }
        "stop_child" => {
            let p: StopChild = parse(params)?;
            value(core.stop_child(&p.project, &p.conversation, &p.starter)?)
        }
        "sessions_held_read" => {
            let p: ReadParams = parse(params)?;
            core.sessions_held_read(&p.token, p.turn)?;
            Ok(Value::Null)
        }
        "sessions_stop_checked" => {
            // The envelope cannot deserialize as a whole-machine confirmation
            // on a host that only understands project menu stops.
            let mut now = StopPreview::here(core);
            let confirmed: Option<StopPreview> = if let Some(selected) = params.get("leaving") {
                let seen: Option<StopPreview> = parse(selected.clone())?;
                // No run survives a host restart, even if a new id repeats.
                if seen.as_ref().is_some_and(|seen| seen.run != now.run) {
                    return Ok(Value::Null);
                }
                now.leaving(core, seen.as_ref());
                seen
            } else {
                parse(params)?
            };
            if !confirmed.is_some_and(|seen| seen.covers(&now)) {
                return value(now);
            }
            // A start during shutdown must not join either list.
            crate::integrated::stop_selected(&core.integrated, now.integrated);
            now.terminals.extend(now.agents);
            crate::pty::end(&core.sessions, &now.terminals, STOP_ALL_GRACE);
            Ok(Value::Null)
        }
        "sessions_stop_all" => {
            // Every agent and terminal this core runs, for a desktop that
            // asked to stop what runs on the machine.
            crate::integrated::stop_selected(&core.integrated, core.integrated.ids());
            core.end_reviews();
            core.pty_end_all(STOP_ALL_GRACE);
            Ok(Value::Null)
        }
        "pty_shell" => {
            let p: ShellParams = parse(params)?;
            let id = core.shell(&p.project, p.cols, p.rows, make_output)?;
            core.started("pty", &id, p.about);
            value(id)
        }
        "project_info" => {
            let p: PathParams = parse(params)?;
            value(core.project_info(&p.path)?)
        }
        "hook_status" => {
            let p: HookParams = parse(params)?;
            value(core.hook_status(&p.project, &p.accounts)?)
        }
        "hook_status_many" => {
            let p: HookManyParams = parse(params)?;
            value(core.hook_status_many(&p.projects, &p.accounts)?)
        }
        "hook_install" => {
            let p: HookParams = parse(params)?;
            value(core.hook_install(&p.project, &p.accounts)?)
        }
        "hook_uninstall" => {
            let p: HookParams = parse(params)?;
            value(core.hook_uninstall(&p.project, &p.accounts)?)
        }
        "sessions_list" => {
            let p: SessionsParams = parse(params)?;
            value(core.sessions_list(&p.project, &p.agent, p.config_dir.as_deref()))
        }
        "sessions_list_many" => {
            let p: SessionsManyParams = parse(params)?;
            let lists = core.sessions_list_many(&p.projects, &p.agent, p.config_dir.as_deref());
            if p.checked {
                value(serde_json::json!({ "listings": lists }))
            } else {
                // Older windows catch a non-list as an unread source. A
                // transport error instead becomes an empty list on old hosts.
                value(
                    lists
                        .into_iter()
                        .map(|list| match list {
                            crate::records::Listing::Complete { complete } => {
                                crate::records::Listing::Listed(complete)
                            }
                            other => other,
                        })
                        .collect::<Vec<_>>(),
                )
            }
        }
        "session_title" => {
            let p: TitleParams = parse(params)?;
            value(core.session_title(&p.agent, &p.id, p.config_dir.as_deref()))
        }
        "git_status" => {
            let p: RootParams = parse(params)?;
            value(core.git_status(&p.root)?)
        }
        "git_review_targets" => {
            let p: RootParams = parse(params)?;
            value(core.git_review_targets(&p.root)?)
        }
        "git_files" => {
            let p: RootParams = parse(params)?;
            value(core.git_files(&p.root)?)
        }
        "git_tree" => {
            let p: TreeParams = parse(params)?;
            value(core.git_tree(&p.root, p.status_since, p.files_since, p.all)?)
        }
        "git_grep" => {
            let p: GrepParams = parse(params)?;
            value(core.git_grep(&p.root, &p.query, &p.scope)?)
        }
        "git_diff" => {
            let p: FileParams = parse(params)?;
            value(core.git_diff(&p.root, &p.file)?)
        }
        "git_range_status" => {
            let p: RangeParams = parse(params)?;
            value(core.git_range_status(&p.root, &p.range)?)
        }
        "git_range_diff" => {
            let p: RangeFileParams = parse(params)?;
            value(core.git_range_diff(&p.root, &p.range, &p.file)?)
        }
        "git_content" => {
            let p: FileParams = parse(params)?;
            value(core.git_content(&p.root, &p.file)?)
        }
        "file_read" => {
            let p: FileParams = parse(params)?;
            value(core.file_read(&p.root, &p.file)?)
        }
        "file_write" => {
            let p: FileWriteParams = parse(params)?;
            value(core.file_write(&p.root, &p.file, &p.text, p.stamp.as_deref(), p.overwrite)?)
        }
        "path_rename" => {
            let p: RenameParams = parse(params)?;
            core.path_rename(&p.root, &p.from, &p.to)?;
            Ok(Value::Null)
        }
        "path_delete" => {
            let p: TreePathParams = parse(params)?;
            core.path_delete(&p.root, &p.path)?;
            Ok(Value::Null)
        }
        "git_watch" => {
            let p: RootParams = parse(params)?;
            core.git_watch(&p.root)?;
            Ok(Value::Null)
        }
        "git_unwatch" => {
            core.git_unwatch();
            Ok(Value::Null)
        }
        "watch_shown" => {
            let p: ShownParams = parse(params)?;
            core.watch_shown(&p.files);
            Ok(Value::Null)
        }
        "pty_write" => {
            let p: WriteParams = parse(params)?;
            core.pty_write(&p.id, p.data.as_bytes())?;
            Ok(Value::Null)
        }
        "pty_resize" => {
            let p: ResizeParams = parse(params)?;
            core.pty_resize(&p.id, p.cols, p.rows)?;
            Ok(Value::Null)
        }
        "pty_kill" => {
            let p: IdParams = parse(params)?;
            core.pty_kill(&p.id)?;
            Ok(Value::Null)
        }
        "pty_cwd" => {
            let p: IdParams = parse(params)?;
            value(core.pty_cwd(&p.id)?)
        }
        "pty_processes" => {
            let p: IdParams = parse(params)?;
            value(core.pty_processes(&p.id)?)
        }
        "pty_stop_process" => {
            let p: ProcessParams = parse(params)?;
            core.pty_stop_process(&p.id, p.pid)?;
            Ok(Value::Null)
        }
        "plugin_sources" => value(core.plugin_sources()?),
        "plugin_add" => {
            let p: PluginAddParams = parse(params)?;
            value(core.plugin_add(&p.location, p.reference.as_deref())?)
        }
        "plugin_fetch" => {
            let p: IdParams = parse(params)?;
            value(core.plugin_fetch(&p.id)?)
        }
        "plugin_remove" => {
            let p: IdParams = parse(params)?;
            core.plugin_remove(&p.id)?;
            Ok(Value::Null)
        }
        "plugin_check" => {
            let p: IdParams = parse(params)?;
            value(core.plugin_check(&p.id)?)
        }
        "plugin_update" => {
            let p: IdParams = parse(params)?;
            value(core.plugin_update(&p.id)?)
        }
        "plugin_enable" => {
            let p: PluginEnableParams = parse(params)?;
            value(core.plugin_enable(&p.id, &p.name, p.on)?)
        }
        "plugin_projects" => {
            crate::caller::computer_only(method)?;
            let p: PluginProjectsParams = parse(params)?;
            let client = crate::caller::connection();
            if client.is_none() && crate::caller::device().is_some() {
                return Err("Missing project connection.".into());
            }
            core.report_projects(client, p.paths)?;
            Ok(Value::Null)
        }
        "plugin_action" => {
            let p: PluginActionParams = parse(params)?;
            core.plugin_action(
                &p.source,
                &p.plugin,
                &p.section,
                &p.action,
                p.row.as_deref(),
                &p.input,
                &p.project,
                p.session.as_deref(),
            )?;
            Ok(Value::Null)
        }
        "plugin_palette_pick" => {
            let p: PluginPalettePickParams = parse(params)?;
            core.plugin_palette_pick(
                &p.source,
                &p.plugin,
                &p.command,
                &p.project,
                p.session.as_deref(),
            )?;
            Ok(Value::Null)
        }
        "plugin_view_message" => {
            let p: PluginViewMessageParams = parse(params)?;
            core.plugin_view_message(&p.source, &p.plugin, &p.project, &p.payload, p.acted)?;
            Ok(Value::Null)
        }
        "plugin_sent" => {
            let p: PluginSentParams = parse(params)?;
            core.plugin_sent(&p.request, &p.outcome)?;
            Ok(Value::Null)
        }
        "plugin_told" => {
            let p: PluginSentParams = parse(params)?;
            core.plugin_told(&p.request, &p.outcome)?;
            Ok(Value::Null)
        }
        "plugin_sessions_told" => {
            let p: PluginSessionsToldParams = parse(params)?;
            value(core.plugin_sessions_told(&p.project, &p.sessions)?)
        }
        "plugin_start_settled" => {
            let p: PluginStartSettledParams = parse(params)?;
            core.plugin_start_settled(&p.request, p.started)?;
            Ok(Value::Null)
        }
        "create_project" => {
            crate::caller::computer_only(method)?;
            let p: CreateProjectParams = parse(params)?;
            value(core.create_project(&p.path, &p.name)?)
        }
        "clone_repository" => {
            crate::caller::computer_only(method)?;
            crate::cloning::request(core, params)
        }
        "list_dirs" => {
            let p: DirsParams = parse(params)?;
            value(core.list_dirs(&p.path)?)
        }
        "notes_kept" => {
            let p: NotesParams = parse(params)?;
            value(core.notes_kept(&p.token, p.page)?)
        }
        "notes_briefing" => {
            let p: NotesParams = parse(params)?;
            value(core.notes_briefing(&p.token)?)
        }
        "notes_forget" => {
            let p: NotesForgetParams = parse(params)?;
            core.notes_forget(&p.tokens)?;
            Ok(Value::Null)
        }
        "session_login" => {
            let request: crate::account_logins::Request = parse(params)?;
            value(request.run(core)?)
        }
        "session_logins_capture" => {
            let accounts: std::collections::BTreeMap<String, crate::account::Dirs> = parse(params)?;
            core.capture_session_logins(&accounts)?;
            Ok(Value::Null)
        }
        "session_store_get" => {
            let mut stored = core.session_store_get()?;
            core.session_store()?.relay_history(&mut stored.data, true);
            value(stored)
        }
        "session_store_hand_over" => {
            let p: SessionStoreHandOverParams = parse(params)?;
            let mut stored = core.session_store_hand_over(p.held)?;
            core.session_store()?.relay_history(&mut stored.data, true);
            value(stored)
        }
        "session_store_update" => {
            let p: SessionStoreUpdateParams = parse(params)?;
            let mut outcome = core.session_store_update(&p.change, p.base_version)?;
            if let Some(data) = &mut outcome.data {
                core.session_store()?.relay_history(data, true);
            }
            value(outcome)
        }
        "goal_set" => {
            let p: GoalParams = parse(params)?;
            value(core.goal_set(
                &p.conversation,
                &p.harness,
                p.session.as_deref(),
                &p.objective,
                p.budget,
            )?)
        }
        "goal_clear" => {
            let p: GoalParams = parse(params)?;
            value(core.goal_clear(
                &p.conversation,
                &p.harness,
                p.session.as_deref(),
                p.generation()?,
            )?)
        }
        "goal_pause" => {
            let p: GoalParams = parse(params)?;
            value(core.goal_pause(
                &p.conversation,
                &p.harness,
                p.session.as_deref(),
                p.generation()?,
            )?)
        }
        "goal_resume" => {
            let p: GoalParams = parse(params)?;
            value(core.goal_resume(
                &p.conversation,
                &p.harness,
                p.session.as_deref(),
                p.generation()?,
            )?)
        }
        "goal_budget" => {
            let p: GoalParams = parse(params)?;
            value(core.goal_budget(
                &p.conversation,
                &p.harness,
                p.session.as_deref(),
                p.generation()?,
                p.budget,
            )?)
        }
        "run_end" => {
            let p: RunParams = parse(params)?;
            value(core.run_end(&p.token)?)
        }
        "teams_in_use" => value(core.teams_in_use()?),
        "team_check" => {
            let p: TeamCheckParams = parse(params)?;
            value(core.team_check(&p.draft, p.editing.as_deref(), &p.folders)?)
        }
        "review_next" => {
            let p: ReviewParams = parse(params)?;
            value(if p.held {
                core.review_hold(&p.token)?;
                None
            } else {
                if p.retry {
                    core.review_retry(&p.token)?
                } else {
                    core.review_next(&p.token)?
                }
            })
        }
        "run_state" => {
            let p: RunParams = parse(params)?;
            value(core.run_state(&p.token)?)
        }
        "run_allow_round" => {
            let p: RunAllowRoundParams = parse(params)?;
            value(core.run_allow_round(&p.token, p.gate, &p.seen)?)
        }
        "run_waive" => {
            let p: RunWaiveParams = parse(params)?;
            value(core.run_waive(&p.token, p.gate, &p.reason, &p.seen)?)
        }
        "usage_tokens" => value(core.usage_tokens()?),
        "usage_log" => {
            let p: UsageLogParams = parse(params)?;
            let transcript = p.transcript.as_ref().map(|of| crate::api::UsageTranscript {
                agent: &of.agent,
                project: &of.project,
                cwd: of.cwd.as_deref(),
                session: &of.session,
                config_dir: of.config_dir.as_deref(),
            });
            core.usage_log(&p.token, p.entry, transcript)?;
            Ok(Value::Null)
        }
        "keep_media" => {
            let p: MediaKeepParams = parse(params)?;
            value(core.keep_media(&p.files, &p.project)?)
        }
        "forget_media" => {
            let p: MediaFilesParams = parse(params)?;
            value(core.forget_media(&p.files)?)
        }
        "media_gone" => {
            let p: MediaFilesParams = parse(params)?;
            value(core.media_gone(&p.files))
        }
        "copy_file" => {
            let p: CopyFileParams = parse(params)?;
            core.copy_file(&p.from, &p.to)?;
            Ok(Value::Null)
        }
        "read_media" => {
            let p: PathParams = parse(params)?;
            value(core.read_media(&p.path)?)
        }
        "read_document_image" => {
            let p: DocumentImageParams = parse(params)?;
            value(core.read_document_image(&p.root, &p.document, &p.file)?)
        }
        "file_info" => {
            let p: PathParams = parse(params)?;
            value(core.file_info(&p.path)?)
        }
        "read_page_file" => {
            let p: PageFileParams = parse(params)?;
            let range = p.from.map(|from| (from, p.to));
            let file = core.read_page_file(&p.page, &p.file, range)?;
            value(crate::page_files::PageFileWire::from(file))
        }
        "page_anyhow" => {
            let p: PageAnyhowParams = parse(params)?;
            value(core.page_anyhow(&p.page, p.root.as_deref())?)
        }
        "read_page_file_anyhow" => {
            let p: PageFileAnyhowParams = parse(params)?;
            let range = p.from.map(|from| (from, p.to));
            let file = core.read_page_file_anyhow(&p.page, p.root.as_deref(), &p.file, range)?;
            value(crate::page_files::PageFileWire::from(file))
        }
        "check_page_file" => {
            let p: PageFileParams = parse(params)?;
            value(core.check_page_file(&p.page, &p.file)?)
        }
        "set_selection" => {
            let p: SelectionParams = parse(params)?;
            core.set_selection(p.selection)?;
            Ok(Value::Null)
        }
        "secret_give" => {
            let p: SecretGiveParams = parse(params)?;
            core.secret_give(&p.id, p.value.map(zeroize::Zeroizing::new))?;
            Ok(Value::Null)
        }
        "secret_forget" => {
            let p: SecretForgetParams = parse(params)?;
            core.secret_forget(&p.session, &p.name)?;
            Ok(Value::Null)
        }
        "secret_names" => value(core.secret_names()?),
        "secret_swap" => {
            let p: SecretSwapParams = parse(params)?;
            value(core.secret_swap(&p.session, &p.text)?)
        }
        "conduct_answer" | "browser_answer" | "settings_answer" => {
            let p: AnswerParams = parse(params)?;
            core.conduct_answer(&p.id, p.content, p.error)?;
            Ok(Value::Null)
        }
        "worktree_add" => {
            let p: WorktreeParams = parse(params)?;
            value(core.worktree_add(&p.project, &p.name, &p.accounts)?)
        }
        "worktrees" => {
            let p: WorktreesParams = parse(params)?;
            value(core.worktrees(&p.project, p.names.as_deref())?)
        }
        "worktree_remove" => {
            let p: WorktreeParams = parse(params)?;
            core.worktree_remove(&p.project, &p.name, &p.accounts)?;
            Ok(Value::Null)
        }
        "work_pack" => {
            let p: WorkPackParams = parse(params)?;
            value(crate::take_work::pack(&p.checkout)?)
        }
        "work_pack_read" => {
            let p: WorkPieceParams = parse(params)?;
            value(crate::take_work::read_piece(&p.pack, p.from)?)
        }
        "work_pack_part" => {
            let p: WorkPieceParams = parse(params)?;
            value(crate::take_work::read_part(&p.pack, p.from)?)
        }
        "work_pack_write" => {
            let p: WorkWriteParams = parse(params)?;
            value(crate::take_work::write_piece(p.pack.as_deref(), &p.data)?)
        }
        "work_pack_drop" => {
            let p: WorkPieceParams = parse(params)?;
            crate::take_work::drop_pack(&p.pack)?;
            Ok(Value::Null)
        }
        "work_take" => {
            let p: WorkTakeParams = parse(params)?;
            value(crate::take_work::take(&p.into, &p.take)?)
        }
        other => Err(format!("{NO_SUCH_METHOD}: {other}")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn message_authors_are_compatible_with_older_senders_and_readers() {
        let old = serde_json::json!({"id":"run","message":"m","text":"words"});
        let params: IntegratedSendParams = serde_json::from_value(old).unwrap();
        assert_eq!(params.sender, None);
        assert_eq!(params.user_request, None);
        #[derive(serde::Deserialize)]
        struct OlderMessage {
            message: String,
        }
        let newer = serde_json::json!({"message":"m","sender":{"kind":"plugin","name":"Calendar"}});
        let read: OlderMessage = serde_json::from_value(newer.clone()).unwrap();
        assert_eq!(read.message, "m");
        let params: IntegratedSendParams = serde_json::from_value(
            serde_json::json!({"id":"run","message":"m","sender":newer["sender"]}),
        )
        .unwrap();
        assert_eq!(
            crate::integrated::MessageSender::read(params.sender),
            Some(crate::integrated::MessageSender::Plugin {
                name: "Calendar".into()
            })
        );
    }

    use super::*;
    use crate::events::testing::Recorder;
    use crate::scratch::Scratch;
    use base64::Engine;
    use std::sync::Arc;
    #[cfg(unix)]
    use std::sync::Mutex;

    /// A core made once the test process's environment is settled, so the
    /// shell it starts is the system's `sh` and reads no startup files.
    fn core() -> Core {
        crate::scratch::isolate();
        Core::new(Arc::new(Recorder::default()))
    }

    fn no_output(_: &str) -> Output {
        Box::new(|_| true)
    }

    #[test]
    fn a_manifest_an_agent_saves_is_checked_written_off_and_taken_back() {
        crate::scratch::isolate();
        let home = crate::scratch::Scratch::new("protocol-manifest-save");
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            crate::adapter::Registry::default(),
        );
        let fields = json!({
            "id": "wren",
            "product": "Wren CLI",
            "binary": "wren",
            "docs": "https://example.test/wren",
            "terminal": { "new": ["--session", "{session}"] }
        });
        let checked = dispatch(
            &core,
            "manifest_check",
            json!({ "fields": fields, "today": "2026-12-10" }),
            no_output,
        )
        .unwrap();
        assert_eq!(checked["file"], "wren.toml");
        assert_eq!(checked["commands"]["terminal"], "wren --session {session}");
        assert_eq!(checked["previous"], Value::Null);
        dispatch(
            &core,
            "manifest_write",
            json!({ "file": "wren.toml", "text": checked["text"], "hash": checked["hash"] }),
            no_output,
        )
        .unwrap();
        let listed = dispatch(&core, "manifest_harnesses", Value::Null, no_output).unwrap();
        assert_eq!(listed[0]["file"], "wren.toml");
        assert_eq!(listed[0]["on"], false);
        dispatch(
            &core,
            "manifest_undo",
            json!({ "file": "wren.toml", "hash": checked["hash"] }),
            no_output,
        )
        .unwrap();
        let listed = dispatch(&core, "manifest_harnesses", Value::Null, no_output).unwrap();
        assert_eq!(listed, json!([]));
    }

    #[test]
    fn manifests_are_listed_switched_and_removed() {
        crate::scratch::isolate();
        let home = crate::scratch::Scratch::new("protocol-manifests");
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            crate::adapter::Registry::default(),
        );
        let folder = crate::manifest::folder(&home);
        std::fs::create_dir_all(&folder).unwrap();
        // A program no machine has, since the core searches its own PATH.
        let absent = "chord-tests-absent-program";
        std::fs::write(
            folder.join("wren.toml"),
            crate::manifest::tests::TERMINAL_ONLY
                .replace("binary = \"wren\"", &format!("binary = \"{absent}\"")),
        )
        .unwrap();
        let listed = dispatch(&core, "manifest_harnesses", Value::Null, no_output).unwrap();
        assert_eq!(listed[0]["file"], "wren.toml");
        assert_eq!(listed[0]["on"], false);
        assert_eq!(listed[0]["found"], Value::Null);
        assert_eq!(
            listed[0]["terminal"],
            format!("{absent} --session {{session}}")
        );
        let hash = listed[0]["hash"].clone();
        assert!(hash.is_string());
        assert_eq!(
            dispatch(
                &core,
                "manifest_harness_set",
                json!({ "file": "wren.toml", "on": true }),
                no_output,
            ),
            Err(crate::manifest::CHANGED.into()),
            "turning a file on takes the hash it was listed with"
        );
        let refused = dispatch(
            &core,
            "manifest_harness_set",
            json!({ "file": "wren.toml", "on": true, "hash": hash }),
            no_output,
        )
        .unwrap_err();
        assert!(
            refused.contains("is not on this machine's PATH"),
            "{refused}"
        );
        assert!(dispatch(
            &core,
            "manifest_harness_set",
            json!({ "file": "gone.toml", "on": true }),
            no_output,
        )
        .is_err());

        assert!(dispatch(
            &core,
            "manifest_harness_remove",
            json!({ "file": "wren.toml", "hash": "0000" }),
            no_output,
        )
        .is_err());
        dispatch(
            &core,
            "manifest_harness_remove",
            json!({ "file": "wren.toml", "hash": hash }),
            no_output,
        )
        .unwrap();
        let listed = dispatch(&core, "manifest_harnesses", Value::Null, no_output).unwrap();
        assert_eq!(listed, json!([]));
    }

    #[test]
    fn the_manifests_folder_is_made_when_it_is_asked_for() {
        crate::scratch::isolate();
        let home = crate::scratch::Scratch::new("protocol-manifest-folder");
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            crate::adapter::Registry::default(),
        );
        let folder = crate::manifest::folder(&home);
        assert!(!folder.exists());
        let answered = dispatch(&core, "manifest_folder", Value::Null, no_output).unwrap();
        assert_eq!(answered, json!(folder.to_string_lossy()));
        assert!(folder.is_dir());
        std::fs::write(folder.join("wren.toml"), "kept").unwrap();
        dispatch(&core, "manifest_folder", Value::Null, no_output).unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.join("wren.toml")).unwrap(),
            "kept",
            "a folder already there is left as it is"
        );
    }

    #[test]
    fn harness_models_and_profiles_use_the_registered_parts() {
        use crate::adapter::{Description, Harness, LaunchCtx, Surface};
        use crate::models::{ModelCatalog, Models, ModelsCtx};
        use crate::profiles::{Profile, Profiles};
        use std::{
            collections::HashMap,
            path::{Path, PathBuf},
        };

        struct Listed(Description);
        impl Harness for Listed {
            fn describe(&self) -> &Description {
                &self.0
            }
            fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
                None
            }
            fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
                Err("unused".into())
            }
            fn resume(&self, ctx: &LaunchCtx, id: &str) -> Result<Surface, String> {
                self.launch(ctx, id)
            }
            fn models(&self) -> Option<&dyn Models> {
                Some(self)
            }
            fn profiles(&self) -> Option<&dyn Profiles> {
                Some(self)
            }
        }
        impl Models for Listed {
            fn read(&self, ctx: &ModelsCtx<'_>) -> Result<ModelCatalog, String> {
                assert_eq!(ctx.project, Path::new("project"));
                assert_eq!(ctx.config_dir, Some("~/models-account"));
                Ok(ModelCatalog { models: vec![] })
            }
        }
        impl Profiles for Listed {
            fn list(&self, dir: &Path) -> Vec<Profile> {
                vec![Profile {
                    name: dir.file_name().unwrap().to_string_lossy().into(),
                    model: Some("chosen".into()),
                    effort: Some("high".into()),
                    provider: None,
                    left_out: vec!["other".into()],
                }]
            }
        }
        crate::scratch::isolate();
        let mut registry = crate::adapter::Registry::default();
        registry
            .register(Arc::new(Listed(crate::adapter::MADE_UP_HARNESS.clone())))
            .unwrap();
        let core = Core::with_registry(Arc::new(Recorder::default()), registry);
        assert_eq!(
            dispatch(
                &core,
                "harness_models",
                json!({
                    "agent": "gemini", "project": "project", "configDir": "~/models-account"
                }),
                no_output
            )
            .unwrap(),
            json!({ "models": [] })
        );
        let dir = Scratch::new("protocol-profiles");
        let profiles = dispatch(
            &core,
            "harness_profiles",
            json!({
                "agent": "gemini", "configDir": dir.to_string_lossy()
            }),
            no_output,
        )
        .unwrap();
        assert_eq!(
            profiles[0]["name"],
            dir.file_name().unwrap().to_string_lossy().as_ref()
        );
        assert_eq!(profiles[0]["model"], "chosen");
        assert_eq!(profiles[0]["leftOut"], json!(["other"]));
        for id in ["claude-code", "unknown"] {
            assert!(dispatch(
                &core,
                "harness_models",
                json!({"agent": id, "project": "project"}),
                no_output
            )
            .is_err());
            assert_eq!(
                dispatch(&core, "harness_profiles", json!({"agent": id}), no_output).unwrap(),
                json!([])
            );
        }
        for method in ["codex_models", "antigravity_models", "codex_profiles"] {
            assert!(dispatch(&core, method, json!({}), no_output).is_err());
        }
    }

    #[test]
    fn accounts_here_names_the_accounts_whose_directory_is_on_the_machine() {
        let core = core();
        let here = Scratch::new("protocol-accounts-here");
        let answer = dispatch(
            &core,
            "accounts_here",
            json!({
                "agent": "claude-code",
                "accounts": {
                    "Work": { "claude-code": here.to_string_lossy() },
                    "Away": { "claude-code": here.join("away").to_string_lossy() },
                    "Codex": { "codex": "~/.codex-away" },
                },
            }),
            no_output,
        )
        .unwrap();
        assert_eq!(answer, json!(["Codex", "Work"]));
    }

    #[test]
    fn harness_profiles_reads_the_codex_account_directory() {
        let dir = Scratch::new("protocol-codex-profile");
        std::fs::write(
            dir.join("fast.config.toml"),
            "model = 'fast-model'\nmodel_reasoning_effort = 'low'\n",
        )
        .unwrap();
        let listed = dispatch(
            &core(),
            "harness_profiles",
            json!({
                "agent": "codex", "configDir": dir.to_string_lossy()
            }),
            no_output,
        )
        .unwrap();
        assert_eq!(listed[0]["name"], "fast");
        assert_eq!(listed[0]["model"], "fast-model");
        assert_eq!(listed[0]["effort"], "low");
    }

    // The batch answers with one list per project, in the order asked, each
    // the list a request for that project alone would give.
    #[test]
    fn sessions_for_several_projects_come_back_one_list_each_in_order() {
        let dir = Scratch::absent("protocol-sessions-many");
        let project = std::path::Path::new("/home/ada/dev/demo");
        let folder = crate::claude_records::directory_for(&dir, project);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("s1.jsonl"),
            r#"{"type":"user","message":{"content":"hello"}}"#,
        )
        .unwrap();

        let params = json!({
            "projects": ["/home/ada/dev/other", "/home/ada/dev/demo"],
            "agent": "claude-code",
            "configDir": dir.to_string_lossy(),
        });
        let many = dispatch(&core(), "sessions_list_many", params.clone(), no_output).unwrap();
        let mut checked = params;
        checked["checked"] = json!(true);
        let guarded = dispatch(&core(), "sessions_list_many", checked, no_output).unwrap();
        assert_eq!(guarded["listings"], many);
        let lists = many.as_array().unwrap();
        assert_eq!(lists.len(), 2);
        assert!(lists[0].as_array().unwrap().is_empty());
        assert_eq!(lists[1][0]["id"], "s1");
        assert_eq!(lists[1][0]["title"], "hello");

        let one = dispatch(
            &core(),
            "sessions_list",
            json!({"project": "/home/ada/dev/demo", "agent": "claude-code", "configDir": dir.to_string_lossy()}),
            no_output,
        )
        .unwrap();
        assert_eq!(one, lists[1]);
        std::fs::remove_dir_all(&dir).ok();
    }

    // The history of a Claude Code session goes out as the events a live
    // one sends, each with its time; one with no transcript is an error; an
    // agent with no reader here answers with none.
    #[test]
    fn a_conversations_history_comes_back_as_timed_events() {
        let dir = Scratch::absent("protocol-history");
        let project = std::path::Path::new("/projects/demo");
        let folder = crate::claude_records::directory_for(&dir, project);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("s1.jsonl"),
            concat!(
                r#"{"type":"user","uuid":"u-1","parentUuid":null,"timestamp":"2026-03-04T10:00:00Z","message":{"role":"user","content":"hello"}}"#,
                "\n",
                r#"{"type":"assistant","uuid":"a-1","parentUuid":"u-1","timestamp":"2026-03-04T10:00:01Z","message":{"id":"m","model":"claude-sonnet-5-5","content":[{"type":"text","text":"Hi."}],"stop_reason":"end_turn"}}"#,
                "\n",
            ),
        )
        .unwrap();
        let params = |agent: &str| {
            json!({
                "agent": agent,
                "project": "/projects/demo",
                "session": "s1",
                "configDir": dir.to_string_lossy(),
            })
        };
        let history = dispatch(
            &core(),
            "integrated_history",
            params("claude-code"),
            no_output,
        )
        .unwrap();
        assert_eq!(history["cut"], false);
        let items = history["items"].as_array().unwrap();
        assert_eq!(items[0]["at"], 1_772_618_400_000u64);
        assert_eq!(items[0]["event"]["type"], "message");
        assert_eq!(items[0]["event"]["text"], "hello");
        assert_eq!(items[1]["event"]["type"], "turnStarted");
        assert_eq!(items[1]["model"], "claude-sonnet-5-5");
        assert_eq!(items[2]["event"]["type"], "text");
        assert_eq!(items[3]["event"]["type"], "turnEnded");
        // A session with no transcript there is an error, which says where
        // it was looked for.
        let mut missing = params("claude-code");
        missing["session"] = json!("s2");
        let error = dispatch(&core(), "integrated_history", missing, no_output).unwrap_err();
        assert!(
            error.starts_with("Claude Code has no transcript of it in ")
                && error.ends_with(&*dir.file_name().unwrap().to_string_lossy()),
            "{error}"
        );
        // Codex's history is read through Codex, which a session id that
        // cannot be a thread's never reaches.
        let codex = dispatch(&core(), "integrated_history", params("codex"), no_output).unwrap();
        assert_eq!(codex, json!({"items": [], "cut": false}));
        let none = dispatch(&core(), "integrated_history", params("nobody"), no_output).unwrap();
        assert_eq!(none, Value::Null);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reviewer_automatic_is_machine_local_and_never_looks_pinned() {
        crate::scratch::isolate();
        let home = Scratch::new("automatic");
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.path().to_owned()),
            crate::adapter::Registry::for_test(vec![]),
        );
        let call = |name, params| dispatch(&core, name, params, no_output);
        let status = || call("reviewer_status", json!({})).unwrap();
        assert_eq!(status()["choice"]["kind"], "rules");
        call(
            "reviewer_set",
            json!({"pin":{"route":"fixture","model":"tiny"}}),
        )
        .unwrap();
        assert_eq!(status()["choice"]["kind"], "pinned");
        call(
            "reviewer_configure",
            json!({"change":{"choice":{"kind":"automatic"}}}),
        )
        .unwrap();
        assert_eq!(call("reviewer_get", json!({})).unwrap(), Value::Null);
        let page = status();
        assert_eq!(page["choice"]["kind"], "automatic");
        assert_eq!(page["automatic"]["reason"], "No model is recommended yet.");
        assert_eq!(page["automatic"]["pin"], Value::Null);
        assert_eq!(page["outage"], Value::Null);
        assert!(call("reviewer_configure", json!({"change":{"hosted":["stale"]}})).is_err());
        call("reviewer_set", json!({"pin":null})).unwrap();
        assert_eq!(status()["choice"]["kind"], "rules");
    }

    #[test]
    fn reviewer_is_pinned_only_on_the_serving_machine() {
        crate::scratch::isolate();
        let home = Scratch::new("reviewer");
        let other = Scratch::new("other-reviewer");
        let open = |home: &Scratch| {
            Core::at_home_with_registry(
                Arc::new(Recorder::default()),
                Some(home.path().to_owned()),
                crate::adapter::Registry::default(),
            )
        };
        let pin = json!({"route":"codex","account":"Work","model":"manual-v2"});
        let set =
            |pin: Value| dispatch(&open(&home), "reviewer_set", json!({"pin":pin}), no_output);
        let get =
            |home: &Scratch| dispatch(&open(home), "reviewer_get", json!({}), no_output).unwrap();
        assert_eq!(set(pin.clone()).unwrap(), pin);
        assert!(set(json!({"route":"codex","model":""})).is_err());
        assert_eq!(get(&home), pin);
        assert_eq!(get(&other), Value::Null);
        set(Value::Null).unwrap();
        assert_eq!(get(&home), Value::Null);
    }

    // A history is read from the directory a named account keeps the
    // harness's files in when no `configDir` is given; a given one wins, and
    // an account no settings name is an error.
    #[test]
    fn a_history_is_read_from_a_named_accounts_directory() {
        crate::scratch::isolate();
        let home = Scratch::new("protocol-history-account");
        let work = home.join("work");
        let other = home.join("other");
        let project = std::path::Path::new("/projects/demo");
        let folder = crate::claude_records::directory_for(&work, project);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("s1.jsonl"),
            concat!(
                r#"{"type":"user","uuid":"u-1","parentUuid":null,"timestamp":"2026-03-04T10:00:00Z","message":{"role":"user","content":"hello"}}"#,
                "\n",
            ),
        )
        .unwrap();
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            crate::adapter::Registry::default(),
        );
        core.settings_set(&json!({ "accounts": { "list": { "Work": { "directories": {
            "claude-code": work.to_string_lossy()
        } } } } }))
        .unwrap();
        let ask = |extra: Value| {
            let mut params = json!({
                "agent": "claude-code",
                "project": "/projects/demo",
                "session": "s1",
            });
            params
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            dispatch(&core, "integrated_history", params, no_output)
        };
        let named = ask(json!({ "account": "Work" })).unwrap();
        assert_eq!(named["items"][0]["event"]["text"], "hello");
        let both = ask(json!({ "account": "Work", "configDir": other.to_string_lossy() }));
        assert!(both
            .unwrap_err()
            .starts_with("Claude Code has no transcript of it in "));
        let error = ask(json!({ "account": "Nobody" })).unwrap_err();
        assert_eq!(error, "no account here is named Nobody");
        let images = dispatch(
            &core,
            "history_images",
            json!({
                "agent": "claude-code", "project": "/projects/demo",
                "session": "s1", "account": "Work", "refs": []
            }),
            no_output,
        )
        .unwrap();
        assert_eq!(images, json!([]));
    }

    #[test]
    fn phone_history_pages_across_notes_in_both_directions_on_the_held_account() {
        crate::scratch::isolate();
        let home = Scratch::new("phone-history-chain");
        let project = std::path::Path::new("/projects/demo");
        let work = home.join("work");
        let folder = crate::claude_records::directory_for(&work, project);
        std::fs::create_dir_all(&folder).unwrap();
        let mut bytes = Vec::new();
        image::DynamicImage::new_rgb8(2, 2)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        for id in ["first", "middle", "last", "replaced"] {
            let mut content = vec![json!({"type":"text","text":"same words"})];
            if id == "first" {
                content.push(json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}}));
            }
            let entry = json!({"type":"user","uuid":"u-1","parentUuid":null,"timestamp":"2026-03-04T10:00:00Z","message":{"role":"user","content":content}});
            std::fs::write(folder.join(format!("{id}.jsonl")), format!("{entry}\n")).unwrap();
        }
        let core = Core::in_home(Arc::new(Recorder::default()), home.path().to_path_buf());
        core.settings_set(
            &json!({"accounts":{"list":{"Work":{"directories":{"claude-code":work}}}}}),
        )
        .unwrap();
        core.session_store_hand_over(
            serde_json::from_value(json!({"continuations":{
                "last":{"from":"middle","back":"replaced","took":"replaced"},
                "middle":{"from":"gone"}, "gone":{"from":"first"}, "first":{"from":"middle"}
            }}))
            .unwrap(),
        )
        .unwrap();
        let hold = |id: &str| {
            let row = json!({
                "token":"t", "project":project, "harness":"claude-code",
                "conversation":id, "harnessAccount":"Work"
            });
            core.sessions_held_here(vec![serde_json::from_value(row).unwrap()])
        };
        let ask = |part: Value| {
            dispatch(
                &core,
                "integrated_history",
                json!({
                    "heldToken":"t","can":["historyContinuations"],"part":part
                }),
                no_output,
            )
            .unwrap()
        };
        hold("middle");
        let kept = ask(json!({}));
        hold("last");
        let tail = ask(json!({}));
        assert_eq!(tail["part"]["before"], true);
        assert_eq!(tail["items"][0]["wentOn"], true);
        let middle = ask(json!({"before":tail["part"]["ids"][0]}));
        assert_eq!(middle["part"]["ids"], kept["part"]["ids"]);
        assert_ne!(middle["part"]["keys"], tail["part"]["keys"]);
        let first = ask(json!({"before":middle["part"]["ids"][0]}));
        assert_eq!(first["part"]["before"], false);
        assert!(first["items"][0].get("wentOn").is_none());
        let next = ask(json!({"after":first["part"]["cursor"]}));
        assert_eq!(
            first["part"]["chain"],
            json!(&next["part"]["chain"].as_array().unwrap()[1..])
        );
        assert_eq!(next["part"]["ids"], middle["part"]["ids"]);
        assert_eq!(next["part"]["after"], true);
        let fresh = ask(json!({"after":kept["part"]["cursor"]}));
        assert_eq!(fresh["part"]["ids"], tail["part"]["ids"]);
        assert_eq!(fresh["part"]["missing"], false);
        assert_eq!(fresh["part"]["after"], false);
        let image = &first["items"][0]["event"]["images"][0];
        let found = dispatch(
            &core,
            "history_images",
            json!({"heldToken":"t","refs":["chord:unknown:x", image["ref"]]}),
            no_output,
        )
        .unwrap();
        assert_eq!(found[0], Value::Null);
        assert_eq!(found[1]["data"], data);
        let params = json!({
            "token":"t","scope":first["items"][0]["scope"],
            "picture":image["picture"]["id"],"full":true,"offset":0
        });
        let picture = dispatch(&core, "history_images", params, no_output).unwrap();
        assert_eq!(picture["data"], data);
        let legacy = dispatch(
            &core,
            "integrated_history",
            json!({"heldToken":"t","part":{}}),
            no_output,
        )
        .unwrap();
        assert_eq!(legacy["part"]["before"], false);
        assert!(legacy["items"][0].get("scope").is_none());

        // A metadata-only transcript and a deleted one can sit side by side.
        std::fs::remove_file(folder.join("middle.jsonl")).unwrap();
        std::fs::write(
            folder.join("gone.jsonl"),
            r#"{"type":"system","subtype":"init"}"#,
        )
        .unwrap();
        let empty = ask(json!({"before":middle["part"]["ids"][0]}));
        assert_eq!(empty["part"]["ids"], first["part"]["ids"]);
        assert_eq!(empty["part"]["chain"], first["part"]["chain"]);
        let both = ask(json!({"before":tail["part"]["ids"][0]}));
        assert_eq!(both["part"]["ids"], first["part"]["ids"]);
        assert_eq!(both["part"]["chain"], next["part"]["chain"]);
    }

    #[test]
    fn phone_pictures_are_scoped_to_held_history_and_read_in_parts() {
        crate::scratch::isolate();
        let home = Scratch::new("protocol-picture");
        let project = std::path::Path::new("/projects/demo");
        let work = home.join("work");
        let folder = crate::claude_records::directory_for(&work, project);
        std::fs::create_dir_all(&folder).unwrap();
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        use image::ImageEncoder;
        // Two parts, under the test reader's 64 KiB line limit.
        let mut bytes = Vec::new();
        PngEncoder::new_with_quality(
            &mut bytes,
            CompressionType::Uncompressed,
            FilterType::NoFilter,
        )
        .write_image(
            &vec![72; 120 * 90 * 3],
            120,
            90,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let entry = json!({"type":"user","uuid":"u-1","parentUuid":null,"message":{"role":"user","content":[
            {"type":"image","source":{"type":"base64","media_type":"image/png","data":data}}
        ]}});
        let path = folder.join("s1.jsonl");
        std::fs::write(&path, format!("{entry}\n")).unwrap();
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            crate::adapter::Registry::default(),
        );
        core.settings_set(
            &json!({"accounts":{"list":{"Work":{"directories":{"claude-code":work}}}}}),
        )
        .unwrap();
        let history = dispatch(
            &core,
            "integrated_history",
            json!({
                "project":project,"agent":"claude-code","session":"s1","account":"Work","part":{}
            }),
            no_output,
        )
        .unwrap();
        let image = &history["items"][0]["event"]["images"][0];
        assert_eq!(image["data"], "");
        let picture = &image["picture"];
        assert_eq!(picture["width"], 120);
        assert_eq!(picture["height"], 90);
        let ask = |params| dispatch(&core, "history_images", params, no_output);
        let mut params = json!({"token":"t","picture":picture["id"],"full":false,"offset":0});
        assert!(ask(params.clone()).is_err());
        core.sessions_held_here(vec![serde_json::from_value(json!({
            "token":"t","project":project,"harness":"claude-code","conversation":"s1","harnessAccount":"Work"
        })).unwrap()]);
        let mut forged = params.clone();
        forged["project"] = json!("/elsewhere");
        assert!(ask(forged).is_err());
        let mut unknown = params.clone();
        unknown["picture"] = json!("x".repeat(43));
        assert_eq!(ask(unknown).unwrap(), Value::Null);
        let small = ask(params.clone()).unwrap();
        assert_eq!(small["mediaType"], "image/jpeg");
        assert!(small["total"].as_u64().unwrap() <= 32768);
        params["full"] = json!(true);
        let mut got = String::new();
        assert!(data.len() > 32768);
        while got.len() < data.len() {
            params["offset"] = json!(got.len());
            if !got.is_empty() {
                assert!(dispatch_by(
                    &core,
                    "history_images",
                    params.clone(),
                    Some(crate::caller::By::default()),
                    no_output
                )
                .is_err());
            }
            let chunk = ask(params.clone()).unwrap();
            let part = chunk["data"].as_str().unwrap();
            assert!(part.len() <= 32768);
            got.push_str(part);
        }
        assert_eq!(got, data);
        std::fs::remove_file(&path).unwrap();
        params["offset"] = json!(0);
        assert!(ask(params.clone()).is_err());
        std::fs::write(&path, format!("{entry}\n")).unwrap();
        assert_eq!(ask(params).unwrap()["total"], data.len());

        // Neither a picture over the limit nor one that does not decode is
        // worth asking for again.
        let mut large = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut large)
            .write_image(&[72; 3], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        // The frame header holds its length, the depth, then both sides.
        let frame = large
            .windows(2)
            .position(|two| two == [0xff, 0xc0])
            .unwrap()
            + 5;
        large[frame..frame + 2].copy_from_slice(&5000u16.to_be_bytes());
        large[frame + 2..frame + 4].copy_from_slice(&6000u16.to_be_bytes());
        let content: Vec<Value> = [&large[..], b"not a picture"]
            .map(|bytes| {
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                json!({"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":data}})
            })
            .into();
        let entry = json!({"type":"user","uuid":"u-2","parentUuid":null,"message":{"role":"user","content":content}});
        std::fs::write(folder.join("s2.jsonl"), format!("{entry}\n")).unwrap();
        core.sessions_held_here(vec![serde_json::from_value(json!({
            "token":"t","project":project,"harness":"claude-code","conversation":"s2","harnessAccount":"Work"
        })).unwrap()]);
        let history = dispatch(
            &core,
            "integrated_history",
            json!({
                "project":project,"agent":"claude-code","session":"s2","account":"Work","part":{}
            }),
            no_output,
        )
        .unwrap();
        let images = &history["items"][0]["event"]["images"];
        assert_eq!(images[0]["picture"]["width"], 6000);
        assert_eq!(images[1]["picture"]["width"], 0);
        for image in images.as_array().unwrap() {
            let params =
                json!({"token":"t","picture":image["picture"]["id"],"full":false,"offset":0});
            assert_eq!(ask(params).unwrap_err(), crate::history_picture::UNSHOWABLE);
        }
    }

    // A history asked for with its images apart carries none of their
    // bytes, only a ref for each, and `history_images` reads them by those
    // refs; one asked for the way a window that knows no refs asks has
    // them inside, and a ref the history does not hold reads as null.
    #[test]
    fn a_history_sends_its_images_apart_when_asked_and_reads_them_by_ref() {
        let dir = Scratch::absent("protocol-history-images");
        let project = std::path::Path::new("/projects/demo");
        let folder = crate::claude_records::directory_for(&dir, project);
        std::fs::create_dir_all(&folder).unwrap();
        let picture =
            |byte: u8| base64::engine::general_purpose::STANDARD.encode(vec![byte; 8 * 1024]);
        let (first, second) = (picture(1), picture(2));
        let user = |uuid: &str, parent: &str, data: &[&str]| {
            let mut content = vec![json!({"type": "text", "text": "look"})];
            content.extend(data.iter().map(|data| {
                json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}})
            }));
            json!({
                "type": "user", "uuid": uuid,
                "parentUuid": if parent.is_empty() { Value::Null } else { json!(parent) },
                "timestamp": "2026-03-04T10:00:00Z",
                "message": {"role": "user", "content": content},
            })
            .to_string()
        };
        let answer = |uuid: &str, parent: &str| {
            json!({
                "type": "assistant", "uuid": uuid, "parentUuid": parent,
                "timestamp": "2026-03-04T10:00:01Z",
                "message": {"id": uuid, "model": "m", "content": [{"type": "text", "text": "Seen."}], "stop_reason": "end_turn"},
            })
            .to_string()
        };
        std::fs::write(
            folder.join("s1.jsonl"),
            [
                user("u-1", "", &[&first, &second]),
                answer("a-1", "u-1"),
                user("u-2", "a-1", &[&second]),
                answer("a-2", "u-2"),
            ]
            .join("\n")
                + "\n",
        )
        .unwrap();
        let params = json!({
            "agent": "claude-code",
            "project": "/projects/demo",
            "session": "s1",
            "configDir": dir.to_string_lossy(),
        });
        let whole = dispatch(&core(), "integrated_history", params.clone(), no_output).unwrap();
        let whole_bytes = whole.to_string().len();
        assert!(whole_bytes > 3 * first.len(), "{whole_bytes}");
        let images = &whole["items"][0]["event"]["images"];
        assert_eq!(images[0]["data"], first.as_str());
        assert!(images[0].get("ref").is_none());

        let mut apart_params = params.clone();
        apart_params["imagesApart"] = json!(true);
        let apart = dispatch(&core(), "integrated_history", apart_params, no_output).unwrap();
        // Counted: everything but the images' bytes, a few KB at most.
        let apart_bytes = apart.to_string().len();
        assert!(apart_bytes < 4 * 1024, "{apart_bytes} bytes");
        assert!(whole.get("part").is_none());
        let mut part_params = params.clone();
        part_params["part"] = json!({});
        let part = dispatch(
            &core(),
            "integrated_history",
            part_params.clone(),
            no_output,
        )
        .unwrap();
        assert_eq!(part["items"], apart["items"]);
        assert_eq!(part["part"]["missing"], false);
        let last = part["part"]["ids"].as_array().unwrap().last().unwrap();
        part_params["part"] = json!({"after":last});
        let delta = dispatch(
            &core(),
            "integrated_history",
            part_params.clone(),
            no_output,
        )
        .unwrap();
        assert_eq!(delta["items"], json!([]));
        part_params["part"] = json!({"before":"forgotten"});
        let reset = dispatch(&core(), "integrated_history", part_params, no_output).unwrap();
        assert_eq!(reset["part"]["missing"], true);
        assert_eq!(reset["items"], part["items"]);
        let messages: Vec<&Value> = apart["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| &item["event"])
            .filter(|event| event["type"] == "message")
            .collect();
        let refs: Vec<Value> = messages
            .iter()
            .flat_map(|event| event["images"].as_array().unwrap())
            .inspect(|image| {
                assert_eq!(image["data"], "");
                assert_eq!(image["mediaType"], "image/png");
            })
            .map(|image| image["ref"].clone())
            .collect();
        assert_eq!(refs.len(), 3);

        let mut asked = params.clone();
        asked["refs"] = json!([refs[2], refs[0], "u-1/9", "gone/0", refs[1]]);
        let read = dispatch(&core(), "history_images", asked, no_output).unwrap();
        let data: Vec<Option<&str>> = read
            .as_array()
            .unwrap()
            .iter()
            .map(|image| image["data"].as_str())
            .collect();
        assert_eq!(
            data,
            [Some(&*second), Some(&*first), None, None, Some(&*second)]
        );
        assert!(read[0].get("ref").is_none());

        // A conversation that is gone is an error, as its history is.
        let mut gone = params;
        gone["session"] = json!("s2");
        gone["refs"] = json!([refs[0]]);
        let error = dispatch(&core(), "history_images", gone, no_output).unwrap_err();
        assert!(
            error.starts_with("Claude Code has no transcript of it in "),
            "{error}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn account_limits_held_are_none_before_any_and_nothing_is_read_unasked() {
        let core = core();
        for agent in ["claude-code", "codex", "nobody"] {
            let held = dispatch(
                &core,
                "account_limits",
                json!({ "agent": agent, "configDir": "~/.claude-elsewhere" }),
                no_output,
            )
            .unwrap();
            assert_eq!(held, Value::Null, "{agent}");
        }
        // An agent with no limits is never read.
        let read = dispatch(
            &core,
            "account_limits",
            json!({ "agent": "nobody", "read": true, "worked": true }),
            no_output,
        )
        .unwrap();
        assert_eq!(read, Value::Null);
    }

    #[test]
    fn account_limits_with_state_tell_where_the_reads_stand_and_older_asks_get_none() {
        let core = core();
        let asked = |params: Value| dispatch(&core, "account_limits", params, no_output).unwrap();
        let params = json!({ "agent": "codex", "configDir": "~/.codex-elsewhere" });
        assert_eq!(
            asked(params.clone()),
            Value::Null,
            "as an older window asks"
        );
        let mut with_state = params;
        with_state["state"] = json!(true);
        assert_eq!(
            asked(with_state),
            json!({
                "limits": null,
                "state": {
                    "reading": false,
                    "failure": null,
                    "nextReadAt": null,
                    "refreshAt": null,
                    "waits": null,
                },
            })
        );
        assert_eq!(
            asked(json!({ "agent": "nobody", "state": true })),
            Value::Null
        );
        // A read by hand of an agent with no limits answers nothing.
        let refreshed = dispatch(
            &core,
            "refresh_limits",
            json!({ "agent": "nobody" }),
            no_output,
        )
        .unwrap();
        assert_eq!(refreshed, Value::Null);
    }

    #[test]
    fn a_line_is_a_request_and_the_answer_names_it() {
        let request: Request =
            serde_json::from_str(r#"{"id":7,"method":"ping","params":{}}"#).unwrap();
        assert_eq!(request.method, "ping");
        let answer = Message::ok(request.id, json!({"version": "x"}));
        let line = serde_json::to_string(&answer).unwrap();
        assert_eq!(line, r#"{"id":7,"result":{"version":"x"}}"#);
        let back: Message = serde_json::from_str(&line).unwrap();
        assert_eq!(back, answer);
    }

    #[test]
    fn params_may_be_left_out() {
        let request: Request = serde_json::from_str(r#"{"id":1,"method":"home"}"#).unwrap();
        assert_eq!(request.params, Value::Null);
    }

    #[test]
    fn an_error_carries_no_result() {
        let line = serde_json::to_string(&Message::err(3, "no")).unwrap();
        assert_eq!(line, r#"{"id":3,"error":"no"}"#);
    }

    #[test]
    fn events_and_output_tell_apart() {
        let event = Message::event("git_changed", json!("/repo"));
        let line = serde_json::to_string(&event).unwrap();
        assert!(line.starts_with(r#"{"event":"git_changed""#));
        let Message::Event { event, payload, .. } = Message::output("pty-1", b"hi\n") else {
            panic!("output is an event");
        };
        assert_eq!(
            output_bytes(&event, &payload),
            Some(("pty-1".into(), b"hi\n".to_vec()))
        );
        assert_eq!(output_bytes("git_changed", &json!("/repo")), None);
    }

    #[test]
    fn the_file_methods_read_write_rename_and_delete() {
        let dir = Scratch::new("protocol-files");
        let root = dir.to_string_lossy().into_owned();
        let core = core();
        let call = |method: &str, params: Value| dispatch(&core, method, params, no_output);

        let made = call(
            "file_write",
            json!({"root": root, "file": "a/b.txt", "text": "one", "stamp": null}),
        )
        .unwrap();
        assert_eq!(made["written"], true);

        let read = call("file_read", json!({"root": root, "file": "a/b.txt"})).unwrap();
        assert_eq!(read["text"], "one");
        assert_eq!(read["stamp"], made["stamp"]);

        let stale = call(
            "file_write",
            json!({"root": root, "file": "a/b.txt", "text": "two", "stamp": "nope"}),
        )
        .unwrap();
        assert_eq!(stale["written"], false);
        assert_eq!(stale["stamp"], read["stamp"]);

        let forced = call(
            "file_write",
            json!({"root": root, "file": "a/b.txt", "text": "two", "stamp": "nope", "overwrite": true}),
        )
        .unwrap();
        assert_eq!(forced["written"], true);

        assert_eq!(
            call("path_rename", json!({"root": root, "from": "a", "to": "c"})).unwrap(),
            Value::Null
        );
        let moved = call("file_read", json!({"root": root, "file": "c/b.txt"})).unwrap();
        assert_eq!(moved["text"], "two");

        assert_eq!(
            call("path_delete", json!({"root": root, "path": "c"})).unwrap(),
            Value::Null
        );
        let gone = call("file_read", json!({"root": root, "file": "c/b.txt"})).unwrap_err();
        assert!(gone.contains("does not exist"));
    }

    #[test]
    fn the_file_methods_stay_inside_the_working_tree() {
        // The tree is one level inside the scratch folder, so `../x` is a
        // real file and `.git` a real folder: each call would succeed
        // without its guard.
        let dir = Scratch::new("protocol-files-confined");
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(tree.join(".git")).unwrap();
        std::fs::write(tree.join(".git/HEAD"), "ref").unwrap();
        std::fs::write(tree.join("a.txt"), "a").unwrap();
        std::fs::write(dir.path().join("x"), "outside").unwrap();
        let root = tree.to_string_lossy().into_owned();
        let core = core();

        let outside = "not a path inside the working tree";
        let in_git = "in .git";
        for (method, params, refusal) in [
            ("file_read", json!({"root": root, "file": "../x"}), outside),
            (
                "file_write",
                json!({"root": root, "file": "../x", "text": "t", "stamp": null, "overwrite": true}),
                outside,
            ),
            (
                "file_write",
                json!({"root": root, "file": ".git/HEAD", "text": "t", "stamp": null, "overwrite": true}),
                in_git,
            ),
            (
                "path_rename",
                json!({"root": root, "from": "../x", "to": "y"}),
                outside,
            ),
            (
                "path_rename",
                json!({"root": root, "from": "a.txt", "to": ".git/hook"}),
                in_git,
            ),
            (
                "path_delete",
                json!({"root": root, "path": "../x"}),
                outside,
            ),
            ("path_delete", json!({"root": root, "path": ".git"}), in_git),
            ("path_delete", json!({"root": root, "path": "."}), outside),
        ] {
            let error = dispatch(&core, method, params, no_output).unwrap_err();
            assert!(error.contains(refusal), "{method}: {error}");
        }
        assert_eq!(
            std::fs::read_to_string(dir.path().join("x")).unwrap(),
            "outside"
        );
        assert_eq!(
            std::fs::read_to_string(tree.join(".git/HEAD")).unwrap(),
            "ref"
        );
        assert!(tree.join("a.txt").exists());
        assert!(!tree.join("y").exists() && !dir.path().join("y").exists());
    }

    #[test]
    fn the_protocol_picked_is_the_highest_both_ranges_hold() {
        assert_eq!(pick([1, 3], [2, 5]), Ok(3));
        assert_eq!(pick([2, 5], [1, 3]), Ok(3));
        assert_eq!(pick([1, 1], [1, 1]), Ok(1));
        assert_eq!(pick([1, 4], [2, 2]), Ok(2));
        // Adjacent: one range ends where the other begins.
        assert_eq!(pick([1, 2], [2, 3]), Ok(2));
        assert_eq!(pick([2, 3], [1, 2]), Ok(2));
    }

    #[test]
    fn ranges_that_do_not_meet_name_the_side_behind() {
        assert_eq!(pick([1, 1], [2, 3]), Err(Behind::Daemon));
        assert_eq!(pick([3, 4], [1, 2]), Err(Behind::App));
        assert_eq!(
            refusal("1.2.0", [3, 4], [1, 2], Behind::App),
            "chord-remote 1.2.0 there speaks protocol 3 to 4 and this app speaks 1 to 2; update this app"
        );
        assert!(
            refusal("1.0.0", [1, 1], [2, 3], Behind::Daemon).ends_with("update chord-remote there")
        );
    }

    #[test]
    fn conduct_questions_need_both_greetings() {
        let core = core();
        let name = chord_link::protocol::CONDUCT_QUESTIONS;
        for offered in [vec![], vec![name]] {
            let answer = dispatch(
                &core,
                "hello",
                json!({"phoneList":true,"can":offered,"protocol":[PROTOCOL,PROTOCOL]}),
                no_output,
            )
            .unwrap();
            assert_eq!(can(&answer, name), !offered.is_empty());
        }
    }

    #[test]
    fn cloning_is_advertised_only_to_desktop_callers() {
        let core = core();
        let hello = dispatch(
            &core,
            "hello",
            json!({"protocol":[PROTOCOL,PROTOCOL]}),
            no_output,
        )
        .unwrap();
        assert!(can(&hello, "cloneRepository"));
        assert!(!PHONE_METHODS.contains(&"clone_repository"));
        let phone = dispatch(
            &core,
            "hello",
            json!({"phoneList":true,"protocol":[PROTOCOL,PROTOCOL]}),
            no_output,
        )
        .unwrap();
        assert!(!can(&phone, "cloneRepository"));
        let answer = dispatch(
            &core,
            "clone_repository",
            json!({"op":"parse","address":"team/demo"}),
            no_output,
        )
        .unwrap();
        assert_eq!(answer["remote"], "github.com/team/demo");
    }

    #[test]
    fn a_hello_picks_from_the_overlap_and_refuses_outside_the_range() {
        let ours = [PROTOCOL_OLDEST, PROTOCOL];
        let answer = dispatch(&core(), "hello", json!({"protocol": ours}), no_output).unwrap();
        assert_eq!(answer["protocol"], PROTOCOL);
        assert_eq!(answer["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(answer["resumed"], false);
        assert!(can(&answer, HISTORY_BY_ACCOUNT));
        assert!(can(&answer, HISTORY_PARTS));
        assert!(can(&answer, chord_link::protocol::PHONE_COMPOSER));

        let newer = json!({"client": "c", "label": "laptop", "protocol": [PROTOCOL, PROTOCOL + 5]});
        let answer = dispatch(&core(), "hello", newer, no_output).unwrap();
        assert_eq!(answer["protocol"], PROTOCOL);

        let ahead = json!({"protocol": [PROTOCOL + 1, PROTOCOL + 2]});
        let error = dispatch(&core(), "hello", ahead, no_output).unwrap_err();
        assert!(
            error.contains(&format!("speaks protocol {PROTOCOL_OLDEST} to {PROTOCOL}")),
            "{error}"
        );
        assert!(error.ends_with("update chord-remote there"), "{error}");

        let behind = json!({"protocol": [0, PROTOCOL_OLDEST - 1]});
        let error = dispatch(&core(), "hello", behind, no_output).unwrap_err();
        assert!(error.ends_with("update this app"), "{error}");

        let backwards = json!({"protocol": [3, 1]});
        let error = dispatch(&core(), "hello", backwards, no_output).unwrap_err();
        assert!(error.contains("bad parameters"), "{error}");
    }

    #[test]
    fn an_unknown_method_says_so_in_a_form_callers_can_read() {
        let error = dispatch(&core(), "no_such_thing", Value::Null, no_output).unwrap_err();
        assert!(unknown_method(&error), "{error}");
        assert!(!unknown_method("bad parameters: missing field"));
    }

    /// The number `PROTOCOL_OLDEST` may not pass in a release that comes
    /// after `before`: the first release's until one of them is stable, and
    /// then the number of the fourth last.
    fn oldest_to_speak(before: &[(&str, u32)]) -> Option<u32> {
        let stable = before
            .iter()
            .any(|(release, _)| !crate::version::precedes(release, "1.0.0"));
        let from = if stable {
            before.len().saturating_sub(4)
        } else {
            0
        };
        before.get(from).map(|(_, newest)| *newest)
    }

    #[test]
    fn every_number_is_spoken_until_stable_and_then_the_last_four_releases() {
        let betas = [
            ("1.0.0-beta.21", 1),
            ("1.0.0-beta.22", 2),
            ("1.0.0-beta.23", 3),
            ("1.0.0-beta.24", 4),
            ("1.0.0-beta.25", 5),
        ];
        assert_eq!(oldest_to_speak(&betas), Some(1));
        let mut after = betas.to_vec();
        after.push(("1.0.0", 6));
        assert_eq!(oldest_to_speak(&after), Some(3));
        after.push(("1.1.0-beta.1", 7));
        assert_eq!(oldest_to_speak(&after), Some(4));
        assert_eq!(oldest_to_speak(&[("1.0.0", 2)]), Some(2));
        assert_eq!(oldest_to_speak(&[]), None);
    }

    #[test]
    fn this_build_speaks_the_protocols_of_the_releases_before_it() {
        use crate::version::precedes;
        let ours = env!("CARGO_PKG_VERSION");
        for pair in RELEASES.windows(2) {
            assert!(precedes(pair[0].0, pair[1].0), "{pair:?} out of order");
            assert!(pair[0].1 <= pair[1].1, "{pair:?} goes back a protocol");
        }
        // A version set for a release has its row, so the next release is
        // held to it.
        assert!(
            ours == UNNUMBERED_LAST || RELEASES.iter().any(|(release, _)| *release == ours),
            "add a row to RELEASES for {ours}"
        );
        if let Some((release, newest)) = RELEASES.last() {
            assert!(precedes(UNNUMBERED_LAST, release));
            assert!(!precedes(ours, release), "{release} is ahead of {ours}");
            let before: Vec<_> = RELEASES
                .iter()
                .copied()
                .filter(|(release, _)| *release != ours)
                .collect();
            let oldest = oldest_to_speak(&before).unwrap_or(*newest);
            assert!(
                PROTOCOL_OLDEST <= oldest,
                "a release before {ours} speaks at most protocol {oldest}, so PROTOCOL_OLDEST cannot pass it"
            );
            assert!(
                PROTOCOL >= *newest,
                "{release} spoke {newest}, past PROTOCOL"
            );
        }
    }

    /// The methods the dispatcher answers, kept in a file of their own so
    /// that adding or removing one shows in review, where the protocol
    /// rules in the release doc are checked.
    #[test]
    fn the_methods_answered_are_the_ones_on_record() {
        let source = include_str!("protocol.rs").replace("\r\n", "\n");
        let start = source.find("\nfn run(").expect("the dispatcher");
        let end = start + source[start..].find("\n}\n").expect("its end");
        let mut found: Vec<&str> = source[start..end]
            .lines()
            .filter(|line| line.starts_with("        \""))
            .filter_map(|line| line.split(" =>").next())
            .flat_map(|names| names.split('|'))
            .map(|name| name.trim().trim_matches('"'))
            .collect();
        found.sort_unstable();
        let recorded: Vec<&str> = include_str!("protocol_methods.txt").lines().collect();
        assert_eq!(
            found, recorded,
            "the dispatcher's methods changed: update protocol_methods.txt, and PROTOCOL if one changed shape or went"
        );
    }

    #[test]
    fn phone_methods_and_greeting_flags_have_unique_names() {
        let core = core();
        for phone in [true, false] {
            let answer = dispatch(
                &core,
                "hello",
                json!({
                    "phoneList": phone,
                    "protocol": [PROTOCOL, PROTOCOL],
                    "can": [chord_link::protocol::CONDUCT_QUESTIONS],
                }),
                no_output,
            )
            .unwrap();
            assert!(can(&answer, "phoneCommands"));
            let mut names = std::collections::HashSet::new();
            for &method in PHONE_METHODS {
                assert!(names.insert(method), "duplicate phone method {method}");
            }
            for flag in answer["can"].as_array().unwrap() {
                let name = flag.as_str().unwrap();
                assert!(names.insert(name), "duplicate greeting name {name}");
            }
        }
    }

    #[test]
    fn every_method_a_phone_calls_is_answered() {
        let recorded: Vec<&str> = include_str!("protocol_methods.txt").lines().collect();
        for method in PHONE_METHODS {
            assert!(recorded.contains(method), "{method} is not answered");
        }
    }

    #[test]
    fn a_hello_answer_gives_the_protocol_agreed() {
        let answer = Ok(json!({"protocol": 3, "version": "x"}));
        assert_eq!(agreed("hello", &answer), Some(3));
        assert_eq!(agreed("ping", &answer), None);
        assert_eq!(agreed("hello", &Err("refused".into())), None);
    }

    #[test]
    fn answers_a_ping_with_the_version() {
        let result = dispatch(&core(), "ping", Value::Null, no_output).unwrap();
        assert_eq!(result["version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn describes_the_harnesses_it_drives() {
        let registry = crate::adapter::Registry::default();
        let result = dispatch(&core(), "agent_harnesses", Value::Null, no_output).unwrap();
        assert_eq!(result, serde_json::to_value(registry.harnesses()).unwrap());
        assert_eq!(result[0]["id"], "claude-code");
        assert_eq!(result[1]["product"], "Codex");
    }

    #[test]
    fn says_which_method_it_does_not_have() {
        let error = dispatch(&core(), "make_coffee", Value::Null, no_output).unwrap_err();
        assert!(error.contains("make_coffee"));
    }

    #[test]
    fn bad_parameters_are_an_error_not_a_panic() {
        let error = dispatch(&core(), "git_status", json!({"nope": 1}), no_output).unwrap_err();
        assert!(error.contains("bad parameters"));
    }

    #[test]
    fn an_action_on_a_plugin_is_a_method_of_its_own() {
        let error = dispatch(
            &core(),
            "plugin_action",
            json!({ "source": "s" }),
            no_output,
        )
        .expect_err("an action needs every name");
        assert!(error.contains("bad parameters"), "{error}");
    }

    #[test]
    fn a_palette_command_of_a_plugin_is_a_method_of_its_own() {
        let core = core();
        let error = dispatch(
            &core,
            "plugin_palette_pick",
            json!({ "source": "s", "plugin": "p" }),
            no_output,
        )
        .expect_err("a pick names the command and the project");
        assert!(error.contains("bad parameters"), "{error}");
        let picked = dispatch(
            &core,
            "plugin_palette_pick",
            json!({ "source": "s", "plugin": "p", "command": "overview", "project": "/one" }),
            no_output,
        )
        .expect_err("no such plugin is running");
        assert!(
            picked.contains("not running") || picked.contains("no home directory"),
            "{picked}"
        );
    }

    #[test]
    fn a_message_for_a_plugin_s_page_is_a_method_of_its_own() {
        let core = core();
        let error = dispatch(
            &core,
            "plugin_view_message",
            json!({ "source": "s", "plugin": "p" }),
            no_output,
        )
        .expect_err("a message names the project too");
        assert!(error.contains("bad parameters"), "{error}");
        let sent = dispatch(
            &core,
            "plugin_view_message",
            json!({ "source": "s", "plugin": "p", "project": "/one", "payload": { "want": "rows" } }),
            no_output,
        )
        .expect_err("no such plugin is running");
        assert!(
            sent.contains("not running") || sent.contains("no home directory"),
            "{sent}"
        );
    }

    #[test]
    fn the_hook_status_of_many_projects_is_one_answer_each_in_order() {
        let core = core();
        let error = dispatch(
            &core,
            "hook_status_many",
            json!({ "project": "/a" }),
            no_output,
        )
        .expect_err("the projects are a list");
        assert!(error.contains("bad parameters"), "{error}");
        let missing = Scratch::absent("no-such-project");
        let projects = json!([
            missing.join("one"),
            missing.join("two"),
            missing.join("three")
        ]);
        let answer = dispatch(
            &core,
            "hook_status_many",
            json!({ "projects": projects }),
            no_output,
        );
        match core.home() {
            Some(_) => {
                let answers = answer.unwrap();
                let answers = answers.as_array().unwrap();
                assert_eq!(answers.len(), 3);
                for (at, name) in ["one", "two", "three"].iter().enumerate() {
                    assert_eq!(answers[at]["installed"], false);
                    assert!(answers[at]["settings"].as_str().unwrap().contains(name));
                }
            }
            None => assert!(answer.is_err()),
        }
    }

    #[test]
    fn takes_the_projects_open_on_the_machine() {
        let core = core();
        let error = dispatch(
            &core,
            "plugin_projects",
            json!({ "paths": "/one" }),
            no_output,
        )
        .expect_err("the projects are a list");
        assert!(error.contains("bad parameters"), "{error}");
        let sent = dispatch(
            &core,
            "plugin_projects",
            json!({ "paths": ["/one", "/two"] }),
            no_output,
        );
        // Without a home directory there is nowhere to keep plugins, and
        // the core says so rather than taking the projects.
        match core.home() {
            Some(_) => assert_eq!(sent.unwrap(), Value::Null),
            None => assert!(sent.is_err()),
        }
    }

    #[test]
    fn answers_a_conduct_call_where_the_tool_server_waits() {
        let core = core();
        let Some(home) = core.home().map(|home| home.to_path_buf()) else {
            return;
        };
        let id = format!(
            "workbench-protocol-answer-{}",
            uuid::Uuid::new_v4().simple()
        );
        let sent = dispatch(
            &core,
            "conduct_answer",
            json!({ "id": id, "content": "Started session s-2." }),
            no_output,
        )
        .unwrap();
        assert_eq!(sent, Value::Null);
        let path = crate::show::answer_path(&home, &id);
        let text = std::fs::read_to_string(&path).unwrap();
        let answer: crate::show::Answer = serde_json::from_str(&text).unwrap();
        assert_eq!(answer.content.as_deref(), Some("Started session s-2."));
        assert_eq!(answer.error, None);
        std::fs::remove_file(&path).unwrap();

        let refused = dispatch(
            &core,
            "conduct_answer",
            json!({ "id": "../escape", "error": "no" }),
            no_output,
        )
        .expect_err("an id names a file and nothing else");
        assert!(refused.contains("not a call id"), "{refused}");
        let missing = dispatch(&core, "conduct_answer", json!({}), no_output)
            .expect_err("an answer names its call");
        assert!(missing.contains("bad parameters"), "{missing}");
    }

    #[test]
    fn a_browser_call_is_answered_the_same_way_as_a_conduct_call() {
        let core = core();
        let Some(home) = core.home().map(|home| home.to_path_buf()) else {
            return;
        };
        let id = format!(
            "workbench-protocol-answer-{}",
            uuid::Uuid::new_v4().simple()
        );
        let sent = dispatch(
            &core,
            "browser_answer",
            json!({ "id": id, "content": "1  https://example.com/  Example" }),
            no_output,
        )
        .unwrap();
        assert_eq!(sent, Value::Null);
        let path = crate::show::answer_path(&home, &id);
        let text = std::fs::read_to_string(&path).unwrap();
        let answer: crate::show::Answer = serde_json::from_str(&text).unwrap();
        assert_eq!(
            answer.content.as_deref(),
            Some("1  https://example.com/  Example")
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_settings_call_is_answered_the_same_way_as_a_conduct_call() {
        let core = core();
        let Some(home) = core.home().map(|home| home.to_path_buf()) else {
            return;
        };
        let id = format!(
            "workbench-protocol-answer-{}",
            uuid::Uuid::new_v4().simple()
        );
        let sent = dispatch(
            &core,
            "settings_answer",
            json!({ "id": id, "error": "The user declined the change." }),
            no_output,
        )
        .unwrap();
        assert_eq!(sent, Value::Null);
        let path = crate::show::answer_path(&home, &id);
        let text = std::fs::read_to_string(&path).unwrap();
        let answer: crate::show::Answer = serde_json::from_str(&text).unwrap();
        assert_eq!(
            answer.error.as_deref(),
            Some("The user declined the change.")
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    #[test]
    fn move_trust_maps_the_source_folder_before_asking_the_harness() {
        let home = crate::scratch::Scratch::new("move-trust-folder");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let root = home.join("repo");
        let _repo = crate::hook::tests::repository(&root);
        let folder = root.join("app/src");
        std::fs::create_dir_all(&folder).unwrap();
        let args = json!({"agent":"claude-code", "project":root.join("app"),
            "moveFrom":{"projectRoot":r"C:\code\app","folder":r"C:\code\app\src","platform":"windows"}});
        let status = dispatch(&core, "integrated_trust_status", args, no_output).unwrap();
        assert_eq!(
            status["resolved"],
            json!(dunce::canonicalize(folder).unwrap())
        );
    }

    #[test]
    fn worktree_trust_records_only_the_folder_confirmed_over_the_wire() {
        let home = crate::scratch::Scratch::new("trust-target");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let root = home.join("repo");
        let repo = crate::hook::tests::repository(&root);
        let root = dunce::canonicalize(root).unwrap();
        let tree = home.join("first");
        repo.worktree("first", &tree, None).unwrap();
        let tree = dunce::canonicalize(tree).unwrap();
        let other = home.join("second");
        repo.worktree("second", &other, None).unwrap();
        let status = |args: &Value| {
            dispatch(&core, "integrated_trust_status", args.clone(), no_output).unwrap()
        };
        let trust = |args| dispatch(&core, "integrated_trust", args, no_output);
        for agent in ["codex", "antigravity", "claude-code"] {
            let mut args = json!({"agent": agent, "project": home.path(), "cwd": tree, "configDir": home.join(agent)});
            let shown = status(&args);
            assert_eq!(shown["resolved"], json!(tree));
            assert_eq!(shown["target"], json!(root), "{agent}");
            let scope = match agent {
                "codex" => "covers the whole repository and all its worktrees, including later ones. Folders and worktrees with their own records keep them.",
                "antigravity" => "covers the project and all its worktrees, including later ones.",
                _ => "covers the repository, its current and future worktrees, and the folders inside them.",
            };
            assert_eq!(shown["worktree"], json!({"inside": false, "scope": scope}));
            args["expected"] = json!(other);
            assert!(trust(args.clone()).is_err());
            assert_eq!(status(&args)["trusted"], false);
            args["expected"] = shown["target"].clone();
            trust(args.clone()).unwrap();
            assert_eq!(status(&args)["trusted"], true);
            args["cwd"] = json!(other);
            assert_eq!(status(&args)["trusted"], true);
        }

        // A window that did not send a target only showed the worktree.
        let mut old = json!({"agent": "codex", "project": tree, "configDir": home.join("old")});
        assert!(dispatch_by(
            &core,
            "integrated_trust",
            old.clone(),
            Some(Default::default()),
            no_output
        )
        .is_err());
        assert_eq!(status(&old)["trusted"], false);
        trust(old.clone()).unwrap();
        assert_eq!(status(&old)["trusted"], true);
        old["project"] = json!(other);
        assert_eq!(status(&old)["trusted"], false);
    }

    #[test]
    fn worktree_trust_requires_the_checkout_and_repository_to_name_each_other() {
        let home = crate::scratch::Scratch::new("trust-ownership");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let root = home.join("repo");
        let repo = crate::hook::tests::repository(&root);
        let tree = home.join("tree");
        repo.worktree("tree", &tree, None).unwrap();
        let copied = home.join("copied");
        std::fs::create_dir(&copied).unwrap();
        std::fs::copy(tree.join(".git"), copied.join(".git")).unwrap();
        let forged = home.join("forged");
        let git = forged.join("g");
        std::fs::create_dir_all(&git).unwrap();
        std::fs::write(forged.join(".git"), "gitdir: ./g\n").unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/x\n").unwrap();
        std::fs::write(
            git.join("commondir"),
            format!("{}\n", root.join(".git").display()),
        )
        .unwrap();
        std::fs::write(
            git.join("gitdir"),
            format!("{}\n", forged.join(".git").display()),
        )
        .unwrap();
        let elsewhere = home.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        repo.config()
            .unwrap()
            .set_str("core.worktree", elsewhere.to_str().unwrap())
            .unwrap();

        for agent in ["antigravity", "claude-code", "codex"] {
            let args = |path: &std::path::Path| json!({"agent":agent,"project":path,"configDir":home.join(agent)});
            let status =
                |path| dispatch(&core, "integrated_trust_status", args(path), no_output).unwrap();
            dispatch(&core, "integrated_trust", args(&elsewhere), no_output).unwrap();
            assert_eq!(
                status(&tree)["target"],
                json!(dunce::canonicalize(&root).unwrap()),
                "{agent}"
            );
            assert_eq!(status(&tree)["trusted"], false);
            let mut answer = args(&tree);
            answer["expected"] = status(&tree)["target"].clone();
            let dot = tree.join(".git");
            let contents = std::fs::read(&dot).unwrap();
            std::fs::write(&dot, "gitdir: ./missing").unwrap();
            assert!(dispatch(&core, "integrated_trust", answer, no_output).is_err());
            std::fs::write(&dot, contents).unwrap();
            assert_eq!(status(&root)["trusted"], false);
            dispatch(&core, "integrated_trust", args(&root), no_output).unwrap();
            assert_eq!(status(&tree)["trusted"], true);
            for fake in [&copied, &forged] {
                assert_eq!(
                    status(fake)["target"],
                    json!(dunce::canonicalize(fake).unwrap()),
                    "{agent}"
                );
                assert_eq!(status(fake)["trusted"], false, "{agent}: {fake:?}");
            }
        }
    }

    #[test]
    fn worktree_trust_never_promotes_chords_folder_its_contents_or_its_ancestors() {
        for which in ["home", "parent", "chord", "chats", "inside", "project"] {
            let scratch = crate::scratch::Scratch::new("trust-boundary");
            let home = scratch.join("home");
            std::fs::create_dir(&home).unwrap();
            let core = Core::in_home(Arc::new(Recorder::default()), home.clone());
            let root = match which {
                "home" => home.clone(),
                "parent" => scratch.to_path_buf(),
                "chord" => crate::home::dir(&home),
                "chats" => crate::chats::path(&home),
                "inside" => crate::home::dir(&home).join("nested/repo"),
                _ => home.join("repo"),
            };
            let repo = crate::hook::tests::repository(&root);
            let tree = if which == "inside" {
                crate::home::dir(&home).join("tree")
            } else {
                scratch.join("tree")
            };
            repo.worktree("tree", &tree, None).unwrap();
            let sub = tree.join("pkg");
            std::fs::create_dir(&sub).unwrap();
            for agent in ["codex", "antigravity", "claude-code"] {
                for folder in [&sub, &tree] {
                    let mut args =
                        json!({"agent":agent,"project":folder,"configDir":home.join(agent)});
                    let status =
                        dispatch(&core, "integrated_trust_status", args.clone(), no_output)
                            .unwrap();
                    let expected = if which == "project" { &root } else { folder };
                    assert_eq!(
                        status["target"],
                        json!(dunce::canonicalize(expected).unwrap()),
                        "{which} {agent}"
                    );
                    if which == "project" {
                        assert_eq!(status["worktree"]["inside"], folder == &sub);
                    } else {
                        assert!(status["worktree"].is_null());
                        args["expected"] = json!(dunce::canonicalize(&root).unwrap());
                        assert!(
                            dispatch(&core, "integrated_trust", args.clone(), no_output).is_err()
                        );
                        args["expected"] = status["target"].clone();
                        dispatch(&core, "integrated_trust", args.clone(), no_output).unwrap();
                        let after =
                            dispatch(&core, "integrated_trust_status", args, no_output).unwrap();
                        assert_eq!(after["trusted"], true);
                    }
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn worktree_trust_protects_the_resolved_chord_folder_and_its_parents() {
        let scratch = crate::scratch::Scratch::new("trust-chord-link");
        let home = scratch.join("home");
        std::fs::create_dir(&home).unwrap();
        let root = scratch.join("repo");
        let repo = crate::hook::tests::repository(&root);
        let tree = scratch.join("tree");
        repo.worktree("tree", &tree, None).unwrap();
        assert!(crate::trust::offer(&home, &tree).is_some());
        let chord = root.join("data");
        std::fs::create_dir(&chord).unwrap();
        std::os::unix::fs::symlink(&chord, crate::home::dir(&home)).unwrap();
        assert!(crate::trust::offer(&home, &tree).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn worktree_trust_never_records_a_link_to_chats() {
        let home = crate::scratch::Scratch::new("trust-chats-link");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let chats = crate::chats::path(&home);
        std::fs::create_dir_all(&chats).unwrap();
        let alias = home.join("alias");
        std::os::unix::fs::symlink(&chats, &alias).unwrap();
        for agent in ["codex", "antigravity", "claude-code"] {
            let args = json!({"agent":agent,"project":alias,"configDir":home.join(agent)});
            assert!(dispatch(&core, "integrated_trust", args.clone(), no_output).is_err());
            let status = dispatch(&core, "integrated_trust_status", args, no_output).unwrap();
            assert_eq!(status["trusted"], false);
        }
    }

    #[test]
    fn claude_worktree_trust_ignores_default_false_on_the_root_and_worktrees() {
        let home = crate::scratch::Scratch::new("trust-claude");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let root = home.join("repo");
        let repo = crate::hook::tests::repository(&root);
        let tree = home.join("tree");
        let other = home.join("other");
        repo.worktree("tree", &tree, None).unwrap();
        repo.worktree("other", &other, None).unwrap();
        let root = dunce::canonicalize(root).unwrap();
        let tree = dunce::canonicalize(tree).unwrap();
        let other = dunce::canonicalize(other).unwrap();
        let key = |p: &std::path::Path| p.to_str().unwrap().replace('\\', "/");
        let file = home.join(".claude.json");
        let status = |args: &Value| {
            dispatch(&core, "integrated_trust_status", args.clone(), no_output).unwrap()
        };
        for entry in [&root, &tree] {
            let state = json!({"projects":{
                key(entry):{"hasTrustDialogAccepted":false},
                key(&other):{"hasTrustDialogAccepted":false}
            }});
            std::fs::write(&file, state.to_string()).unwrap();
            let mut args = json!({"agent":"claude-code","project":tree,"configDir":home.path()});
            let shown = status(&args);
            assert_eq!(shown["trusted"], false);
            assert_eq!(shown["target"], json!(root));
            args["expected"] = shown["target"].clone();
            dispatch(&core, "integrated_trust", args.clone(), no_output).unwrap();
            assert_eq!(status(&args)["trusted"], true);
            args["project"] = json!(other);
            assert_eq!(status(&args)["trusted"], true);
        }
    }

    #[cfg(unix)]
    #[test]
    fn claude_trust_through_a_link_counts_either_spelling_with_old_and_new_windows() {
        let home = crate::scratch::Scratch::new("trust-claude-link");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let real = home.join("real");
        std::fs::create_dir(&real).unwrap();
        let real = dunce::canonicalize(real).unwrap();
        let alias = home.join("alias");
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let file = home.join(".claude.json");
        let status = |args: &Value| {
            dispatch(&core, "integrated_trust_status", args.clone(), no_output).unwrap()
        };
        let values = [None, Some(false), Some(true)];
        for given in values {
            for resolved in values {
                let mut projects = serde_json::Map::new();
                for (path, value) in [(&alias, given), (&real, resolved)] {
                    if let Some(value) = value {
                        projects.insert(
                            path.to_str().unwrap().to_owned(),
                            json!({"hasTrustDialogAccepted":value}),
                        );
                    }
                }
                let state = json!({"projects": projects}).to_string();
                for old in [false, true] {
                    std::fs::write(&file, &state).unwrap();
                    let mut args =
                        json!({"agent":"claude-code","project":alias,"configDir":home.path()});
                    let shown = status(&args);
                    let case = format!("given={given:?}, resolved={resolved:?}, old={old}");
                    assert_eq!(
                        shown["trusted"],
                        given == Some(true) || resolved == Some(true),
                        "{case}"
                    );
                    if !old {
                        args["expected"] = shown["target"].clone();
                    }
                    dispatch(&core, "integrated_trust", args.clone(), no_output).unwrap();
                    assert_eq!(status(&args)["trusted"], true, "{case}");
                }
            }
        }
    }

    #[test]
    fn codex_worktree_trust_rechecks_both_records_before_writing() {
        let home = crate::scratch::Scratch::new("trust-records");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let root = home.join("repo");
        let repo = crate::hook::tests::repository(&root);
        let tree = home.join("tree");
        repo.worktree("tree", &tree, None).unwrap();
        let root = dunce::canonicalize(root).unwrap();
        let tree = dunce::canonicalize(tree).unwrap();
        let config = home.join("config.toml");
        let mut args = json!({"agent":"codex","project":tree,"configDir":home.path()});
        let status = |args: &Value| {
            dispatch(&core, "integrated_trust_status", args.clone(), no_output).unwrap()
        };
        for path in [&root, &tree] {
            for record in ["note = 1", "trust_level = 'untrusted'"] {
                std::fs::write(&config, "").unwrap();
                args["expected"] = status(&args)["target"].clone();
                assert_eq!(args["expected"], json!(root));
                let changed = format!("[projects.'{}']\n{record}\n", path.display());
                std::fs::write(&config, &changed).unwrap();
                assert!(dispatch(&core, "integrated_trust", args.clone(), no_output).is_err());
                assert_eq!(std::fs::read_to_string(&config).unwrap(), changed);
                args["expected"] = status(&args)["target"].clone();
                assert_eq!(args["expected"], json!(tree));
                std::fs::write(&config, "").unwrap();
                assert!(dispatch(&core, "integrated_trust", args.clone(), no_output).is_err());
                assert_eq!(std::fs::read_to_string(&config).unwrap(), "");
                std::fs::write(&config, &changed).unwrap();
                dispatch(&core, "integrated_trust", args.clone(), no_output).unwrap();
                assert_eq!(status(&args)["trusted"], true);
                assert!(!crate::codex_install::codex_trusts(&config, &root));
            }
        }
    }

    #[test]
    fn a_secret_is_given_listed_swapped_and_forgotten_over_the_wire() {
        let home = crate::scratch::Scratch::new("protocol-secrets");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        let asked = std::cell::RefCell::new(std::collections::HashMap::new());
        let ask = |id: &str, name: &str| {
            let answer = core
                .secrets_here()
                .open_ask(
                    id,
                    "tok",
                    &crate::secret_channel::Call {
                        tool: "secret_ask".into(),
                        arguments: json!({ "name": name, "why": "To run the migration" }),
                        cwd: "/p".into(),
                        session: None,
                        wait: None,
                    },
                )
                .unwrap();
            asked.borrow_mut().insert(id.to_string(), answer);
        };
        let answered = |id: &str| -> crate::show::Answer {
            asked.borrow_mut().remove(id).unwrap().recv().unwrap()
        };
        let give = |id: &str, value: Value| {
            dispatch(
                &core,
                "secret_give",
                json!({ "id": id, "cwd": "/p", "value": value }),
                no_output,
            )
        };
        assert_eq!(
            give("never-asked", json!("hunter22")),
            Err(crate::secrets::ENDED.to_string())
        );
        ask("k-1", "DB_PASSWORD");
        assert_eq!(
            give("k-1", json!("abc")),
            Err(crate::secrets::TOO_SHORT.to_string())
        );
        assert_eq!(give("k-1", json!("hunter22")), Ok(Value::Null));
        assert_eq!(
            answered("k-1").content,
            Some(crate::secrets::given("DB_PASSWORD"))
        );
        ask("k-2", "API_TOKEN");
        assert_eq!(give("k-2", Value::Null), Ok(Value::Null));
        assert_eq!(
            answered("k-2").content,
            Some(crate::secrets::declined("API_TOKEN"))
        );
        assert_eq!(
            dispatch(&core, "secret_names", json!({ "cwd": "/p" }), no_output),
            Ok(json!({ "tok": ["DB_PASSWORD"] }))
        );
        assert_eq!(
            dispatch(
                &core,
                "secret_swap",
                json!({ "cwd": "/p", "session": "tok", "text": "it is hunter22" }),
                no_output
            ),
            Ok(json!({ "text": "it is {{secret:DB_PASSWORD}}", "names": ["DB_PASSWORD"] }))
        );
        assert_eq!(
            dispatch(
                &core,
                "secret_forget",
                json!({ "cwd": "/p", "session": "tok", "name": "DB_PASSWORD" }),
                no_output
            ),
            Ok(Value::Null)
        );
        assert_eq!(
            dispatch(&core, "secret_names", json!({ "cwd": "/p" }), no_output),
            Ok(json!({}))
        );
        assert_eq!(
            dispatch(
                &core,
                "secret_swap",
                json!({ "cwd": "/p", "session": "tok", "text": "it is hunter22" }),
                no_output
            ),
            Ok(json!({ "text": "it is hunter22", "names": [] }))
        );
    }

    #[test]
    fn the_cache_lifetime_is_optional_in_a_start() {
        let spawn: SpawnParams = parse(
            json!({ "agent": "claude-code", "project": "/p", "cols": 80, "rows": 24, "cacheTtl": "5m" }),
        )
        .unwrap();
        assert_eq!(spawn.cache_ttl.as_deref(), Some("5m"));
        let start: IntegratedStartParams =
            parse(json!({ "agent": "claude-code", "project": "/p", "cacheTtl": "5m" })).unwrap();
        assert_eq!(start.cache_ttl.as_deref(), Some("5m"));
        let start: IntegratedStartParams =
            parse(json!({ "agent": "claude-code", "project": "/p" })).unwrap();
        assert_eq!(start.cache_ttl, None);
    }

    #[test]
    fn the_context_to_compact_at_is_optional_in_a_start() {
        let spawn: SpawnParams = parse(
            json!({ "agent": "claude-code", "project": "/p", "cols": 80, "rows": 24, "compactAt": 150000 }),
        )
        .unwrap();
        assert_eq!(spawn.compact_at, Some(150_000));
        let spawn: SpawnParams =
            parse(json!({ "agent": "claude-code", "project": "/p", "cols": 80, "rows": 24 }))
                .unwrap();
        assert_eq!(spawn.compact_at, None);
        let start: IntegratedStartParams =
            parse(json!({ "agent": "claude-code", "project": "/p", "compactAt": 150000 })).unwrap();
        assert_eq!(start.compact_at, Some(150_000));
        let start: IntegratedStartParams =
            parse(json!({ "agent": "claude-code", "project": "/p" })).unwrap();
        assert_eq!(start.compact_at, None);
    }

    #[test]
    fn the_figure_to_wrap_up_at_is_optional_in_a_start() {
        let start: IntegratedStartParams =
            parse(json!({ "agent": "claude-code", "project": "/p", "wrapUpAt": 300000 })).unwrap();
        assert_eq!(start.wrap_up_at, Some(300_000));
        let start: IntegratedStartParams =
            parse(json!({ "agent": "claude-code", "project": "/p" })).unwrap();
        assert_eq!(start.wrap_up_at, None);
    }

    #[test]
    fn a_start_names_its_team_and_what_asked_for_it() {
        let start: IntegratedStartParams = parse(json!({
            "agent": "claude-code",
            "project": "/p",
            "team": "Quick fix",
            "joining": { "by": "lead", "agent": "Developer", "brief": "build it" },
        }))
        .unwrap();
        assert_eq!(start.team.as_deref(), Some("Quick fix"));
        assert!(!start.again);
        let joining = start.joining.unwrap();
        assert_eq!(
            (
                joining.by.as_str(),
                joining.agent.as_str(),
                joining.brief.as_str()
            ),
            ("lead", "Developer", "build it")
        );
        let start: IntegratedStartParams =
            parse(json!({ "agent": "claude-code", "project": "/p" })).unwrap();
        assert_eq!((start.team, start.joining), (None, None));
        let start: IntegratedStartParams = parse(json!({
            "agent": "claude-code",
            "project": "/p",
            "team": "Quick fix",
            "again": true,
        }))
        .unwrap();
        assert!(start.again);
    }

    #[test]
    fn ending_a_run_is_a_method_that_ends_nothing_for_a_session_in_none() {
        let core = core();
        let ended = dispatch(&core, "run_end", json!({ "token": "lead" }), no_output).unwrap();
        assert_eq!(ended, json!(false));
        let missing = dispatch(&core, "run_end", json!({}), no_output).unwrap_err();
        assert!(missing.contains("bad parameters"), "{missing}");
    }

    #[test]
    fn the_teams_in_use_are_a_method() {
        let core = core();
        let teams = dispatch(&core, "teams_in_use", json!({}), no_output).unwrap();
        let names: Vec<&str> = teams
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|team| team["name"].as_str())
            .collect();
        assert!(names.contains(&crate::team::QUICK_FIX), "{names:?}");
        let draft = json!({ "name": "Quick fix", "members": [] });
        let problems = dispatch(&core, "team_check", json!({ "draft": draft }), no_output).unwrap();
        assert_eq!(problems.as_array().unwrap().len(), 2, "{problems}");
        let editing = json!({ "draft": draft, "editing": "quick fix" });
        let problems = dispatch(&core, "team_check", editing, no_output).unwrap();
        assert_eq!(problems[0]["text"], "Quick fix needs at least one agent.");
        assert_eq!(problems[0]["quiet"], false);
    }

    #[test]
    fn a_run_is_read_and_waived_by_method_and_a_session_in_none_has_none() {
        let core = core();
        let read = dispatch(&core, "run_state", json!({ "token": "lead" }), no_output).unwrap();
        assert_eq!(read, Value::Null);
        let waived = dispatch(
            &core,
            "run_waive",
            json!({ "token": "lead", "gate": 1, "reason": "Checked it." }),
            no_output,
        )
        .unwrap_err();
        assert!(waived.contains("no run"), "{waived}");
        let missing = dispatch(
            &core,
            "run_waive",
            json!({ "token": "lead", "gate": 1 }),
            no_output,
        )
        .unwrap_err();
        assert!(missing.contains("bad parameters"), "{missing}");
        let allowed = dispatch(
            &core,
            "run_allow_round",
            json!({ "token": "lead", "gate": 1, "seen": { "changes": [] } }),
            no_output,
        )
        .unwrap_err();
        assert!(allowed.contains("no run"), "{allowed}");
        let missing = dispatch(
            &core,
            "run_allow_round",
            json!({ "token": "lead" }),
            no_output,
        )
        .unwrap_err();
        assert!(missing.contains("bad parameters"), "{missing}");
    }

    #[test]
    fn a_sign_in_is_a_method_that_refuses_an_agent_with_no_sign_in_command() {
        let core = core();
        let refused = dispatch(
            &core,
            "sign_in",
            json!({ "id": "a", "agent": "antigravity" }),
            no_output,
        )
        .expect_err("agy signs in only from its own prompt");
        assert_eq!(refused, "Antigravity CLI has no sign-in command");
        let missing = dispatch(&core, "sign_in", json!({ "agent": "codex" }), no_output)
            .expect_err("a sign-in names its id");
        assert!(missing.contains("bad parameters"), "{missing}");
        let cancelled = dispatch(&core, "sign_in_cancel", json!({ "id": "a" }), no_output);
        assert_eq!(cancelled, Ok(Value::Bool(false)), "none runs under it");
    }

    #[test]
    fn integrated_sessions_are_methods_and_refuse_what_they_cannot_do() {
        let core = core();
        let missing = dispatch(
            &core,
            "integrated_start",
            json!({ "agent": "claude-code" }),
            no_output,
        )
        .expect_err("a start names its project");
        assert!(missing.contains("bad parameters"), "{missing}");
        let missing = dispatch(
            &core,
            "integrated_trust",
            json!({ "agent": "claude-code" }),
            no_output,
        )
        .expect_err("a trust names its project");
        assert!(missing.contains("bad parameters"), "{missing}");
        // A Codex home of its own, so that no trust the developer gave decides.
        let folder = Scratch::new("protocol-codex-untrusted");
        let codex_home = Scratch::new("protocol-codex-home");
        let codex = dispatch(
            &core,
            "integrated_start",
            json!({ "agent": "codex", "project": folder.path(), "configDir": codex_home.path() }),
            no_output,
        )
        .expect_err("codex runs integrated only in a folder it trusts");
        assert!(codex.starts_with(crate::integrated::UNTRUSTED), "{codex}");
        // A workflow's start reaches the core whole, and is refused there:
        // for want of a tool server where this machine has none, and else
        // for a folder no account here has trusted.
        let claude_dir = Scratch::new("protocol-claude-dir");
        let flow = dispatch(
            &core,
            "integrated_start",
            json!({ "agent": "claude-code", "project": folder.path(), "configDir": claude_dir.path(), "instructions": "1. Direct the work.", "startOnly": true, "afresh": true }),
            no_output,
        )
        .expect_err("a session under a workflow starts nowhere it cannot");
        assert!(
            flow == crate::api::NO_TOOLS || flow.starts_with(crate::integrated::UNTRUSTED),
            "{flow}"
        );
        for (method, params) in [
            (
                "integrated_send",
                json!({ "id": "int-none", "message": "11111111-1111-4111-8111-111111111111", "text": "hi" }),
            ),
            ("integrated_interrupt", json!({ "id": "int-none" })),
            ("integrated_send_now", json!({ "id": "int-none" })),
            (
                "integrated_withdraw",
                json!({ "id": "int-none", "message": "11111111-1111-4111-8111-111111111111" }),
            ),
            (
                "integrated_run",
                json!({ "id": "int-none", "command": "11111111-1111-4111-8111-111111111111", "text": "ls" }),
            ),
            (
                "integrated_stop_command",
                json!({ "id": "int-none", "command": "11111111-1111-4111-8111-111111111111" }),
            ),
            ("integrated_compact", json!({ "id": "int-none" })),
            (
                "integrated_mcp_app",
                json!({"id":"int-none","token":"t","action":{}}),
            ),
            (
                "integrated_sign_in",
                json!({ "id": "int-none", "server": "linear" }),
            ),
            (
                "integrated_answer",
                json!({ "id": "int-none", "request": "r", "choice": "allow" }),
            ),
            (
                "integrated_reply",
                json!({ "id": "int-none", "request": "r", "answers": [["yes"]] }),
            ),
            (
                "integrated_configure",
                json!({ "id": "int-none", "model": "haiku" }),
            ),
            ("integrated_snapshot", json!({ "id": "int-none" })),
            ("integrated_stop", json!({ "id": "int-none" })),
            ("integrated_rewind_points", json!({ "id": "int-none" })),
            (
                "integrated_rewind_preview",
                json!({ "id": "int-none", "message": "11111111-1111-4111-8111-111111111111" }),
            ),
            (
                "integrated_rewind",
                json!({ "id": "int-none", "message": "11111111-1111-4111-8111-111111111111", "conversation": true }),
            ),
            ("integrated_rewind_undo", json!({ "id": "int-none" })),
        ] {
            let error = dispatch(&core, method, params, no_output).expect_err(method);
            assert!(error.contains("no such session"), "{method}: {error}");
        }
        // One that names the time its request was put is held to that.
        for (method, given) in [
            ("integrated_answer", json!({ "choice": "allow" })),
            ("integrated_reply", json!({ "answers": null })),
        ] {
            let mut params = json!({
                "id": "int-none", "request": "r", "mark": "m",
                "answer": "11111111-1111-4111-8111-111111111111",
                "signed": { "from": "07070707070707070707070707070707", "written": 1 },
            });
            let given = given.as_object().unwrap().clone();
            params.as_object_mut().unwrap().extend(given);
            let error = dispatch(&core, method, params, no_output).expect_err(method);
            assert!(!error.contains("bad parameters"), "{method}: {error}");
        }
        let unknown = dispatch(
            &core,
            "integrated_answer",
            json!({ "id": "int-none", "request": "r", "choice": "allowForever" }),
            no_output,
        )
        .expect_err("a choice is one of those a request offers");
        assert!(unknown.contains("bad parameters"), "{unknown}");
    }

    #[test]
    fn a_worktree_is_a_method_of_its_own() {
        let error = dispatch(&core(), "worktree_add", json!({ "name": "x" }), no_output)
            .expect_err("a worktree names its project");
        assert!(error.contains("bad parameters"), "{error}");
        let refused = dispatch(
            &core(),
            "worktree_add",
            json!({ "project": "/definitely/not/here", "name": "one/two" }),
            no_output,
        )
        .expect_err("a name is a plain one");
        assert!(
            refused.contains("is not a name for a worktree"),
            "{refused}"
        );
    }

    #[test]
    fn listing_and_removing_worktrees_are_methods_too() {
        let missing = dispatch(&core(), "worktrees", json!({}), no_output)
            .expect_err("a listing names its project");
        assert!(missing.contains("bad parameters"), "{missing}");
        let nowhere = dispatch(
            &core(),
            "worktrees",
            json!({ "project": "/definitely/not/here" }),
            no_output,
        )
        .expect_err("there is no repository there");
        assert!(nowhere.contains("not a git repository"), "{nowhere}");

        let unnamed = dispatch(
            &core(),
            "worktree_remove",
            json!({ "project": "/definitely/not/here" }),
            no_output,
        )
        .expect_err("a removal names the worktree");
        assert!(unnamed.contains("bad parameters"), "{unnamed}");
        let refused = dispatch(
            &core(),
            "worktree_remove",
            json!({ "project": "/definitely/not/here", "name": "one/two" }),
            no_output,
        )
        .expect_err("a name is a plain one");
        assert!(
            refused.contains("is not a name for a worktree"),
            "{refused}"
        );
    }

    #[test]
    fn taking_a_session_s_work_is_methods_too() {
        let nowhere = Scratch::new("protocol-take");
        let refused = dispatch(
            &core(),
            "work_pack",
            json!({ "checkout": nowhere.path() }),
            no_output,
        )
        .expect_err("there is no repository there");
        assert!(refused.contains("not a git repository"), "{refused}");
        for method in ["work_pack_read", "work_pack_part", "work_pack_drop"] {
            let refused = dispatch(&core(), method, json!({ "pack": "../x" }), no_output)
                .expect_err("not a pack");
            assert!(refused.contains("not a pack"), "{method}: {refused}");
        }
        let written = dispatch(
            &core(),
            "work_pack_write",
            json!({ "data": "aGk=" }),
            no_output,
        )
        .unwrap();
        let pack = written.as_str().unwrap().to_string();
        let read = dispatch(
            &core(),
            "work_pack_read",
            json!({ "pack": pack, "from": 0 }),
            no_output,
        )
        .unwrap();
        assert_eq!(read, "aGk=");
        let part = dispatch(
            &core(),
            "work_pack_part",
            json!({ "pack": pack, "from": 1 }),
            no_output,
        )
        .unwrap();
        assert_eq!(part, "aQ==");
        dispatch(
            &core(),
            "work_pack_drop",
            json!({ "pack": pack }),
            no_output,
        )
        .unwrap();
        let missing = dispatch(
            &core(),
            "work_take",
            json!({ "into": nowhere.path() }),
            no_output,
        )
        .expect_err("a take names its pack");
        assert!(missing.contains("bad parameters"), "{missing}");
    }

    #[test]
    fn create_project_is_advertised_but_not_callable_by_the_phone() {
        let hello = dispatch(
            &core(),
            "hello",
            json!({"protocol":[PROTOCOL_OLDEST, PROTOCOL]}),
            no_output,
        )
        .unwrap();
        assert!(can(&hello, chord_link::protocol::CREATE_PROJECT));
        assert!(!PHONE_METHODS.contains(&"create_project"));
    }

    #[test]
    fn create_project_claims_one_new_empty_folder() {
        let dir = Scratch::new("new-project");
        let core = core();
        let create = |name: &str| {
            dispatch(
                &core,
                "create_project",
                json!({"path":dir.path(),"name":name}),
                no_output,
            )
        };
        for name in [
            "", " ", ".", "..", "a/b", "a\\b", "a\tb", "a\u{85}", ".git", ".GIT", "Git~1", "git~1",
        ] {
            assert!(create(name).is_err(), "{name:?}");
        }
        let path = dir.join("shop");
        assert!(core
            .create_project(path.to_str().unwrap(), "nested")
            .is_err());
        assert_eq!(create("shop").unwrap(), json!({"path":path,"taken":false}));
        assert_eq!(path.read_dir().unwrap().count(), 0);
        std::fs::write(path.join("keep"), "original").unwrap();
        assert_eq!(create("shop").unwrap(), json!({"path":path,"taken":true}));
        assert_eq!(
            std::fs::read_to_string(path.join("keep")).unwrap(),
            "original"
        );
        std::fs::write(dir.join("file"), "text").unwrap();
        assert!(create("file").unwrap_err().contains("taken"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(&path, dir.join("link")).unwrap();
            symlink(dir.join("missing"), dir.join("broken")).unwrap();
            assert!(create("link").is_err());
            assert!(create("broken").is_err());
        }
    }

    #[test]
    fn takes_the_window_s_own_argument_names() {
        let params = json!({"agent": "codex", "id": "abc"});
        assert_eq!(
            dispatch(&core(), "session_title", params, no_output).unwrap(),
            Value::Null
        );
        let dir = Scratch::new("protocol-dirs");
        std::fs::create_dir_all(dir.join("one")).unwrap();
        let dirs = dispatch(&core(), "list_dirs", json!({"path": dir.path()}), no_output).unwrap();
        assert_eq!(dirs[0]["name"], "one");
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_s_bytes_come_back_labelled_with_its_id() {
        let core = core();
        let frames = Arc::new(Mutex::new(Vec::<Message>::new()));
        let params = json!({"project": "/tmp", "cols": 80, "rows": 24});
        let id = dispatch(&core, "pty_shell", params, {
            let frames = Arc::clone(&frames);
            move |id: &str| {
                let id = id.to_string();
                Box::new(move |bytes: &[u8]| {
                    frames.lock().unwrap().push(Message::output(&id, bytes));
                    true
                })
            }
        })
        .unwrap();
        let id = id.as_str().unwrap().to_string();
        dispatch(
            &core,
            "pty_write",
            json!({"id": id, "data": "echo marker-$((40+2))\nexit\n"}),
            no_output,
        )
        .unwrap();
        // The shell is the system's `sh`, which reads no startup files before
        // it reads the line; the bound is only for a shell that never answers.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        let mut text = String::new();
        while std::time::Instant::now() < deadline {
            text = frames
                .lock()
                .unwrap()
                .iter()
                .filter_map(|frame| match frame {
                    Message::Event { event, payload, .. } => output_bytes(event, payload),
                    _ => None,
                })
                .map(|(frame_id, bytes)| {
                    assert_eq!(frame_id, id);
                    String::from_utf8_lossy(&bytes).to_string()
                })
                .collect();
            if text.contains("marker-42") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(text.contains("marker-42"), "{text}");
    }

    #[test]
    fn sessions_held_answers_the_window_s_rows_and_a_read_mark_reaches_the_window() {
        let home = crate::scratch::Scratch::new("protocol-sessions-held");
        let heard = Arc::new(Recorder::default());
        let core = Core::in_home(heard.clone(), home.path().to_path_buf());

        // With no window, nothing runs here and nothing is held.
        let none = dispatch(&core, "sessions_held", Value::Null, no_output).unwrap();
        assert_eq!(none, json!({ "rows": [] }));

        let row = |token: &str, project: &str| {
            serde_json::from_value::<crate::sessions_held::HeldRow>(json!({
                "token": token, "project": project, "title": "Fix the relay",
                "harness": "claude", "conversation": "c-1", "harnessAccount": null,
                "started": 1, "lastTurn": 2, "running": false, "cwd": null,
                "run": "int-7", "model": "opus", "mode": "default", "unread": true,
                "terminal": false, "waits": "question"
            }))
            .unwrap()
        };
        core.sessions_held_here(vec![
            row("t-1", "/work/chord"),
            row("t-2", "chord://m-2/srv"),
        ]);
        let summary =
            dispatch(&core, "sessions_held", json!({"phoneList":true}), no_output).unwrap();
        let phone = &summary["rows"][0];
        assert_eq!(phone["historyByToken"], true);
        assert_eq!(phone["waits"], "question");
        assert!(phone.get("earlier").is_none());
        let mut moved = row("t-1", "/work/chord");
        moved.earlier = true;
        moved.inactive = Some(false);
        assert_eq!(phone_row(&moved)["earlier"], true);
        assert_eq!(phone_row(&moved)["inactive"], false);
        assert!(phone.get("conversation").is_none() && phone.get("model").is_none());
        let history = history_params(
            &core,
            json!({"heldToken":"t-1","configDir":"ignored","session":"wrong"}),
        )
        .unwrap();
        assert_eq!(history["session"], "c-1");
        assert_eq!(history["project"], "/work/chord");
        assert!(history["configDir"].is_null());
        assert!(history_params(&core, json!({"heldToken":"gone"})).is_err());

        let held = dispatch(&core, "sessions_held", Value::Null, no_output).unwrap();
        let rows = held["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{held}");
        assert_eq!(rows[0]["token"], "t-1");
        assert_eq!(rows[0]["run"], "int-7");
        assert_eq!(rows[0]["waits"], "question");
        assert_eq!(rows[0]["unread"], true);

        let refused = dispatch(
            &core,
            "sessions_held_read",
            json!({ "token": "t-2" }),
            no_output,
        );
        assert!(
            refused.is_err(),
            "a session of another machine is not held here"
        );
        dispatch(
            &core,
            "sessions_held_read",
            json!({ "token": "t-1" }),
            no_output,
        )
        .unwrap();
        let held = dispatch(&core, "sessions_held", Value::Null, no_output).unwrap();
        assert_eq!(held["rows"][0]["unread"], false);
        assert_eq!(held["rows"][0]["seenTurn"], 2);

        let events = heard.events.lock().unwrap().clone();
        let told: Vec<&Value> = events
            .iter()
            .filter(|(event, _)| event == crate::sessions_held::SESSIONS_HELD)
            .map(|(_, payload)| payload)
            .collect();
        assert_eq!(
            told.len(),
            2,
            "told when the window reported, and when read"
        );
        assert_eq!(told[0]["rows"][0]["unread"], true);
        assert_eq!(told[1]["rows"][0]["unread"], false);
        // The window starts another turn before handling the read event.
        let mut next = row("t-1", "/work/chord");
        next.last_turn = Some(3);
        core.sessions_held_here(vec![next]);
        assert!(core.sessions_held()[0].unread);
        assert!(events.iter().any(|(event, payload)| {
            event == crate::sessions_held::SESSIONS_HELD_READ
                && payload == &json!({ "token": "t-1", "turn": 2 })
        }));

        core.sessions_held_read("t-1", None).unwrap();
        let told_again = heard
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(event, _)| event == crate::sessions_held::SESSIONS_HELD)
            .count();
        assert_eq!(told_again, 4, "the report's unread row, then read again");
        dispatch(
            &core,
            "sessions_held_unread",
            json!({ "token": "t-1" }),
            no_output,
        )
        .unwrap();
        assert!(core.sessions_held()[0].unread);
        assert!(dispatch(
            &core,
            "sessions_held_unread",
            json!({ "token": "t-2" }),
            no_output
        )
        .is_err());
        assert!(heard
            .events
            .lock()
            .unwrap()
            .iter()
            .any(
                |(event, payload)| event == crate::sessions_held::SESSIONS_HELD_UNREAD
                    && payload["token"] == "t-1"
            ));
        core.sessions_held_read("t-1", None).unwrap();
        assert!(!core.sessions_held()[0].unread);
    }

    #[test]
    fn sessions_held_resume_starts_no_session_that_runs_lacks_a_conversation_or_is_not_held() {
        let home = crate::scratch::Scratch::new("protocol-sessions-held-resume");
        let core = Core::in_home(Arc::new(Recorder::default()), home.path().to_path_buf());
        let row = |token: &str, run: Option<&str>, conversation: Option<&str>| {
            serde_json::from_value::<crate::sessions_held::HeldRow>(json!({
                "token": token, "project": "/work/chord", "title": null,
                "harness": "claude-code", "conversation": conversation,
                "harnessAccount": null, "started": null, "lastTurn": null,
                "running": false, "cwd": null, "run": run
            }))
            .unwrap()
        };
        core.sessions_held_here(vec![
            row("t-runs", Some("int-1"), Some("c-1")),
            row("t-fresh", None, None),
            crate::sessions_held::HeldRow {
                terminal: true,
                ..row("t-terminal", None, Some("c-terminal"))
            },
        ]);
        let resume = |token: &str| {
            dispatch(
                &core,
                "sessions_held_resume",
                json!({ "token": token }),
                no_output,
            )
            .unwrap_err()
        };
        assert!(resume("t-runs").contains("runs already"));
        assert!(resume("t-fresh").contains("no conversation"));
        assert!(resume("t-terminal").contains("terminal session"));
        assert!(resume("t-gone").contains("no session held"));
    }

    #[test]
    fn relay_history_follows_logged_starts_forward_across_continuations() {
        let home = crate::scratch::Scratch::new("relay-continuations");
        let core = Core::in_home(Arc::new(Recorder::default()), home.path().to_path_buf());
        core.usage_log(
            "kid",
            json!({"kind":"start","id":"first","starter":"lead"})
                .as_object()
                .unwrap()
                .clone(),
            None,
        )
        .unwrap();
        let data = json!({
            "tokens":{
                "first":{"token":"kid","project":"/work"},
                "fresh":{"token":"kid","project":"/work"},
                "replacement":{"token":"new","project":"/work"},
                "unrelated":{"token":"kid","project":"/work"}
            },
            "continuations":{
                "fresh":{"from":"first"},
                "replacement":{"back":"fresh"},
                "first":{"back":"replacement"}
            }
        });
        std::fs::write(
            crate::session_store::store_path(home.path()),
            data.to_string(),
        )
        .unwrap();
        let result = dispatch(&core, "session_store_get", Value::Null, no_output).unwrap();
        assert_eq!(result["data"]["usageOwners"]["replacement"], "lead");
        assert_eq!(
            result["data"]["usageStarters"],
            json!(["first", "fresh", "replacement"])
        );
    }

    #[test]
    fn relay_history_supplements_the_desktop_and_respects_explicit_detachments() {
        let home = crate::scratch::Scratch::new("relay-starters");
        let core = Core::in_home(Arc::new(Recorder::default()), home.path().to_path_buf());
        let path = crate::session_store::store_path(home.path());
        let mut data = json!({"tokens":{
            "first":{"token":"kid","project":"/work"},
            "main":{"token":"kid","project":"/work"},
            "second":{"token":"other","project":"/work"},
            "unknown":{"token":"uncertain","project":"/work"}
        }, "quarantined":["unknown"]});
        for (token, id) in [("kid", Some("first")), ("other", None), ("uncertain", None)] {
            core.usage_log(
                token,
                json!({"kind":"start","id":id,"starter":"lead"})
                    .as_object()
                    .unwrap()
                    .clone(),
                None,
            )
            .unwrap();
        }
        let get = || {
            dispatch(&core, "session_store_get", Value::Null, no_output).unwrap()["data"].clone()
        };
        for desktop in [None, Some(json!({"rows":{}, "waiting":{}}))] {
            if let Some(desktop) = desktop {
                data["desktop"] = desktop;
            }
            std::fs::write(&path, data.to_string()).unwrap();
            assert_eq!(get()["usageStarters"], json!(["first", "second"]));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), data.to_string());
        }
        data["desktop"]["starters"] = json!({"local":"parent"});
        data["desktop"]["detached"] = json!({"first":"kid"});
        std::fs::write(&path, data.to_string()).unwrap();
        assert_eq!(get()["usageStarters"], json!(["second"]));
        data["desktop"]["detached"] = json!({"first":"old-binding"});
        std::fs::write(&path, data.to_string()).unwrap();
        assert_eq!(get()["usageStarters"], json!(["first", "second"]));
    }

    #[test]
    fn session_store_dispatches_get_hand_over_and_update() {
        let home = crate::scratch::Scratch::new("protocol-session-store");
        let core = Core::in_home(Arc::new(Recorder::default()), home.path().to_path_buf());

        let initial = dispatch(&core, "session_store_get", Value::Null, no_output).unwrap();
        assert_eq!(initial["stored"], Value::Bool(false));

        let handed = dispatch(
            &core,
            "session_store_hand_over",
            json!({
                "held": {
                    "mine": { "/srv/app": ["s1"] },
                    "names": { "s1": "Initial" },
                    "ownNames": ["s1"],
                    "placeholderNames": [],
                    "tokens": { "s1": { "token": "tok-1", "project": "/srv/app" } }
                }
            }),
            no_output,
        )
        .unwrap();
        assert_eq!(handed["stored"], Value::Bool(true));
        assert_eq!(handed["data"]["mine"]["/srv/app"], json!(["s1"]));
        assert_eq!(handed["data"]["names"]["s1"], json!("Initial"));
        assert_eq!(handed["data"]["tokens"]["s1"]["token"], json!("tok-1"));

        let updated = dispatch(
            &core,
            "session_store_update",
            json!({
                "change": { "op": "adopt", "project": "/srv/app", "id": "s2" },
                "baseVersion": 0
            }),
            no_output,
        )
        .unwrap();
        assert_eq!(updated["data"]["mine"]["/srv/app"], json!(["s1", "s2"]));
        assert_eq!(updated["revision"], json!(2));
        assert_eq!(updated["data"]["versions"]["s2"], json!(1));

        // Disown s2 (version 1 -> 2), then a stale retry with baseVersion 0 conflicts.
        dispatch(
            &core,
            "session_store_update",
            json!({
                "change": { "op": "disown", "project": "/srv/app", "id": "s2" },
                "baseVersion": 1
            }),
            no_output,
        )
        .unwrap();
        let conflict = dispatch(
            &core,
            "session_store_update",
            json!({
                "change": { "op": "adopt", "project": "/srv/app", "id": "s2" },
                "baseVersion": 0
            }),
            no_output,
        )
        .unwrap();
        assert_eq!(conflict["conflict"], json!(true));
        assert_eq!(conflict["revision"], json!(3));
        assert_eq!(conflict["entry"]["id"], json!("s2"));
        assert_eq!(conflict["entry"]["version"], json!(2));
        assert_eq!(conflict["entry"]["tombstonedIn"], json!(["/srv/app"]));
    }

    #[test]
    fn goals_dispatch_set_pause_resume_and_clear_through_their_engine() {
        let home = crate::scratch::Scratch::new("protocol-goals");
        let recorder = Arc::new(Recorder::default());
        let (registry, engine) = crate::api::tests::goaled_registry();
        let core = Core::at_home_with_registry(
            Arc::clone(&recorder) as Arc<dyn crate::events::Sink>,
            Some(home.path().to_path_buf()),
            registry,
        );
        let goal = |method: &str, params: Value| dispatch(&core, method, params, no_output);
        let told = || {
            std::mem::take(&mut *recorder.events.lock().unwrap())
                .into_iter()
                .filter(|(event, _)| event.starts_with("goal_"))
                .collect::<Vec<_>>()
        };
        let conversation = "protocol-goal-scripted";

        // A goal is kept in the store, which must be there first.
        assert!(goal(
            "goal_set",
            json!({ "objective": "ship", "conversation": conversation, "harness": "goaled" })
        )
        .is_err());
        dispatch(
            &core,
            "session_store_hand_over",
            json!({ "held": {} }),
            no_output,
        )
        .unwrap();
        told();

        let set = goal(
            "goal_set",
            json!({ "conversation": conversation, "harness": "goaled",
                    "objective": "  make the tests pass " }),
        )
        .unwrap();
        assert_eq!(set["objective"], json!("make the tests pass"));
        assert_eq!(set["status"], json!("active"));
        assert_eq!(set["origin"], json!("user"));
        assert_eq!(set["engine"], json!("native"));
        assert_eq!(set.get("budget"), None);
        assert_eq!(set["tries"], json!(0));
        assert_eq!(set["paused"], json!(false));
        let events = told();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, crate::goals::GOAL_CHANGED);
        assert_eq!(events[0].1["conversation"], json!(conversation));
        assert_eq!(events[0].1["goal"], set);
        let stored = dispatch(&core, "session_store_get", Value::Null, no_output).unwrap();
        assert_eq!(stored["data"]["goals"][conversation], set);

        // A request about the goal names the setting of it it is for.
        let unnamed = json!({ "conversation": conversation, "harness": "goaled" });
        assert!(goal("goal_pause", unnamed).is_err());
        let named = json!({ "conversation": conversation, "harness": "goaled",
                            "generation": set["generation"] });
        let paused = goal("goal_pause", named.clone()).unwrap();
        assert_eq!(paused["paused"], json!(true));
        assert_eq!(told().len(), 1);
        // Pausing a paused goal changes nothing and tells nothing.
        assert_eq!(goal("goal_pause", named.clone()).unwrap(), paused);
        assert!(told().is_empty());
        let resumed = goal("goal_resume", named.clone()).unwrap();
        assert_eq!(resumed["paused"], json!(false));
        assert_eq!(told().len(), 1);

        assert_eq!(goal("goal_clear", named.clone()).unwrap(), json!(true));
        let events = told();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, crate::goals::GOAL_CLEARED);
        assert_eq!(events[0].1, json!({ "conversation": conversation }));
        assert_eq!(goal("goal_clear", named.clone()).unwrap(), json!(false));
        assert!(goal("goal_pause", named.clone()).is_err());
        assert!(goal("goal_resume", named.clone()).is_err());

        // A clear made for a goal since set again leaves the new one.
        let again = goal(
            "goal_set",
            json!({ "conversation": conversation, "harness": "goaled", "objective": "ship" }),
        )
        .unwrap();
        told();
        assert!(goal("goal_clear", named).is_err());
        assert!(told().is_empty());
        let stored = dispatch(&core, "session_store_get", Value::Null, no_output).unwrap();
        assert_eq!(stored["data"]["goals"][conversation], again);

        // The harness's own engine was asked for each request carried out,
        // in order, about the setting of the goal it was for.
        use crate::goals::Ask;
        let generation = |goal: &Value| goal["generation"].as_str().unwrap().to_string();
        assert_eq!(
            crate::api::tests::asked_for(&engine, conversation),
            [
                (Ask::Set, generation(&set)),
                (Ask::Pause, generation(&set)),
                (Ask::Resume, generation(&set)),
                (Ask::Clear, generation(&set)),
                (Ask::Set, generation(&again)),
            ]
        );
        // The sets and the resume went to the session as the objective,
        // the pause and the clear as clears.
        let objective = Some("make the tests pass".to_string());
        assert_eq!(
            engine.waiting(),
            [
                objective.clone(),
                None,
                objective,
                None,
                Some("ship".to_string())
            ]
        );
    }

    #[test]
    fn a_goal_is_run_by_whom_its_harness_says_and_has_a_budget_only_where_it_keeps_one() {
        let home = crate::scratch::Scratch::new("protocol-goal-engines");
        let core = Core::in_home(Arc::new(Recorder::default()), home.path().to_path_buf());
        dispatch(
            &core,
            "session_store_hand_over",
            json!({ "held": {} }),
            no_output,
        )
        .unwrap();
        let set = |harness: &str, budget: Option<u64>| {
            dispatch(
                &core,
                "goal_set",
                json!({ "conversation": format!("protocol-engine-{harness}"), "harness": harness,
                        "objective": "ship", "budget": budget }),
                no_output,
            )
        };
        assert_eq!(set("claude-code", None).unwrap()["engine"], json!("native"));
        assert_eq!(set("antigravity", None).unwrap()["engine"], json!("chord"));
        let refused = set("claude-code", Some(1000)).unwrap_err();
        assert_eq!(refused, "Claude Code keeps no budget for a goal");
        let claude = set("claude-code", None).unwrap();
        let budget = dispatch(
            &core,
            "goal_budget",
            json!({ "conversation": "protocol-engine-claude-code", "harness": "claude-code",
                    "generation": claude["generation"], "budget": 1000 }),
            no_output,
        );
        assert_eq!(
            budget.unwrap_err(),
            "Claude Code keeps no budget for a goal"
        );
        assert!(set("antigravity", Some(1000)).is_err());
        assert!(set("nothing-such", None).is_err());
        assert!(dispatch(
            &core,
            "goal_set",
            json!({ "conversation": "protocol-goal-empty", "harness": "codex", "objective": "  " }),
            no_output,
        )
        .is_err());
        // Codex takes a goal, with a budget, only in a session running in
        // Chord.
        for budget in [None, Some(9)] {
            assert_eq!(
                set("codex", budget).unwrap_err(),
                "Codex takes a goal in a session running in Chord"
            );
        }
    }
}
