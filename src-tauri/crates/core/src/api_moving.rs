use super::Core;
#[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
use crate::account_here::holding::{Request, Status};
use crate::taken::moving::device_of;
use crate::{held_moves, integrated};
use std::collections::HashSet;
use std::path::Path;

impl Core {
    /// Work starts in the run `id`: a session that moved here goes on here
    /// from now on, whichever device asked for it, and is not moved back.
    /// Refuses where it is on its way back already.
    pub(crate) fn goes_on_here(&self, id: &str) -> Result<(), String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows", target_os = "linux"),
            not(target_env = "musl")
        ))]
        if let (Some(account), Some(token)) =
            (&self.account, self.run(id).ok().and_then(|run| run.token))
        {
            return account.stay_here(token.trim());
        }
        let _ = id;
        Ok(())
    }

    /// Moves the session `token` back to the machine it came from, ending
    /// its run here first, also one that is only starting.
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    pub fn move_back(&self, token: &str) -> Result<crate::account_here::MovedBack, String> {
        let token = token.trim();
        self.account()?.move_back(token, || self.end_runs_of(token))
    }

    /// Gives the session `token` back to the machine that sent it here under
    /// `claim`.
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    pub(crate) fn move_back_of(
        &self,
        token: &str,
        claim: &str,
    ) -> Result<crate::account_here::MovedBack, String> {
        let token = token.trim();
        self.account()?
            .move_back_of(token, claim, || self.end_runs_of(token))
    }

    /// Ends the runs of the session `token`, which starts none any more.
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    pub(super) fn end_runs_of(&self, token: &str) -> Result<(), String> {
        // A start under way holds the gate until its run is known.
        drop(self.move_gate.write().map_err(|e| e.to_string())?);
        if self.sessions.holding(token).is_some() {
            return Err("It runs in a terminal here. Close that first.".into());
        }
        let runs: Vec<String> = self
            .runs
            .lock()
            .map_err(|e| e.to_string())?
            .iter()
            .filter(|(id, run)| {
                run.token.as_deref().map(str::trim) == Some(token) && self.integrated.holds(id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in runs {
            integrated::stop_for_takeover(&self.integrated, &id)?;
        }
        Ok(())
    }

    /// An authored message can come back with its reservation when a move
    /// is cancelled. Only the same author can reuse it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn replay_message(
        &self,
        id: &str,
        message: &str,
        text: &str,
        images: &[integrated::Image],
        sender: Option<integrated::MessageSender>,
        written: Option<u64>,
        request: Option<&str>,
    ) -> Result<(), String> {
        let sender = sender.map(integrated::MessageSender::clean);
        let reservation = match self.authors.get(message) {
            Some(known) if sender.as_ref() == Some(&known) => None,
            _ => Some(self.authors.reserve(message, sender.as_ref())?),
        };
        let result = integrated::moving::replay(
            &self.integrated,
            id,
            message,
            text,
            images,
            sender,
            written,
            request,
        );
        if result.is_err() && !integrated::given(&self.integrated, id, message) {
            if let Some(reservation) = reservation {
                self.authors.forget(message, reservation);
            }
            return result;
        }
        self.fork_said(id);
        Ok(())
    }

    /// Sends the messages that wait for the session `token` to its run `id`,
    /// in the order they were queued. One that cannot be sent is said in the
    /// conversation and keeps waiting for the next start, and those after it
    /// go.
    pub(super) fn deliver_queue(&self, home: &Path, token: &str, id: &str) {
        let warn = |message| integrated::moving::warn(&self.integrated, id, message);
        let queue = match held_moves::queued(home, token) {
            Ok(queue) => queue,
            Err(why) => return warn(why),
        };
        let mut kept: Vec<serde_json::Value> = Vec::new();
        let mut silent = HashSet::new();
        for (i, event) in queue.iter().enumerate() {
            if let Err(why) = self.deliver(id, token, event, &mut silent) {
                kept.push(event.clone());
                let text: String = event["text"]
                    .as_str()
                    .unwrap_or("with no text")
                    .chars()
                    .take(80)
                    .collect();
                warn(format!(
                    "A queued message could not be sent ({why}). It is kept for the next start of this session: {text}"
                ));
                continue;
            }
            let waiting = [&kept, &queue[i + 1..]].concat();
            if let Err(why) = held_moves::save_queue(home, token, &waiting) {
                return warn(format!(
                    "The queued messages could not be written ({why}), so those left were not sent."
                ));
            }
        }
    }

    fn deliver(
        &self,
        id: &str,
        token: &str,
        event: &serde_json::Value,
        silent: &mut HashSet<String>,
    ) -> Result<(), String> {
        if let (Some(_), Some(taken)) = (device_of(event), &self.integrated.taken) {
            self.goes_on_here(id)?;
            return self.deliver_moved(taken, id, token, event, silent);
        }
        let message = event["message"].as_str().ok_or("it has no id")?;
        let text = event["text"].as_str().ok_or("it has no text")?;
        let images: Vec<integrated::Image> =
            serde_json::from_value(event["images"].clone()).map_err(|e| e.to_string())?;
        let sender = serde_json::from_value(event["sender"].clone()).map_err(|e| e.to_string())?;
        self.goes_on_here(id)?;
        self.replay_message(
            id,
            message,
            text,
            &images,
            sender,
            event["written"].as_u64(),
            event["userRequest"].as_str(),
        )
    }

    /// Takes in a session another machine sends here, into the project of
    /// it among those open here.
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    pub fn session_take_in(
        &self,
        asked: &crate::account_here::taking::TakeIn,
    ) -> Result<crate::account_here::taking::TakenIn, String> {
        let folders: Vec<String> = self
            .open_projects()
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        self.account()?.take_in(asked, &folders)
    }

    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    pub fn session_hold(&self, req: &Request) -> Result<Status, String> {
        let rows = self.sessions_held();
        let row = rows
            .iter()
            .find(|r| r.token == req.token)
            .ok_or("The session is not listed on its machine.")?;
        // A window can still be on an earlier conversation. It does not
        // supply the core's unsettled flag.
        if !req.cancel && !req.check && !req.renew && row.run.is_none() {
            if row.unsettled {
                return Err(crate::sessions_held::UNREADABLE.into());
            }
            if let Some(id) = row
                .conversation
                .as_deref()
                .filter(|_| self.sessions_held.window_tells())
            {
                self.current_of(
                    &row.harness,
                    Path::new(&row.project),
                    id,
                    row.detached == Some(true),
                )
                .map_err(|_| crate::sessions_held::UNREADABLE)?;
            }
        }
        let account = self.account()?;
        if req.cancel {
            if let Some(id) = self.live_run(&req.token) {
                integrated::moving::disarm(&self.integrated, &id, &req.claim)
            }
        }
        account.hold(req, row, |save| {
            if !self.settle_before_move(&req.token, req.now)? {
                return Ok(false);
            }
            let _gate = self.move_gate.write().map_err(|e| e.to_string())?;
            if self
                .leading
                .lock()
                .map_err(|e| e.to_string())?
                .contains(&req.token)
            {
                return Ok(false);
            }
            let mut family = std::collections::HashSet::from([req.token.as_str()]);
            loop {
                let count = family.len();
                for child in &rows {
                    if child.starter.as_deref().is_some_and(|s| family.contains(s)) {
                        family.insert(&child.token);
                    }
                }
                if family.len() == count {
                    break;
                }
            }
            let children_busy = rows.iter().any(|r| {
                r.token != req.token
                    && family.contains(r.token.as_str())
                    && (r.running == Some(true)
                        || self
                            .live_run(&r.token)
                            .is_some_and(|id| self.integrated_snapshot(&id).is_ok_and(|s| s.turn)))
            });
            let run = self
                .runs
                .lock()
                .map_err(|e| e.to_string())?
                .iter()
                .find(|(id, r)| {
                    r.token.as_deref().map(str::trim) == Some(req.token.as_str())
                        && self.integrated.holds(id)
                })
                .map(|(id, _)| id.clone());
            if let Some(id) = run {
                return integrated::moving::freeze_for(
                    &self.integrated,
                    &id,
                    &req.claim,
                    req.now,
                    children_busy,
                    req.takes_command_results,
                    save,
                );
            }
            if children_busy {
                return Ok(false);
            }
            if let Some(id) = self.sessions.holding(&req.token) {
                if row.running != Some(false) && !req.now {
                    return Ok(false);
                }
                self.sessions.freeze(&id, || save(vec![], &[]))?;
                crate::pty::end(
                    &self.sessions,
                    std::slice::from_ref(&id),
                    std::time::Duration::from_secs(5),
                );
                if self.sessions.holds(&id) {
                    return Err("Could not confirm that the terminal stopped.".into());
                }
            } else {
                save(vec![], &[])?;
            }
            Ok(true)
        })
    }
}
