//! A paired phone names an offer issued by this host. Only the host
//! supplies the line, the run, the working directory and the author.
#[path = "phone_command_receipts.rs"]
mod receipts;

use super::{
    phone,
    phone_command_offers::{visible, Blocks, Line},
    Core,
};
use crate::{
    caller, held_moves,
    integrated::{self, CommandState},
    sessions_held::HeldRow,
};
use receipts::State;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
};
use uuid::Uuid;

const STALE: &str = "offer";
const MOVED: &str = "folder";
pub(crate) const CLOSED: &str = "session";
pub(crate) const ACCOUNT: &str = "account";
pub(crate) const REMOVED: &str = "removed";

fn explanation(reason: &str) -> &'static str {
    match reason {
        MOVED => "The command folder changed.",
        STALE => "The agent no longer offers this command.",
        ACCOUNT => "The account could not confirm this phone.",
        REMOVED => "This phone no longer has access.",
        _ => "This session is no longer available.",
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct List {
    token: String,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    id: String,
    token: String,
    offer: String,
    folder: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Query {
    id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    token: String,
    conversation: String,
    agent: String,
    project: String,
    cwd: Option<String>,
    account: Option<String>,
    config: Option<String>,
    folder: String,
    identity: Value,
    run: Option<String>,
}

impl Scope {
    fn matches(&self, row: &HeldRow) -> bool {
        !row.terminal
            && row.token == self.token
            && row.harness == self.agent
            && row.project == self.project
            && row.cwd == self.cwd
            && row.harness_account == self.account
            && row.conversation.as_ref() == Some(&self.conversation)
            && (row.run.is_none() || row.run == self.run)
    }

    fn live(&self, core: &Core) -> Result<Blocks, String> {
        match &self.run {
            Some(id) => integrated::phone_blocks(&core.integrated, id, &self.conversation),
            None => Ok(Blocks::default()),
        }
    }

    /// The cache lock belongs to this conversation alone. No session or
    /// ticket lock is held while locating, reading or parsing the record.
    fn history(&self, core: &Core, live: &Blocks) -> Option<Saved> {
        if live.before == Some(0) {
            return None;
        }
        let registry = core.registry.snapshot();
        let (records, mut ctx) = core.records(&registry, &self.agent, self.config.as_deref())?;
        let project = Path::new(&self.project);
        let cwd = self.cwd.as_deref().map(Path::new);
        let manifest = registry.manifest_hash(&self.agent);
        let caches = &core.phone_starts.offers;
        if let Some(key) =
            ReplayKey::new(&ctx, project, cwd, &self.conversation).filter(|_| self.run.is_none())
        {
            let blocks = caches.idle_replay(key, || {
                ctx.images_apart = true;
                records.history(&ctx, project, cwd, &self.conversation)
            })?;
            return Some(Saved {
                version: Version {
                    file: None,
                    before: None,
                    manifest: manifest.map(str::to_owned),
                },
                blocks,
            });
        }
        let slot = caches
            .histories
            .lock()
            .unwrap()
            .entry(self.token.clone())
            .or_default()
            .clone();
        let mut cached = slot.lock().unwrap();
        let file = if manifest.is_some() {
            None
        } else {
            let path = records.command_file(&ctx, project, cwd, &self.conversation)?;
            Some(Record::read(&path, ctx.held.at(&self.conversation, None))?)
        };
        let version = Version {
            file,
            before: live.before,
            manifest: manifest.map(str::to_owned),
        };
        let mut source = self.clone();
        if version.file.is_some() {
            source.run = None;
        }
        if let Some((scope, saved)) = cached.as_ref() {
            if *scope == source
                && saved.version.file == version.file
                && saved.version.manifest == version.manifest
                && (version.file.is_some() || live.before == saved.version.before)
            {
                return Some(Saved {
                    version,
                    blocks: saved.blocks.clone(),
                });
            }
        }
        let blocks = if manifest.is_some() {
            // ACP gives no timestamps. Only this run's opening load can
            // prove that a reply predates it.
            Blocks::saved(live.replay.as_deref()?, false)
        } else {
            ctx.images_apart = true;
            let history = records
                .history(&ctx, project, cwd, &self.conversation)
                .ok()?;
            Blocks::saved(&history, true)
        };
        if !version.current(live, ctx.held, &self.conversation) {
            return None;
        }
        let saved = Saved {
            blocks: Arc::new(blocks),
            version,
        };
        *cached = Some((source, saved.clone()));
        Some(saved)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Record {
    path: PathBuf,
    stamp: crate::history_read_cache::Stamp,
    at: Option<String>,
}

impl Record {
    fn read(path: &Path, at: Option<String>) -> Option<Self> {
        Some(Self {
            path: path.into(),
            stamp: crate::history_read_cache::Stamp::read(path)?,
            at,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Version {
    file: Option<Record>,
    before: Option<u64>,
    manifest: Option<String>,
}

impl Version {
    fn current(&self, live: &Blocks, held: &crate::rewind::Held, session: &str) -> bool {
        self.before == live.before
            && self.file.as_ref().is_none_or(|stamp| {
                Record::read(&stamp.path, held.at(session, None)).as_ref() == Some(stamp)
            })
    }
}

#[derive(Clone)]
struct Saved {
    version: Version,
    blocks: Arc<Blocks>,
}

/// ACP has no transcript stamp. Ordinary history loads supply the idle
/// snapshot. Starting a session invalidates it even when no phone observes
/// the run. A saved command must match the new session's own opening load.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ReplayKey {
    harness: String,
    manifest: String,
    account: PathBuf,
    folder: PathBuf,
    session: String,
}

impl ReplayKey {
    fn new(
        ctx: &crate::records::RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
    ) -> Option<Self> {
        let harness = ctx.harness.id.as_ref();
        Some(Self {
            manifest: ctx.registry.manifest_hash(harness)?.into(),
            harness: harness.into(),
            account: ctx.dir.clone(),
            folder: cwd.unwrap_or(project).into(),
            session: session.into(),
        })
    }
}

type IdleReplay = Arc<OnceLock<Option<Arc<Blocks>>>>;
type HistorySlot = Arc<Mutex<Option<(Scope, Saved)>>>;

fn directory(folder: &str) -> Option<Value> {
    let path = Path::new(folder);
    if !path.is_absolute() || !visible(folder) {
        return None;
    }
    let canonical = dunce::canonicalize(path).ok()?;
    Some(json!([canonical.to_str()?, phone::identity(&canonical)?]))
}

#[derive(Debug, PartialEq, Eq)]
struct Ticket {
    scope: Scope,
    line: Line,
    live: bool,
    issued: u64,
    id: String,
}

/// Both phones see the same id until it is taken. A new review can
/// authorize another run. A restart invalidates every outstanding sheet.
pub(super) struct Offers {
    host: String,
    tickets: Mutex<Tickets>,
    histories: Mutex<HashMap<String, HistorySlot>>,
    idle: Mutex<HashMap<ReplayKey, IdleReplay>>,
    updates: receipts::Updates,
}

#[derive(Default)]
struct Tickets {
    issued: HashMap<String, Vec<Ticket>>,
    spent: HashMap<String, u64>,
}

impl Default for Offers {
    fn default() -> Self {
        Self {
            host: Uuid::new_v4().simple().to_string(),
            tickets: Default::default(),
            histories: Default::default(),
            idle: Default::default(),
            updates: Default::default(),
        }
    }
}

impl Offers {
    /// Drop cached records and open sheets when the phone loses a session.
    /// A slow load can finish in its detached slot without holding up removal.
    pub(super) fn retain_held(&self, rows: &[HeldRow]) {
        let mut tokens = HashSet::new();
        let mut sessions = HashSet::new();
        for row in rows.iter().filter(|row| !row.terminal) {
            if let Some(session) = row.conversation.as_deref() {
                tokens.insert(row.token.as_str());
                let folder = row.cwd.as_deref().unwrap_or(&row.project);
                sessions.insert((row.harness.as_str(), session, Path::new(folder)));
            }
        }
        self.histories
            .lock()
            .unwrap()
            .retain(|token, _| tokens.contains(token.as_str()));
        self.tickets
            .lock()
            .unwrap()
            .issued
            .retain(|token, _| tokens.contains(token.as_str()));
        self.idle.lock().unwrap().retain(|key, _| {
            sessions.contains(&(
                key.harness.as_str(),
                key.session.as_str(),
                key.folder.as_path(),
            ))
        });
    }

    fn idle_replay(
        &self,
        key: ReplayKey,
        read: impl FnOnce() -> Result<integrated::History, String>,
    ) -> Option<Arc<Blocks>> {
        let slot = self
            .idle
            .lock()
            .unwrap()
            .entry(key.clone())
            .or_default()
            .clone();
        let blocks = slot.get_or_init(|| read().ok().map(|h| Arc::new(Blocks::saved(&h, false))));
        if blocks.is_none() {
            // Share the failure among these callers. A later request can
            // try again unless another history load already supplied it.
            let mut idle = self.idle.lock().unwrap();
            if idle
                .get(&key)
                .is_some_and(|current| Arc::ptr_eq(current, &slot))
            {
                idle.remove(&key);
            }
        }
        blocks.clone()
    }

    pub(super) fn starting(&self, agent: &str, session: &str) {
        self.idle
            .lock()
            .unwrap()
            .retain(|key, _| key.harness != agent || key.session != session);
    }

    pub(super) fn remember(
        &self,
        ctx: &crate::records::RecordsCtx,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        history: &integrated::History,
    ) {
        if let Some(key) = ReplayKey::new(ctx, project, cwd, session) {
            let blocks = Arc::new(Blocks::saved(history, false));
            self.idle
                .lock()
                .unwrap()
                .insert(key, Arc::new(OnceLock::from(Some(blocks))));
        }
    }

    fn issue(&self, scope: Scope, live: Blocks, history: &Blocks) -> Vec<Value> {
        let mut cache = self.tickets.lock().unwrap();
        let tickets = cache.issued.entry(scope.token.clone()).or_default();
        let now = super::now_secs();
        // An offer id cannot outlive a refusal for a request using it.
        let mut prior: HashMap<_, _> = std::mem::take(tickets)
            .into_iter()
            .filter(|t| t.scope == scope && now.saturating_sub(t.issued) < receipts::LIFETIME)
            .map(|t| ((t.live, t.line), (t.id, t.issued)))
            .collect();
        let mut list = Vec::new();
        let mut bytes = 0;
        for (is_live, line) in live.lines().map(|l| (true, l)).chain(
            history
                .lines()
                .filter(|l| !live.shadows(l))
                .map(|l| (false, l)),
        ) {
            bytes += line.block.len() + line.text.len();
            if bytes > 256 * 1024 || list.len() == 1024 {
                break;
            }
            let (id, issued) = prior
                .remove(&(is_live, line.clone()))
                .unwrap_or_else(|| (format!("{}{}", self.host, Uuid::new_v4().simple()), now));
            list.push(
                json!({"offer":id, "block":line.block, "index":line.index, "command":line.text}),
            );
            tickets.push(Ticket {
                scope: scope.clone(),
                line: line.clone(),
                live: is_live,
                issued,
                id,
            });
        }
        list.reverse();
        list
    }

    fn take(&self, request: &Request) -> Result<Ticket, &'static str> {
        if !request.offer.starts_with(&self.host) {
            return Err("restart");
        }
        let mut cache = self.tickets.lock().unwrap();
        let now = super::now_secs();
        cache
            .spent
            .retain(|_, issued| now.saturating_sub(*issued) < receipts::LIFETIME);
        if cache.spent.contains_key(&request.offer) {
            return Err("spent");
        }
        let tickets = cache.issued.get_mut(&request.token).ok_or(STALE)?;
        let at = tickets
            .iter()
            .position(|t| t.id == request.offer)
            .ok_or(STALE)?;
        let ticket = tickets.swap_remove(at);
        if super::now_secs().saturating_sub(ticket.issued) >= receipts::LIFETIME {
            return Err("expired");
        }
        cache.spent.insert(ticket.id.clone(), ticket.issued);
        Ok(ticket)
    }
}

impl Core {
    pub(crate) fn run_device(&self) -> Result<String, String> {
        caller::device()
            .filter(|id| caller::phone() && self.phone_allowed(id))
            .ok_or_else(|| "Only a paired phone can use command offers.".into())
    }

    fn phone_scope(&self, token: &str) -> Result<Scope, &'static str> {
        let rows = self.sessions_held();
        let row = self
            .phone_rows(&rows)
            .iter()
            .find(|row| row.token == token && !row.terminal)
            .cloned()
            .ok_or(CLOSED)?;
        let conversation = row.conversation.clone().ok_or(CLOSED)?;
        self.check_move(Some(token), Some(&conversation))
            .map_err(|_| CLOSED)?;
        let registry = self.registry.snapshot();
        let protocol = registry
            .adapter_for(&row.harness)
            .and_then(|h| h.integrated())
            .ok_or(CLOSED)?;
        if !protocol.takes_command_results() {
            return Err(CLOSED);
        }
        let folder = row.cwd.clone().unwrap_or_else(|| row.project.clone());
        let identity = directory(&folder).ok_or(MOVED)?;
        let run = self.live_run(token);
        if row.run.is_some() && row.run != run {
            return Err(CLOSED);
        }
        let config = if let Some(id) = &run {
            let actual = self.run(id).map_err(|_| CLOSED)?;
            if actual.agent != row.harness
                || actual.token.as_deref() != Some(token)
                || integrated::conversation(&self.integrated, id).as_ref() != Ok(&conversation)
            {
                return Err(CLOSED);
            }
            if actual.project.to_str() != Some(&row.project)
                || actual.cwd.as_deref().unwrap_or(&actual.project).to_str() != Some(&folder)
            {
                return Err(MOVED);
            }
            actual.config_dir
        } else {
            if self.token_live(token) {
                return Err(CLOSED);
            }
            let directory = row
                .harness_account
                .as_deref()
                .map(|name| self.account_dir(name, &row.harness))
                .transpose()
                .map_err(|_| CLOSED)?
                .flatten();
            self.session_login(
                &row.harness,
                Some(&conversation),
                Some(token),
                directory.as_deref(),
                None,
                true,
            )
            .map_err(|_| CLOSED)?
            .directory
        };
        Ok(Scope {
            token: row.token,
            conversation,
            agent: row.harness,
            project: row.project,
            cwd: row.cwd,
            account: row.harness_account,
            config,
            folder,
            identity,
            run,
        })
    }

    pub(crate) fn phone_command_offers(&self, List { token }: List) -> Result<Value, String> {
        self.run_device()?;
        let scope = self.phone_scope(&token)?;
        let initial = scope.live(self)?;
        let history = scope.history(self, &initial);
        let live = scope.live(self)?;
        let history = history
            .filter(|read| read.version.before == live.before)
            .map(|read| read.blocks)
            .unwrap_or_default();
        let mut result =
            json!({"folder":scope.folder, "run":scope.run, "conversation":scope.conversation});
        result["offers"] = Value::Array(self.phone_starts.offers.issue(scope, live, &history));
        Ok(result)
    }

    pub(crate) fn phone_snapshot(&self, id: &str, snapshot: &mut Value) {
        let Ok(run) = self.run(id) else { return };
        let registry = self.registry.snapshot();
        let Some(harness) = registry.adapter_for(&run.agent) else {
            return;
        };
        snapshot["phoneFolder"] = json!(run.cwd.as_ref().unwrap_or(&run.project).to_str());
        snapshot["phoneRecords"] = json!(harness.records().is_some());
        snapshot["phoneCommands"] = json!(harness
            .integrated()
            .is_some_and(|p| p.takes_command_results()));
    }

    pub(super) fn remove_command_lookups(&self, gone: impl Fn(&str) -> bool) {
        if let Some(home) = self.home() {
            if let Err(error) = receipts::removed(home, gone) {
                eprintln!("chord: cannot remove phone lookups: {error}");
            }
        }
    }

    pub(crate) fn phone_command_state(&self, Query { id }: Query) -> Result<Value, String> {
        let device = self.run_device()?;
        let host = &self.phone_starts.offers.host;
        self.phone_starts.offers.updates.access(
            self.home().ok_or(CLOSED)?,
            &device,
            &id,
            host,
            |r, _| Ok(r.report(host, None)),
        )
    }

    pub(crate) fn phone_command_run(&self, request: Request) -> Result<Value, String> {
        let device = self.run_device()?;
        if request.token.len() > 1024 || request.folder.len() > 32768 || request.offer.len() > 64 {
            return Err("Invalid command request.".into());
        }
        let home = self.home().ok_or(CLOSED)?;
        let host = &self.phone_starts.offers.host;
        if let Some(answer) = self.phone_starts.offers.updates.access(
            home,
            &device,
            &request.id,
            host,
            |r, new| r.begin(new, &request, host),
        )? {
            return Ok(answer);
        }
        let reason = self.accept_offer(&request, &device).err();
        // A storage error after handoff is never a definite refusal.
        Ok(self
            .phone_starts
            .offers
            .updates
            .access(home, &device, &request.id, host, |r, _| {
                Ok(r.report(host, reason))
            })
            .unwrap_or_else(|_| json!({"state":"unknown","reason":null})))
    }

    fn accept_offer(&self, request: &Request, device: &str) -> Result<(), &'static str> {
        let mut ticket = self.phone_starts.offers.take(request)?;
        let scope = &mut ticket.scope;
        if request.folder != scope.folder {
            return Err(MOVED);
        }
        let current = self.phone_scope(&request.token)?;
        if current.folder != scope.folder || current.identity != scope.identity {
            return Err(MOVED);
        }
        if *scope != current {
            return Err(CLOSED);
        }
        if scope.run.is_none() {
            if !self.phone_allowed(device) {
                return Err(REMOVED);
            }
            if !scope
                .history(self, &Blocks::default())
                .is_some_and(|saved| saved.blocks.contains(&ticket.line))
            {
                return Err(STALE);
            }
            let started = self
                .sessions_held_resume(&request.token)
                .map_err(|_| CLOSED)?;
            let session = integrated::ready(&self.integrated, &started.id).map_err(|_| CLOSED)?;
            scope.run = Some(started.id);
            if scope.conversation != session || *scope != self.phone_scope(&request.token)? {
                return Err(CLOSED);
            }
        }
        let id = scope.run.clone().ok_or(CLOSED)?;
        self.goes_on_here(&id).map_err(|_| CLOSED)?;
        let saved = if ticket.live {
            None
        } else {
            let live = scope.live(self).map_err(|_| CLOSED)?;
            let saved = scope.history(self, &live).ok_or(STALE)?;
            if !saved.blocks.contains(&ticket.line) || live.shadows(&ticket.line) {
                return Err(STALE);
            }
            Some(saved.version)
        };
        let command = Command {
            saved,
            core: self.phone_starts.host.get().ok_or(CLOSED)?.clone(),
            device: device.into(),
            dropped: None,
            ticket,
            id: request.id.clone(),
        };
        integrated::phone_command_run(&self.integrated, &id, command).map_err(
            |error| match error.as_str() {
                STALE => STALE,
                MOVED => MOVED,
                REMOVED => REMOVED,
                _ => CLOSED,
            },
        )?;
        self.fork_said(&id);
        Ok(())
    }
}

/// Held by the session until the command ends. It never keeps the core alive.
#[derive(Debug)]
pub(crate) struct Command {
    core: Weak<Core>,
    pub(crate) device: String,
    dropped: Option<&'static str>,
    ticket: Ticket,
    saved: Option<Version>,
    pub(crate) id: String,
}

impl Command {
    pub(crate) fn text(&self) -> &str {
        &self.ticket.line.text
    }

    pub(crate) fn dropped(&mut self, reason: &'static str) -> integrated::Event {
        self.dropped = Some(reason);
        integrated::Event::Command {
            command: self.id.clone(),
            text: self.text().into(),
            state: CommandState::Dropped,
            exit_code: None,
            output: None,
            truncated: false,
            error: Some(explanation(reason).into()),
        }
    }

    pub(crate) fn check(
        &self,
        conversation: Option<String>,
        blocks: &Blocks,
        reserve: bool,
    ) -> Result<(), &'static str> {
        let core = self.core.upgrade().ok_or(CLOSED)?;
        let home = core.home().ok_or(CLOSED)?;
        let scope = &self.ticket.scope;
        if conversation.as_ref() != Some(&scope.conversation)
            || core
                .sessions_held
                .told_by_window()
                .is_some_and(|rows| !rows.iter().any(|r| scope.matches(r)))
        {
            return Err(CLOSED);
        }
        let valid = match &self.saved {
            None => blocks.contains(&self.ticket.line),
            Some(version) => {
                !blocks.shadows(&self.ticket.line)
                    && version.current(blocks, &core.held, &scope.conversation)
            }
        };
        if !valid {
            return Err(STALE);
        }
        held_moves::check_conversation(home, &scope.conversation).map_err(|_| CLOSED)?;
        held_moves::check(home, &scope.token).map_err(|_| CLOSED)?;
        held_moves::check_claimed(home, &scope.token).map_err(|_| CLOSED)?;
        held_moves::check_returning(home, Some(&scope.token), Some(&scope.conversation))
            .map_err(|_| CLOSED)?;
        if directory(&scope.folder).as_ref() != Some(&scope.identity) {
            return Err(MOVED);
        }
        if !core.phone_allowed(&self.device) {
            return Err(REMOVED);
        }
        if reserve {
            receipts::edit(
                home,
                &self.device,
                &self.id,
                &core.phone_starts.offers.host,
                |r, _| r.reserve(&self.ticket),
            )
            .map_err(|_| CLOSED)?;
        }
        Ok(())
    }

    pub(crate) fn changed(&self, state: CommandState) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        let Some(home) = core.home() else { return };
        let (state, reason) = match state {
            CommandState::Queued => return,
            CommandState::Running => (State::Running, None),
            CommandState::Dropped => (State::NotRun, Some(self.dropped.unwrap_or(CLOSED))),
            CommandState::Withdrawn => (State::NotRun, Some("withdrawn")),
            _ => (State::Ended, None),
        };
        let offers = &core.phone_starts.offers;
        offers
            .updates
            .record(home, &self.device, &self.id, &offers.host, state, reason);
    }
}

#[cfg(all(test, unix))]
#[path = "phone_command_run_tests.rs"]
mod tests;
