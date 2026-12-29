//! A source freezes before publishing an invitation. The only ways out
//! are a successful claim elsewhere or a conditional write cancelling it.
use super::{conversations, elsewhere, snapshots, AccountHere, Inner, SessionRow};
use crate::account_sync::moving::{Change, Claim, Transfer};
use crate::account_sync::Engine;
use crate::held_moves::{self, Mark};
use crate::sessions_held::HeldRow;
use crate::taken::moving::{device_of, keep_order};
use crate::taken::{State, Vouched};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockWriteGuard};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub token: String,
    pub claim: String,
    pub target: String,
    #[serde(default)]
    pub now: bool,
    #[serde(default)]
    pub cancel: bool,
    #[serde(default)]
    pub renew: bool,
    #[serde(default)]
    pub check: bool,
    #[serde(default)]
    pub reports_failure: bool,
    /// Absent for destinations which compare an older offer shape.
    pub takes_notes: Option<bool>,
    /// The destination takes in the messages of other devices as such. An
    /// earlier Chord does not say so.
    #[serde(default)]
    pub takes_messages: bool,
    #[serde(default)]
    pub takes_command_results: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    Ready,
    Failed {
        reason: String,
    },
    Waiting,
    /// The session is stopped and its last copy is on its way to the
    /// account.
    Uploading {
        #[serde(rename = "reportsFailure")]
        reports_failure: bool,
    },
    /// The account holds the offer for the claim that asked.
    Held,
    Released,
    Moved,
}

/// How long a hold stands without a word from the machine that asked.
const RENEWED_FOR_MS: u64 = 90_000;

/// What saving a hold answers while a message of the session is just being
/// handed over. The machine that asked asks again.
const HANDED_OVER: &str = "A message of the session is being handed over.";

const UNCONFIRMED: &str = "The account could not confirm the session’s home.";

/// The moves under way from this machine in this run.
#[derive(Default)]
pub(super) struct Moves {
    /// Read by each move as it starts, written while every move is settled.
    pub(super) starting: RwLock<()>,
    /// One lock for each session, so that no move waits for another's.
    sessions: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    active: Mutex<HashMap<String, Active>>,
    /// The last failed claim per session survives release, including a
    /// release by background recovery before the first poll.
    failed: Mutex<HashMap<String, (String, String)>>,
    waiting: Mutex<HashMap<String, Waiting>>,
    /// The sessions whose copy is being uploaded, also after the move it
    /// was for was taken back.
    pub(super) uploads: Mutex<HashSet<String>>,
    /// Held while the file of the moves here that can be undone is edited.
    pub(super) here: Mutex<()>,
    /// The sessions being continued here.
    pub(super) continues: Mutex<HashSet<String>>,
    /// The runs another machine began that sends its session here, by
    /// token.
    pub(super) taking: Mutex<HashMap<String, super::taking::Taking>>,
}

struct Waiting {
    engine: std::sync::Weak<Engine>,
    claim: String,
    target: String,
}

struct Active {
    claim: String,
    until: u64,
    stage: Stage,
}

#[derive(Clone)]
enum Stage {
    Uploading,
    Offered,
    Failed(String),
}

pub(super) fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Moves {
    pub(super) fn session(&self, token: &str) -> Arc<Mutex<()>> {
        held(&self.sessions)
            .entry(token.to_string())
            .or_default()
            .clone()
    }

    /// Hears from the machine that asked for the hold `claim`, and answers
    /// how far it is.
    fn renew(&self, token: &str, claim: &str, now: u64) -> Option<Stage> {
        let mut active = held(&self.active);
        let one = active.get_mut(token).filter(|one| one.claim == claim)?;
        one.until = now.saturating_add(RENEWED_FOR_MS);
        Some(one.stage.clone())
    }

    /// Whether the machine that asked for the hold still wants it.
    fn wanted(&self, token: &str, now: u64) -> bool {
        held(&self.active)
            .get(token)
            .is_some_and(|one| one.until > now && !matches!(one.stage, Stage::Failed(_)))
    }

    fn reach(&self, token: &str, claim: &str, stage: Stage) {
        let mut active = held(&self.active);
        if let Some(one) = active.get_mut(token).filter(|one| one.claim == claim) {
            one.stage = stage;
        }
    }
}

/// An upload under way. However it ends, its move is not left waiting for
/// it.
struct Uploading {
    inner: Arc<Inner>,
    mark: Mark,
    ended: Result<(), String>,
}

impl Uploading {
    fn run(&mut self, engine: &Engine, row: &HeldRow) {
        self.ended = self.inner.publish(engine, &self.mark, row);
    }
}

impl Drop for Uploading {
    fn drop(&mut self) {
        let stage = match std::mem::replace(&mut self.ended, Ok(())) {
            Ok(()) => Stage::Offered,
            Err(why) => Stage::Failed(why),
        };
        let moves = &self.inner.moves;
        moves.reach(&self.mark.token, &self.mark.claim, stage);
        held(&moves.uploads).remove(&self.mark.token);
        self.inner.poke();
    }
}

/// Where a session no move holds any more is: a move settled in the
/// background may have ended on the other machine, and that one may have
/// given the session back since. A move that ended here was answered by the
/// account and left no offer to claim it by, so only a session whose last
/// known home is not this machine is asked about. Fails while the account
/// does not say.
fn settled(engine: &Engine, token: &str, now: u64) -> Result<Status, String> {
    let here = || {
        let homed = engine.homed_here().map_err(|e| e.to_string())?;
        let before = engine.homed_before().map_err(|e| e.to_string())?;
        // An earlier device id of this machine is this machine.
        Ok::<_, String>(
            homed.iter().any(|one| one == token) || before.iter().any(|(one, _)| one == token),
        )
    };
    if here()? {
        return Ok(Status::Released);
    }
    let device = engine.this_device().map_err(|e| e.to_string())?;
    match engine
        .change_home(token, device, Change::Inspect, now)
        .map_err(|e| e.to_string())?
    {
        Claim::Claimed | Claim::Gone => Ok(Status::Released),
        Claim::Moved(_) if here()? => Ok(Status::Released),
        // Only the machine that has a session deletes it.
        Claim::Moved(_) | Claim::DeletedBy(_) => Ok(Status::Moved),
        Claim::Changed | Claim::Unread => Err(UNCONFIRMED.into()),
    }
}

impl AccountHere {
    /// Starts a session here again that shows as gone to a machine which
    /// deleted its record, once the user confirmed that it is not there. An
    /// older version deletes the record of a session that has left it, so
    /// the account cannot tell the two apart. The messages held for the move
    /// wait for the next start here. This machine claims the deleted home
    /// before releasing the session. A record naming this machine loses any
    /// offer it carries, so that no other machine takes the session by it.
    /// A session that another machine is the home of is not taken this way.
    /// One on its way back to where it came from is started here likewise
    /// while this machine is signed out of the account that would say.
    pub fn start_here_anyway(&self, token: &str) -> Result<Status, String> {
        let inner = &self.inner;
        let lock = inner.moves.session(token);
        let _guard = held(&lock);
        if inner.returns_anyway(token)? {
            return Ok(Status::Released);
        }
        if held_moves::read(&inner.home, token)?.is_none()
            && self.moved_away(token).is_some_and(|v| v.deleted)
        {
            let engine = inner.engine_now()?;
            engine
                .reclaim_home(token, inner.time.now())
                .map_err(|e| e.to_string())?;
            inner.brought_back(token);
            return Ok(Status::Released);
        }
        let mark = held_moves::read(&inner.home, token)?
            .filter(|mark| mark.deleted)
            .ok_or("This session is not held for a machine that deleted it.")?;
        match inner.return_here(&mark, true)? {
            Claim::DeletedBy(_) | Claim::Gone | Claim::Claimed => {}
            Claim::Moved(_) => return Err(
                "The session is in the account again, on another machine. Move it here from there."
                    .into(),
            ),
            Claim::Changed | Claim::Unread => return Err(UNCONFIRMED.into()),
        }
        Ok(Status::Released)
    }

    pub fn take_back(&self, token: &str) -> Result<Status, String> {
        let lock = self.inner.moves.session(token);
        let _guard = held(&lock);
        let Some(mark) = held_moves::read(&self.inner.home, token)? else {
            let engine = self.inner.slot().engine.clone();
            return engine.map_or(Ok(Status::Released), |engine| {
                settled(&engine, token, self.inner.time.now())
            });
        };
        self.inner.resolve(&mark, true)
    }

    pub(crate) fn hold(
        &self,
        req: &Request,
        row: &HeldRow,
        mut stop: impl FnMut(
            &dyn Fn(Vec<Value>, &[crate::integrated::Event]) -> Result<(), String>,
        ) -> Result<bool, String>,
    ) -> Result<Status, String> {
        let inner = &self.inner;
        let _starting = inner.moves.starting.read().map_err(|e| e.to_string())?;
        let lock = inner.moves.session(&req.token);
        let _guard = held(&lock);
        let engine = inner.engine_now()?;
        let source = engine.this_device().map_err(|e| e.to_string())?;
        let fail = |reason| {
            if req.reports_failure {
                Ok(Status::Failed { reason })
            } else {
                Err(reason)
            }
        };
        if req.check {
            return match conversations::check(inner, &SessionRow::from(row)) {
                Ok(()) => Ok(Status::Ready),
                Err(reason) => fail(reason),
            };
        }
        if let Some(mark) = held_moves::read(&inner.home, &req.token)? {
            if mark.claim != req.claim || mark.target != req.target {
                return Err("This session is already moving.".into());
            }
            if mark.left.is_some() {
                return inner.resolve(&mark, false);
            }
            if req.cancel {
                return inner.resolve(&mark, true);
            }
            match inner.moves.renew(&req.token, &req.claim, inner.time.now()) {
                Some(Stage::Uploading) => {
                    return Ok(Status::Uploading {
                        reports_failure: req.reports_failure,
                    })
                }
                Some(Stage::Offered) => return Ok(Status::Held),
                Some(Stage::Failed(why)) => {
                    // Released now where the account answers, and else
                    // once it does.
                    let _ = inner.resolve(&mark, true);
                    return fail(why);
                }
                None => {}
            }
            return Err("The move was interrupted. Take it back on its machine.".into());
        }
        if req.cancel {
            held(&inner.moves.waiting).remove(&req.token);
            return settled(&engine, &req.token, inner.time.now());
        }
        if let Some((_, reason)) = held(&inner.moves.failed)
            .get(&req.token)
            .filter(|(claim, _)| claim == &req.claim)
        {
            return fail(reason.clone());
        }
        if req.renew {
            return Err("The session is no longer held.".into());
        }
        if req
            .target
            .parse::<crate::account_crypto::wire::Id>()
            .is_err()
            || req.target == source.to_string()
            || uuid::Uuid::parse_str(&req.claim).is_err()
        {
            return Err("Invalid move destination or claim.".into());
        }
        let conversation = row
            .conversation
            .as_ref()
            .ok_or("The session has no conversation yet.")?;
        if held(&inner.moves.uploads).contains(&req.token) {
            return Ok(Status::Waiting);
        }
        held_moves::check_claimed(&inner.home, &req.token)?;
        held_moves::check_returning(&inner.home, Some(&req.token), Some(conversation))?;
        if self.moved_away(&req.token).is_some() {
            return Err("The session is no longer on this machine.".into());
        }
        if row.starter.is_some()
            || std::path::Path::new(&row.project) == crate::chats::path(&inner.home)
        {
            return Err("Only a main session of a project can move.".into());
        }
        let identity = move_identity(&row.project)?;
        let project = engine.project_id(&identity).map_err(|e| e.to_string())?;
        let checked = held(&inner.moves.waiting)
            .get(&req.token)
            .is_some_and(|one| {
                one.claim == req.claim
                    && one.target == req.target
                    && one.engine.ptr_eq(&Arc::downgrade(&engine))
            });
        if !checked {
            if let Err(reason) = conversations::check(inner, &SessionRow::from(row)) {
                return fail(reason);
            }
            engine
                .prepare_move(&req.token, None, inner.time.now())
                .map_err(|e| e.to_string())?;
            held(&inner.moves.waiting).insert(
                req.token.clone(),
                Waiting {
                    engine: Arc::downgrade(&engine),
                    claim: req.claim.clone(),
                    target: req.target.clone(),
                },
            );
        }
        // The save callback runs under the terminal or agent lock. Release
        // it for the account round trip, then check readiness again while
        // taking the actual queue. Only a successful save stops the agent.
        const READY: &str = "Ready to confirm the session’s home.";
        match stop(&|queue, _| {
            if let Some(taken) = inner.taken.get() {
                taken.joins(&req.token, queue)?.ok_or(HANDED_OVER)?;
            }
            Err(READY.into())
        }) {
            Err(why) if why == READY => (),
            Err(why) if why != HANDED_OVER => return Err(why),
            _ => return Ok(Status::Waiting),
        }
        engine
            .prepare_move(&req.token, Some(&project), inner.time.now())
            .map_err(|e| e.to_string())?;
        let streams = [super::streams::random_id(), super::streams::random_id()];
        // Messages kept from an earlier move that was taken back, or that
        // came with the session and were not sent yet, wait in a file.
        let waiting = held_moves::queued(&inner.home, &req.token)?;
        let mut extra =
            serde_json::Map::from_iter([("moveStreams".into(), serde_json::json!(streams))]);
        if let Some(enabled) = req.takes_notes {
            extra.insert("arrivalDetails".into(), Value::Bool(true));
            if enabled
                && inner.settings.load().settings.notes_on
                && crate::notes::folder(&inner.home)
                    .join(crate::notes::FILE)
                    .try_exists()
                    .unwrap_or(true)
            {
                extra.insert(
                    "notesStream".into(),
                    serde_json::json!(super::streams::random_id()),
                );
            }
        }
        let save_mark = |queue: Vec<Value>, requests: &[crate::integrated::Event]| {
            let mut queue = held_moves::joined(&waiting, &queue);
            if let Some(taken) = inner.taken.get() {
                queue = taken.joins(&req.token, queue)?.ok_or(HANDED_OVER)?;
                if !req.takes_messages {
                    queue = taken.leaves_behind(&req.token, &row.harness, queue)?;
                }
            }
            // The session may have stopped before the hold was requested.
            let results = crate::acp::results::load(&crate::acp::results::file(
                &inner.home,
                &row.harness,
                conversation,
            ))?;
            queue = held_moves::joined(&queue, &results);
            let mut extra = extra.clone();
            if queue.iter().any(crate::acp::results::result) {
                extra.insert("resultsHarness".into(), row.harness.clone().into());
                extra.insert(
                    "takesCommandResults".into(),
                    req.takes_command_results.into(),
                );
            }
            let path = crate::kept_asks::path(&inner.home);
            for request in requests {
                crate::kept_asks::keep(&path, conversation, request)?
            }
            let carried = crate::kept_asks::carried(&path, conversation);
            for request in requests {
                use crate::integrated::Event;
                if let Event::PermissionAsked { request, .. }
                | Event::QuestionAsked { request, .. } = request
                {
                    if !carried
                        .iter()
                        .any(|entry| entry["asked"]["request"].as_str() == Some(request))
                    {
                        return Err("Could not carry the pending requests.".into());
                    }
                }
            }
            held_moves::save(
                &inner.home,
                &Mark {
                    token: req.token.clone(),
                    claim: req.claim.clone(),
                    target: req.target.clone(),
                    source: source.to_string(),
                    conversation: conversation.clone(),
                    account: engine.account_id().to_string(),
                    queue,
                    left: None,
                    deleted: false,
                    extra: extra.clone(),
                },
            )
        };
        match stop(&save_mark) {
            Ok(true) => {}
            Ok(false) => return Ok(Status::Waiting),
            Err(why) if why == HANDED_OVER => return Ok(Status::Waiting),
            Err(why) => return Err(why),
        }
        held(&inner.moves.waiting).remove(&req.token);
        let mark =
            held_moves::read(&inner.home, &req.token)?.ok_or("The hold could not be saved.")?;
        held(&inner.moves.active).insert(
            req.token.clone(),
            Active {
                claim: req.claim.clone(),
                until: inner.time.now().saturating_add(RENEWED_FOR_MS),
                stage: Stage::Uploading,
            },
        );
        held(&inner.moves.uploads).insert(req.token.clone());
        let mut upload = Uploading {
            inner: inner.clone(),
            mark,
            ended: Err("The upload of the session was cut off.".into()),
        };
        let row = row.clone();
        // A thread that does not start drops the upload, which says so.
        std::thread::Builder::new()
            .name("account-move".into())
            .spawn(move || upload.run(&engine, &row))
            .map_err(|e| e.to_string())?;
        Ok(Status::Uploading {
            reports_failure: req.reports_failure,
        })
    }
}

fn move_identity(project: &str) -> Result<crate::project::ProjectIdentity, String> {
    crate::project::identify(std::path::Path::new(project))
        .map_err(|_| "Moving a session needs a project with a shared git remote.".into())
}

fn move_streams(mark: &Mark) -> Result<Option<[crate::account_crypto::wire::Id; 2]>, String> {
    mark.extra
        .get("moveStreams")
        .map(|value| serde_json::from_value(value.clone()).map_err(|e| e.to_string()))
        .transpose()
}

fn notes_stream(mark: &Mark) -> Option<crate::account_crypto::wire::Id> {
    mark.extra.get("notesStream")?.as_str()?.parse().ok()
}

/// The mark remains the journal until all ids are on the durable retry list.
fn retire(home: &std::path::Path, engine: &Engine, mark: &Mark) -> Result<(), String> {
    if let Some(streams) = move_streams(mark)? {
        // Even a partial handoff to the deletion journal must fence an
        // uploader that has yet to acquire the next stream lease.
        let mut retired = mark.clone();
        retired.extra.insert("retiring".into(), Value::Bool(true));
        held_moves::save(home, &retired)?;
        for id in streams.into_iter().chain(notes_stream(mark)) {
            engine
                .add_pending_delete_stream(id)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// A full queue may leave no room for even the notes stream reference.
pub(super) fn offer_session(
    ticket: &mut Transfer,
    offer: impl Fn(&Transfer) -> Result<Claim, crate::account_sync::Error>,
) -> Result<Claim, crate::account_sync::Error> {
    use crate::account_sync::moving::MoveNotes;

    let mut claim = offer(ticket);
    if matches!(claim, Err(crate::account_sync::Error::TooLarge(_)))
        && ticket.queue.iter().any(crate::acp::results::result)
    {
        crate::acp::results::summarize(&mut ticket.queue);
        claim = offer(ticket);
    }
    while matches!(claim, Err(crate::account_sync::Error::TooLarge(_))) {
        let Some(details) = ticket.details.as_mut() else {
            break;
        };
        details.notes = match details.notes {
            None => break,
            Some(MoveNotes::TooLarge) => None,
            Some(_) => Some(MoveNotes::TooLarge),
        };
        claim = offer(ticket);
    }
    claim
}

impl Inner {
    /// Uploads the last copy of a held session and offers it. Only the
    /// offer is made under the session's lock, on a move that still stands.
    fn publish(&self, engine: &Engine, mark: &Mark, listed: &HeldRow) -> Result<(), String> {
        let mut row = SessionRow::from(listed);
        row.running = false;
        let now = self.time.now();
        let identity = move_identity(&row.project)?;
        let dir = PathBuf::from(row.cwd.as_deref().unwrap_or(&row.project));
        let checkout = crate::git::workdir(&dir).unwrap_or(dir);
        let checkout = dunce::canonicalize(&checkout).unwrap_or(checkout);
        let worktree = elsewhere::worktree_of(std::path::Path::new(&row.project), &checkout);
        let [conversation, files] = move_streams(mark)?.ok_or("Missing move streams.")?;
        // Checked under each stream lease so a withdrawal before the
        // upload cannot delete a stream that is about to be written.
        let active = || {
            let lock = self.moves.session(&mark.token);
            let _guard = held(&lock);
            held_moves::read(&self.home, &mark.token)
                .ok()
                .flatten()
                .is_some_and(|one| {
                    one.claim == mark.claim && one.left.is_none() && one.extra == mark.extra
                })
        };
        let work = crate::work_state::read(&checkout).ok_or("Could not read the checkout.")?;
        let built = snapshots::collect(&checkout)?;
        let work_bytes = match &built {
            crate::work_snapshot::SnapshotOutcome::Ready(snapshot) => snapshot.sealed_size(),
            _ => 0,
        };
        let (stream, details) = conversations::for_move(
            self,
            engine,
            &row,
            identity,
            worktree,
            conversations::Upload {
                stream: conversation,
                notes: notes_stream(mark),
                arrival_details: mark.extra.contains_key("arrivalDetails"),
                work_bytes,
                active: &active,
            },
        )?;
        let asks =
            crate::kept_asks::carried(&crate::kept_asks::path(&self.home), &mark.conversation);
        let snapshot = snapshots::for_move(engine, built, now, files, &active)?;
        let mut queue = self.still_goes(&mark.queue)?;
        if mark.extra.get("takesCommandResults") != Some(&Value::Bool(true)) {
            queue.retain(|entry| !crate::acp::results::result(entry));
        }
        let mut ticket = Transfer {
            id: mark.claim.clone(),
            from: mark.source.clone(),
            target: mark.target.clone(),
            stream,
            snapshot,
            work: Some(work),
            details: Some(details),
            queue,
            asks,
        };
        let from = engine.this_device().map_err(|e| e.to_string())?;
        let lock = self.moves.session(&mark.token);
        let _guard = held(&lock);
        if held_moves::read(&self.home, &mark.token)?.is_none_or(|one| {
            one.claim != mark.claim || one.left.is_some() || one.extra != mark.extra
        }) {
            return Err("The move was taken back.".into());
        }
        let claim = offer_session(&mut ticket, |ticket| {
            engine.change_home(&mark.token, from, Change::Offer(ticket), self.time.now())
        });
        if claim.map_err(|e| e.to_string())? != Claim::Claimed {
            return Err("The session changed during the move.".into());
        }
        Ok(())
    }

    /// What of the queue of a held session is still to go along as it is
    /// offered. The message of a phone removed meanwhile goes to no agent.
    fn still_goes(&self, queue: &[Value]) -> Result<Vec<Value>, String> {
        let mut queue = queue.to_vec();
        let Some(taken) = self.taken.get() else {
            return Ok(queue);
        };
        taken.drop_ended(&mut queue)?;
        let mut removed = HashMap::new();
        queue.retain(|entry| {
            let Some(phone) = device_of(entry).filter(|phone| !phone.is_empty()) else {
                return true;
            };
            let removed = *removed
                .entry(phone.to_string())
                .or_insert_with(|| taken.ask_of_moved(phone) == Vouched::Removed);
            if let Some(message) = entry["message"].as_str().filter(|_| removed) {
                taken.settle(message, State::Passed);
            }
            !removed
        });
        keep_order(&mut queue);
        Ok(queue)
    }

    /// Tells the phones whose messages did not go along with their session.
    pub(super) fn stayed_behind(&self, rows: Vec<crate::taken::Row>) {
        if let Some(host) = self.notifications.get().and_then(std::sync::Weak::upgrade) {
            for row in &rows {
                host.row_not_sent(row, crate::mailbox::STAYED);
            }
        }
    }

    /// Settles the queue of a held session, and the messages of other
    /// devices in it. They are written down as gone first: until the queue
    /// is settled too, the mark has both done again.
    /// `carried` names the machine the queue went to, where it did.
    fn settle_queue(&self, mark: &Mark, carried: Option<&str>) -> Result<(), String> {
        if let (Some(taken), Some(to)) = (self.taken.get(), carried) {
            taken.moved(&mark.token, &mark.queue, to)?;
        }
        held_moves::settle_queue(&self.home, mark, carried.is_some())
    }

    /// What the account it moved in answers `change` of a held session.
    fn home_of(&self, mark: &Mark, change: Change<'_>) -> Result<(Arc<Engine>, Claim), String> {
        let engine = self
            .engine_now()
            .ok()
            .filter(|engine| engine.account_id().to_string() == mark.account)
            .ok_or("Sign in to the account that started the move.")?;
        // The device id the session was frozen under, which a later sign-in
        // changes.
        let source = mark
            .source
            .parse::<crate::account_crypto::wire::Id>()
            .map_err(|_| "The record of this move names no machine.")?;
        let claim = engine
            .change_home(&mark.token, source, change, self.time.now())
            .map_err(|e| e.to_string())?;
        Ok((engine, claim))
    }

    /// Reads or takes back the home of a held session and acts on what the
    /// account answers. A session the account no longer has cannot be
    /// claimed by anyone, so it goes on here, unless another machine deleted
    /// it: that one had claimed it, and the session went there. An answer
    /// that does not come leaves it held.
    fn resolve(&self, mark: &Mark, release: bool) -> Result<Status, String> {
        if mark.left.is_some() {
            return self.let_go(mark);
        }
        let change = if release {
            Change::Release
        } else {
            Change::Inspect
        };
        let (engine, claim) = self.home_of(mark, change)?;
        if matches!(claim, Claim::Moved(_) | Claim::Gone | Claim::DeletedBy(_))
            || (claim == Claim::Claimed && release)
        {
            retire(&self.home, &engine, mark)?;
        }
        let carried = || {
            engine
                .queue_carried(&mark.token, &mark.claim)
                .map_err(|e| e.to_string())
        };
        match claim {
            Claim::Changed | Claim::Unread => Err(UNCONFIRMED.into()),
            Claim::Claimed if !release => Ok(Status::Waiting),
            Claim::Claimed => {
                self.release(mark, carried()?)?;
                Ok(Status::Released)
            }
            Claim::Gone => {
                self.release(mark, false)?;
                Ok(Status::Released)
            }
            Claim::DeletedBy(to) => {
                // The mark alone keeps what waited, unsent. That machine
                // may have given its agent what phones sent, and their
                // users are told that nothing tells.
                if let Some(taken) = self.taken.get() {
                    taken.lost(&mark.token, &mark.queue);
                    self.stayed_behind(taken.stays_behind(&mark.token)?);
                }
                held_moves::settle_queue(&self.home, mark, true)?;
                let asks = crate::kept_asks::path(&self.home);
                crate::kept_asks::went_elsewhere(&asks, &mark.conversation)?;
                if let Some(told) = self.went_elsewhere.get() {
                    told(&mark.conversation);
                }
                let left = Mark {
                    left: Some(to.to_string()),
                    deleted: true,
                    ..mark.clone()
                };
                held_moves::save(&self.home, &left)?;
                self.let_go(&left)
            }
            Claim::Moved(to) => {
                let to = to.to_string();
                self.settle_queue(mark, carried()?.then_some(&to))?;
                if let Some(taken) = self.taken.get() {
                    self.stayed_behind(taken.stays_behind(&mark.token)?);
                }
                let left = Mark {
                    left: Some(to),
                    queue: Vec::new(),
                    ..mark.clone()
                };
                held_moves::save(&self.home, &left)?;
                // A move here it had not gone on from is not undone any
                // more, also once the session is back.
                let _ = self.keep_move(&mark.token);
                self.let_go(&left)
            }
        }
    }

    /// Takes back a session whose record was deleted there, unless the
    /// account names another machine as its home or cannot say, and answers
    /// what the account said. One the account still does not have is taken
    /// back only when the user `confirmed` that it is not there. What it
    /// held waits for the next start here, and what was offered of it is
    /// withdrawn.
    fn return_here(&self, mark: &Mark, confirmed: bool) -> Result<Claim, String> {
        let (engine, claim) = self.home_of(mark, Change::Release)?;
        let carried = match claim {
            Claim::DeletedBy(_) | Claim::Gone if !confirmed => return Ok(claim),
            Claim::DeletedBy(_) | Claim::Gone => {
                engine
                    .reclaim_home(&mark.token, self.time.now())
                    .map_err(|e| e.to_string())?;
                false
            }
            Claim::Claimed => engine
                .queue_carried(&mark.token, &mark.claim)
                .map_err(|e| e.to_string())?,
            Claim::Moved(_) | Claim::Changed | Claim::Unread => return Ok(claim),
        };
        crate::kept_asks::take_in(&crate::kept_asks::path(&self.home), &mark.conversation, &[])?;
        self.brought_back(&mark.token);
        self.release(mark, carried)?;
        Ok(claim)
    }

    /// Takes away the mark of a session that went elsewhere once the list
    /// of such sessions, which refuses its start too, holds it, or once it
    /// is back here. The mark of one whose record was deleted there stands
    /// until it is back, and lists it.
    fn let_go(&self, mark: &Mark) -> Result<Status, String> {
        let back = || {
            self.engine_now()
                .and_then(|engine| engine.homed_here().map_err(|e| e.to_string()))
                .is_ok_and(|here| here.contains(&mark.token))
        };
        if back() {
            if mark.deleted {
                return match self.return_here(mark, false)? {
                    Claim::Claimed => Ok(Status::Released),
                    _ => Err(UNCONFIRMED.into()),
                };
            }
            self.unmark(&mark.token)?;
        } else if let Some(to) = mark.left.as_ref().filter(|_| mark.deleted) {
            self.list_deleted_there(&mark.token, to);
        } else if self.move_saved(&mark.token) {
            self.unmark(&mark.token)?;
        }
        Ok(Status::Moved)
    }

    fn release(&self, mark: &Mark, carried: bool) -> Result<(), String> {
        self.settle_queue(mark, carried.then_some(&mark.target))?;
        self.unmark(&mark.token)
    }

    /// Runs `act` on each mark under its session's lock, as it stands then.
    /// Those of sessions something else is acting on are waited for when
    /// `wait`, and passed over otherwise.
    fn each_mark(&self, wait: bool, mut act: impl FnMut(&Mark)) {
        for mark in held_moves::marks(&self.home) {
            let lock = self.moves.session(&mark.token);
            let _guard = if wait {
                held(&lock)
            } else {
                let Ok(guard) = lock.try_lock() else {
                    continue;
                };
                guard
            };
            if let Ok(Some(mark)) = held_moves::read(&self.home, &mark.token) {
                act(&mark);
            }
        }
    }

    /// Takes back every move from this machine, and finishes every move back
    /// to where a session came from, while the account can still be asked. No move starts while what is answered first is held.
    pub(super) fn settle_moves(
        &self,
    ) -> Result<(RwLockWriteGuard<'_, ()>, Result<(), String>), String> {
        let guard = self.moves.starting.write().map_err(|e| e.to_string())?;
        let mut settled = Ok(());
        self.each_mark(true, |mark| {
            if mark.left.is_none() {
                let one = self.resolve(mark, true).map(|_| ());
                settled = std::mem::replace(&mut settled, Ok(())).and(one);
            }
        });
        let settled = settled.and(self.settle_moves_back());
        Ok((guard, settled))
    }

    /// Releases the sessions held for a move in `account`, which is deleted
    /// and has none of them any more.
    pub(super) fn release_moves_of(&self, account: &crate::account_crypto::wire::Id) {
        self.each_mark(true, |mark| {
            if mark.left.is_none() && mark.account == account.to_string() {
                let _ = self.release(mark, false);
            }
        });
        self.release_moves_here_of(account);
    }

    /// Makes this machine the home of its sessions whose home is an earlier
    /// device id of it, each in a write that another machine's claim wins
    /// over.
    pub(super) fn take_up_homes(self: &Arc<Self>, engine: &Arc<Engine>) {
        use std::sync::atomic::Ordering;
        let before = engine.homed_before().unwrap_or_default();
        if before.is_empty() || self.taking_up.swap(true, Ordering::SeqCst) {
            return;
        }
        let (inner, engine) = (self.clone(), engine.clone());
        let spawned = std::thread::Builder::new()
            .name("account-homes".into())
            .spawn(move || {
                for (token, from) in before {
                    let lock = inner.moves.session(&token);
                    let _guard = held(&lock);
                    // A held one is settled as its move is.
                    if held_moves::check(&inner.home, &token).is_ok()
                        && engine
                            .change_home(&token, from, Change::Release, inner.time.now())
                            .is_err()
                    {
                        break;
                    }
                }
                inner.taking_up.store(false, Ordering::SeqCst);
                inner.poke();
            });
        if spawned.is_err() {
            self.taking_up.store(false, Ordering::SeqCst);
        }
    }

    fn unmark(&self, token: &str) -> Result<(), String> {
        held_moves::remove(&self.home, token)?;
        if let Some(Active {
            claim,
            stage: Stage::Failed(reason),
            ..
        }) = held(&self.moves.active).remove(token)
        {
            held(&self.moves.failed).insert(token.into(), (claim, reason));
        }
        // What waits in the account goes to the session or is refused now.
        if let Some(taken) = self.taken.get() {
            taken.waits_outside();
        }
        self.poke();
        Ok(())
    }

    /// Settles the mark an earlier move from here left, after this machine
    /// claimed the session again: what it held went with that move, unless
    /// the account does not name its claim as having carried it.
    pub(super) fn came_back(&self, token: &str) -> Result<(), String> {
        let lock = self.moves.session(token);
        let _guard = held(&lock);
        let Some(mark) = held_moves::read(&self.home, token)? else {
            return Ok(());
        };
        let engine = self.engine_now()?;
        if engine.account_id().to_string() != mark.account {
            return Err(UNCONFIRMED.into());
        }
        retire(&self.home, &engine, &mark)?;
        let carried = engine
            .queue_carried(token, &mark.claim)
            .map_err(|e| e.to_string())?
            || mark.deleted;
        crate::kept_asks::went_elsewhere(&crate::kept_asks::path(&self.home), &mark.conversation)?;
        let to = mark.left.as_ref().unwrap_or(&mark.target);
        self.settle_queue(&mark, carried.then_some(to))?;
        self.unmark(token)
    }

    pub(super) fn recover_moves(self: &Arc<Self>) {
        let now = self.time.now();
        {
            let mut last = held(&self.last_recovery);
            if last.is_some_and(|at| now.saturating_sub(at) < 3_000) {
                return;
            }
            *last = Some(now);
        }
        self.each_mark(false, |mark| {
            let _ = self.resolve(mark, !self.moves.wanted(&mark.token, now));
        });
    }
}

/// The tokens of the sessions held here, those whose mark does not read
/// found among `rows`.
pub(super) fn tokens(home: &std::path::Path, rows: &[SessionRow]) -> Vec<String> {
    let mut list: Vec<_> = held_moves::marks(home)
        .into_iter()
        .map(|mark| mark.token)
        .chain(
            rows.iter()
                .filter(|row| held_moves::check(home, &row.token).is_err())
                .map(|row| row.token.clone()),
        )
        .collect();
    list.sort();
    list.dedup();
    list
}

impl AccountHere {
    /// The account device id is the one the session record uses for home.
    pub fn hold_destination(&self) -> Result<String, String> {
        self.inner
            .engine_now()?
            .this_device()
            .map(|id| id.to_string())
            .map_err(|e| e.to_string())
    }
}
