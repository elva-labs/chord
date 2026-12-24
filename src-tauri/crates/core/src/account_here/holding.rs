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
    /// The destination takes in the messages of other devices as such. An
    /// earlier Chord does not say so.
    #[serde(default)]
    pub takes_messages: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    Waiting,
    /// The session is stopped and its last copy is on its way to the
    /// account.
    Uploading,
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
    /// wait for the next start here, and the next pass writes the record
    /// anew. A record that is there again and names this machine loses any
    /// offer it carries, so that no other machine takes the session by it.
    /// A session that another machine is the home of is not taken this way.
    /// One on its way back to where it came from is started here likewise
    /// while this machine is signed out of the account that would say.
    pub fn start_here_anyway(&self, token: &str) -> Result<Status, String> {
        let inner = &self.inner;
        let lock = inner.moves.session(token);
        let _guard = held(&lock);
        if inner.returns_anyway(token)? {
            inner.slot().held.due = Some(inner.time.now());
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
        inner.slot().held.due = Some(inner.time.now());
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
        stop: impl FnOnce(
            &dyn Fn(Vec<Value>, &[crate::integrated::Event]) -> Result<(), String>,
        ) -> Result<bool, String>,
    ) -> Result<Status, String> {
        let inner = &self.inner;
        let _starting = inner.moves.starting.read().map_err(|e| e.to_string())?;
        let lock = inner.moves.session(&req.token);
        let _guard = held(&lock);
        let engine = inner.engine_now()?;
        let source = engine.this_device().map_err(|e| e.to_string())?;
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
                Some(Stage::Uploading) => return Ok(Status::Uploading),
                Some(Stage::Offered) => return Ok(Status::Held),
                Some(Stage::Failed(why)) => {
                    // Released now where the account answers, and else
                    // once it does.
                    let _ = inner.resolve(&mark, true);
                    return Err(why);
                }
                None => {}
            }
            return Err("The move was interrupted. Take it back on its machine.".into());
        }
        if req.cancel {
            return settled(&engine, &req.token, inner.time.now());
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
        if !engine
            .homed_here()
            .map_err(|e| e.to_string())?
            .contains(&req.token)
        {
            return Err("The session is no longer on this machine.".into());
        }
        if held(&inner.moves.uploads).contains(&req.token) {
            return Ok(Status::Waiting);
        }
        // Nothing is stopped for a session whose copy cannot be uploaded.
        engine
            .conversation_checkpoint(&req.token)
            .map_err(|e| e.to_string())?
            .ok_or("The project or its sessions do not sync, so the session cannot move.")?;
        // Messages kept from an earlier move that was taken back, or that
        // came with the session and were not sent yet, wait in a file.
        let waiting = held_moves::queued(&inner.home, &req.token)?;
        let save_mark = |queue: Vec<Value>, requests: &[crate::integrated::Event]| {
            let mut queue = held_moves::joined(&waiting, &queue);
            if let Some(taken) = inner.taken.get() {
                queue = taken.joins(&req.token, queue)?.ok_or(HANDED_OVER)?;
                if !req.takes_messages {
                    queue = taken.leaves_behind(&req.token, &row.harness, queue)?;
                }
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
                    extra: Default::default(),
                },
            )
        };
        match stop(&save_mark) {
            Ok(true) => {}
            Ok(false) => return Ok(Status::Waiting),
            Err(why) if why == HANDED_OVER => return Ok(Status::Waiting),
            Err(why) => return Err(why),
        }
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
        Ok(Status::Uploading)
    }
}

impl Inner {
    /// Uploads the last copy of a held session and offers it. Only the
    /// offer is made under the session's lock, on a move that still stands.
    fn publish(&self, engine: &Engine, mark: &Mark, listed: &HeldRow) -> Result<(), String> {
        let mut row = SessionRow::from(listed);
        row.running = false;
        let now = self.time.now();
        let (sessions, notes, work) = elsewhere::gather(
            engine,
            &self.home,
            std::slice::from_ref(&row),
            &mut Default::default(),
            false,
            now,
        );
        if sessions.is_empty() {
            return Err("The project is not synced.".into());
        }
        engine
            .sessions_here(&sessions, &notes, &work, now)
            .map_err(|e| e.to_string())?;
        let stream = conversations::final_upload(self, engine, &row)?;
        let asks = crate::kept_asks::carried(
            &crate::kept_asks::path(&self.home),
            row.conversation.as_deref().unwrap_or_default(),
        );
        if engine
            .carried_asks(&mark.token)
            .map_err(|e| e.to_string())?
            != asks
        {
            return Err("Could not carry the pending requests.".into());
        }
        let snapshot = if let Some(one) = work.first() {
            let dir = PathBuf::from(row.cwd.as_deref().unwrap_or(&row.project));
            let checkout = crate::git::workdir(&dir).unwrap_or(dir);
            let checkout = dunce::canonicalize(&checkout).unwrap_or(checkout);
            let job = snapshots::SnapJob {
                checkout,
                work_id: one.id.clone(),
                project_id: one.project.clone(),
                worktree: one.worktree.clone(),
                last_key: None,
            };
            let limits = self.slot().snapshots.limits;
            use snapshots::JobDone;
            match snapshots::run_one_job(engine, &job, limits, self.time.as_ref()) {
                JobDone::Uploaded { .. }
                | JobDone::Cleared { .. }
                | JobDone::HeldBack { .. }
                | JobDone::TooLarge { .. } => {}
                _ => return Err("Could not upload the latest work.".into()),
            }
            engine
                .work_snapshot_state(&one.id)
                .map_err(|e| e.to_string())?
                .0
        } else {
            None
        };
        engine
            .flush(self.time.now(), true)
            .map_err(|e| e.to_string())?;
        let queue = self.still_goes(&mark.queue)?;
        let ticket = Transfer {
            id: mark.claim.clone(),
            from: mark.source.clone(),
            target: mark.target.clone(),
            stream,
            snapshot,
            work: work.first().map(|w| w.state.clone()),
            queue,
            asks,
        };
        let from = engine.this_device().map_err(|e| e.to_string())?;
        let lock = self.moves.session(&mark.token);
        let _guard = held(&lock);
        let stands = held_moves::read(&self.home, &mark.token)?
            .is_some_and(|now| now.claim == mark.claim && now.left.is_none());
        if !stands {
            return Err("The move was taken back.".into());
        }
        if engine
            .change_home(&mark.token, from, Change::Offer(&ticket), self.time.now())
            .map_err(|e| e.to_string())?
            != Claim::Claimed
        {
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

    /// Tells the phones whose messages did not go along with their session,
    /// to the machine `to` where that is known.
    pub(super) fn stayed_behind(&self, rows: Vec<crate::taken::Row>, to: Option<&str>) {
        let host = self.notifications.get().and_then(std::sync::Weak::upgrade);
        let to = to.and_then(|to| to.parse().ok());
        for row in &rows {
            if let Some(host) = &host {
                host.row_not_sent(row, chord_link::account_inbox::Why::Moved { to });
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
                self.forget_what_waited(&engine);
                Ok(Status::Released)
            }
            Claim::Gone => {
                self.release(mark, false)?;
                self.forget_what_waited(&engine);
                Ok(Status::Released)
            }
            Claim::DeletedBy(to) => {
                // The mark alone keeps what waited, unsent. That machine
                // may have given its agent what phones sent, and their
                // users are told that nothing tells.
                if let Some(taken) = self.taken.get() {
                    taken.lost(&mark.token, &mark.queue);
                    self.stayed_behind(taken.stays_behind(&mark.token)?, Some(&to.to_string()));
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
                    self.stayed_behind(taken.stays_behind(&mark.token)?, Some(&to.to_string()));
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
            Claim::DeletedBy(_) | Claim::Gone => false,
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

    /// Deletes the records that stayed only for a held session, or for a
    /// claim that waited: of one archived, or of a project that stopped
    /// syncing, meanwhile.
    pub(super) fn forget_what_waited(&self, engine: &Engine) {
        let now = self.time.now();
        let _ = engine.forget_switched_off(now);
        let mut slot = self.slot();
        if !slot.held.forget.is_empty() {
            slot.held.due = Some(now);
        }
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
        held(&self.moves.active).remove(token);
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
        let carried = self
            .engine_now()?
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

/// A host without sessionHold cannot prevent another start. Confirm that
/// the old process has gone before continuing a busy conversation. The
/// running list alone omits a run as soon as its stop begins.
pub fn stop_older(
    token: &str,
    call: impl Fn(&str, Value) -> Result<Value, String>,
) -> Result<(), String> {
    let rows = || -> Result<Vec<HeldRow>, String> {
        serde_json::from_value(call("sessions_held", Value::Null)?["rows"].take())
            .map_err(|e| e.to_string())
    };
    let listed = rows()?;
    let row = listed
        .iter()
        .find(|r| r.token == token)
        .ok_or("The session is no longer listed on its machine.")?;
    if listed
        .iter()
        .any(|r| r.starter.as_deref() == Some(token) && r.running == Some(true))
    {
        return Err("A session it started is still running.".into());
    }
    let busy = row.running != Some(false) || row.waits.is_some();
    let Some(run) = &row.run else {
        return if busy {
            Err("Could not confirm that the session stopped.".into())
        } else {
            Ok(())
        };
    };
    let params = serde_json::json!({"id":run});
    if !row.terminal {
        let snap = call("integrated_snapshot", params.clone())?;
        if !busy && snap["turn"] == false && snap["requests"].as_array().is_some_and(Vec::is_empty)
        {
            return Ok(());
        }
    } else if !busy {
        return Ok(());
    }
    call(
        if row.terminal {
            "pty_kill"
        } else {
            "integrated_stop"
        },
        params.clone(),
    )?;
    let by = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < by {
        let gone = if row.terminal {
            call("running", Value::Null)?
                .as_array()
                .is_some_and(|runs| runs.iter().all(|r| r["id"] != *run))
        } else {
            match call("integrated_snapshot", params.clone()) {
                Err(e) if e == "no such session" || e == "the agent ended" => true,
                Err(e) => return Err(e),
                Ok(_) => false,
            }
        };
        if gone
            && rows()?
                .iter()
                .any(|r| r.token == token && r.run.is_none() && r.running != Some(true))
        {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Err("Could not confirm that the session stopped.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    #[test]
    fn old_source_must_confirm_the_end_of_a_waiting_run() {
        for confirm in [true, false] {
            let stopped = Cell::new(false);
            let result = stop_older("held", |method, _| match method {
                "sessions_held" => Ok(
                    json!({"rows":[{"token":"held","project":"p","harness":"claude","run":(!stopped.get()).then_some("run"),"running":!stopped.get(),"waits":"permission"}]}),
                ),
                "integrated_snapshot" if stopped.get() => Err(if confirm {
                    "no such session"
                } else {
                    "disconnected"
                }
                .into()),
                "integrated_snapshot" => Ok(json!({"turn":true,"requests":[{}]})),
                "integrated_stop" => {
                    stopped.set(true);
                    Ok(Value::Null)
                }
                _ => panic!("{method}"),
            });
            assert!(stopped.get());
            assert_eq!(result.is_ok(), confirm);
        }
    }

    #[test]
    fn old_idle_session_can_move_without_a_stop() {
        stop_older("held", |method, _| match method {
            "sessions_held" => Ok(json!({"rows":[{
                "token":"held","project":"p","harness":"claude","run":"id","running":false
            }]})),
            "integrated_snapshot" => Ok(json!({"turn":false,"requests":[]})),
            _ => panic!("{method}"),
        })
        .unwrap();
    }
}
