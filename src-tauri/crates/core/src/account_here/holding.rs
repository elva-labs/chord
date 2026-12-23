//! A source freezes before publishing an invitation. The only ways out
//! are a successful claim elsewhere or a conditional write cancelling it.
use super::{conversations, elsewhere, snapshots, AccountHere, Inner, SessionRow};
use crate::account_sync::moving::{Change, Claim, Transfer};
use crate::account_sync::Engine;
use crate::held_moves::{self, Mark};
use crate::sessions_held::HeldRow;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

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
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    Waiting,
    /// The account holds the offer for the claim that asked.
    Held,
    Released,
    Moved,
}

impl AccountHere {
    pub fn take_back(&self, token: &str) -> Result<Status, String> {
        let _guard = self.inner.moves_lock.lock().map_err(|e| e.to_string())?;
        let Some(mark) = held_moves::read(&self.inner.home, token)? else {
            return Ok(Status::Released);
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
        let _guard = inner.moves_lock.lock().map_err(|e| e.to_string())?;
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
            let mut active = inner.offers.lock().expect("offers");
            if let Some((_, until)) = active.get_mut(&req.token) {
                *until = inner.time.now().saturating_add(90_000);
                return Ok(Status::Held);
            }
            return Err("The move was interrupted. Take it back on its machine.".into());
        }
        if req.cancel {
            return Ok(Status::Released);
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
        // Nothing is stopped for a session whose copy cannot be uploaded.
        engine
            .conversation_checkpoint(&req.token)
            .map_err(|e| e.to_string())?
            .ok_or("The project or its sessions do not sync, so the session cannot move.")?;
        // Messages kept from an earlier move that was taken back, or that
        // came with the session and were not sent yet, wait in a file.
        let waiting = held_moves::queued(&inner.home, &req.token)?;
        let save_mark = |queue: Vec<Value>, requests: &[crate::integrated::Event]| {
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
                    queue: held_moves::joined(&waiting, &queue),
                    left: None,
                    extra: Default::default(),
                },
            )
        };
        if !stop(&save_mark)? {
            return Ok(Status::Waiting);
        }
        let mark =
            held_moves::read(&inner.home, &req.token)?.ok_or("The hold could not be saved.")?;
        let ticket = inner.publish(&engine, &mark, row)?;
        inner.offers.lock().expect("offers").insert(
            req.token.clone(),
            (ticket, inner.time.now().saturating_add(90_000)),
        );
        Ok(Status::Held)
    }
}

impl Inner {
    fn publish(&self, engine: &Engine, mark: &Mark, held: &HeldRow) -> Result<Transfer, String> {
        let mut row = SessionRow::from(held);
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
        let ticket = Transfer {
            id: mark.claim.clone(),
            from: mark.source.clone(),
            target: mark.target.clone(),
            stream,
            snapshot,
            work: work.first().map(|w| w.state.clone()),
            queue: mark.queue.clone(),
            asks,
        };
        let from = engine.this_device().map_err(|e| e.to_string())?;
        if engine
            .change_home(&mark.token, from, Change::Offer(&ticket), self.time.now())
            .map_err(|e| e.to_string())?
            != Claim::Claimed
        {
            return Err("The session changed during the move.".into());
        }
        Ok(ticket)
    }

    /// Reads or takes back the home of a held session and acts on what the
    /// account answers. A session the account no longer has cannot be
    /// claimed by anyone, so it goes on here; an answer that does not come
    /// leaves it held.
    fn resolve(&self, mark: &Mark, release: bool) -> Result<Status, String> {
        if mark.left.is_some() {
            return self.let_go(mark);
        }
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
        let change = if release {
            Change::Release
        } else {
            Change::Inspect
        };
        let claim = engine
            .change_home(&mark.token, source, change, self.time.now())
            .map_err(|e| e.to_string())?;
        let carried = || {
            engine
                .queue_carried(&mark.token, &mark.claim)
                .map_err(|e| e.to_string())
        };
        match claim {
            Claim::Changed => Err("The account could not confirm the session’s home.".into()),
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
            Claim::Moved(to) => {
                held_moves::settle_queue(&self.home, mark, carried()?)?;
                let left = Mark {
                    left: Some(to.to_string()),
                    queue: Vec::new(),
                    ..mark.clone()
                };
                held_moves::save(&self.home, &left)?;
                self.let_go(&left)
            }
        }
    }

    /// Takes away the mark of a session that went elsewhere once the list
    /// of such sessions, which refuses its start too, holds it, or once it
    /// is back here.
    fn let_go(&self, mark: &Mark) -> Result<Status, String> {
        let back = || {
            self.engine_now()
                .and_then(|engine| engine.homed_here().map_err(|e| e.to_string()))
                .is_ok_and(|here| here.contains(&mark.token))
        };
        if self.move_saved(&mark.token) || back() {
            self.unmark(&mark.token)?;
        }
        Ok(Status::Moved)
    }

    fn release(&self, mark: &Mark, carried: bool) -> Result<(), String> {
        held_moves::settle_queue(&self.home, mark, carried)?;
        self.unmark(&mark.token)
    }

    /// Deletes the records that stayed for a held session only: of one
    /// archived, or of a project that stopped syncing, meanwhile.
    fn forget_what_waited(&self, engine: &Engine) {
        let now = self.time.now();
        let _ = engine.forget_switched_off(now);
        let mut slot = self.slot();
        if !slot.held.forget.is_empty() {
            slot.held.due = Some(now);
        }
    }

    /// Takes back every move from this machine while the account can still
    /// be asked. No move starts while what is answered first is held.
    pub(super) fn settle_moves(
        &self,
    ) -> Result<(std::sync::MutexGuard<'_, ()>, Result<(), String>), String> {
        let guard = self.moves_lock.lock().map_err(|e| e.to_string())?;
        let mut settled = Ok(());
        for mark in held_moves::marks(&self.home) {
            if mark.left.is_none() {
                settled = settled.and(self.resolve(&mark, true).map(|_| ()));
            }
        }
        Ok((guard, settled))
    }

    /// Releases the sessions held for a move in `account`, which is deleted
    /// and has none of them any more.
    pub(super) fn release_moves_of(&self, account: &crate::account_crypto::wire::Id) {
        let Ok(_guard) = self.moves_lock.lock() else {
            return;
        };
        for mark in held_moves::marks(&self.home) {
            if mark.left.is_none() && mark.account == account.to_string() {
                let _ = self.release(&mark, false);
            }
        }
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
                    let Ok(_guard) = inner.moves_lock.lock() else {
                        break;
                    };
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
        self.offers.lock().expect("offers").remove(token);
        self.poke();
        Ok(())
    }

    /// Settles the mark an earlier move from here left, after this machine
    /// claimed the session again: what it held went with that move, unless
    /// the account does not name its claim as having carried it.
    pub(super) fn came_back(&self, token: &str) -> Result<(), String> {
        let Some(mark) = held_moves::read(&self.home, token)? else {
            return Ok(());
        };
        let carried = self
            .engine_now()?
            .queue_carried(token, &mark.claim)
            .map_err(|e| e.to_string())?;
        crate::kept_asks::went_elsewhere(&crate::kept_asks::path(&self.home), &mark.conversation)?;
        held_moves::settle_queue(&self.home, &mark, carried)?;
        self.unmark(token)
    }

    pub(super) fn recover_moves(self: &Arc<Self>) {
        let Ok(_guard) = self.moves_lock.try_lock() else {
            return;
        };
        let now = self.time.now();
        let Ok(mut last) = self.last_recovery.lock() else {
            return;
        };
        if last.is_some_and(|at| now.saturating_sub(at) < 3_000) {
            return;
        }
        *last = Some(now);
        drop(last);
        for mark in held_moves::marks(&self.home) {
            let active = self
                .offers
                .lock()
                .expect("offers")
                .get(&mark.token)
                .is_some_and(|(_, until)| *until > now);
            let _ = self.resolve(&mark, !active);
        }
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
