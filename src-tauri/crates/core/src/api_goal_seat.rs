//! The core's [`Seat`] for Chord's goal loop: the goals in the session
//! store, the integrated sessions as the core started them, their runs,
//! and the judge under each session's account.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::goal_loop::{Refused, Seat, Wait};
use crate::goals::{Goal, GoalEngine, Lanes};
use crate::integrated::SessionState;
use crate::judge::{Answer, Turn};
use crate::session_store::SessionStore;

use super::Run;

/// The folder the judge runs in, in the workbench's own directory.
const JUDGE_FOLDER: &str = "judge";

pub(super) struct CoreSeat {
    pub(super) store: Option<Arc<SessionStore>>,
    pub(super) lanes: Arc<Lanes>,
    pub(super) integrated: Arc<crate::integrated::Sessions>,
    pub(super) runs: Arc<Mutex<HashMap<String, Run>>>,
    pub(super) registry: crate::adapter::Registry,
    pub(super) home: Option<PathBuf>,
}

/// Makes `change` to the goal of `conversation` while it is the setting
/// `generation` names, in its lane, so it waits for any request for it
/// being carried out. None where the goal was since cleared or set again.
pub(super) fn reported(
    store: &SessionStore,
    lanes: &Lanes,
    conversation: &str,
    generation: &str,
    change: impl FnOnce(&mut Goal),
) -> Result<Option<Goal>, String> {
    lanes.run(conversation, || {
        let mut reported = None;
        store.edit_goal(conversation, |kept| match kept {
            Some(mut kept) if kept.generation == generation => {
                change(&mut kept);
                reported = Some(kept.clone());
                Ok(Some(kept))
            }
            kept => Ok(kept),
        })?;
        Ok(reported)
    })
}

impl CoreSeat {
    fn run(&self, session: &str) -> Option<Run> {
        self.runs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(session)
            .cloned()
    }

    /// Whether an integrated session is at work or asks: not idle. Read
    /// as the session stands, without waiting for its news to go out.
    fn busy(&self, session: &str) -> bool {
        crate::integrated::standing(&self.integrated, session)
            .is_ok_and(|(state, _)| state != SessionState::Idle)
    }

    /// The conversation an integrated session runs, once it said.
    fn conversation_of(&self, session: &str) -> Option<String> {
        crate::integrated::standing(&self.integrated, session)
            .ok()?
            .1
    }
}

impl Seat for CoreSeat {
    fn goal(&self, conversation: &str) -> Option<Goal> {
        self.store.as_ref()?.goal(conversation).ok().flatten()
    }

    fn report(
        &self,
        conversation: &str,
        generation: &str,
        change: &mut dyn FnMut(&mut Goal),
    ) -> Result<Option<Goal>, String> {
        let store = self.store.as_ref().ok_or("no home directory")?;
        reported(store, &self.lanes, conversation, generation, |goal| {
            change(goal)
        })
    }

    fn waits(&self, session: &str, conversation: &str) -> Option<Wait> {
        let Ok((state, _)) = crate::integrated::standing(&self.integrated, session) else {
            return Some(Wait::Busy("the session is not running".into()));
        };
        match state {
            SessionState::Working => return Some(Wait::Busy("the session is working".into())),
            SessionState::Asking => return Some(Wait::Busy("the session asks the user".into())),
            SessionState::Idle => {}
        }
        let run = self.run(session);
        // A gate of the lead's run that is open, and the members of the
        // run, by their conversations.
        let mut members = Vec::new();
        if let (Some(home), Some(token)) = (
            self.home.as_deref(),
            run.as_ref().and_then(|run| run.token.as_deref()),
        ) {
            if let Ok(Some(state)) = crate::run::state(home, token) {
                if state.gates.iter().any(|gate| gate.standing.open()) {
                    return Some(Wait::Blocked("a gate of its run is open".into()));
                }
                members.extend(
                    state
                        .members
                        .into_iter()
                        .filter_map(|member| member.session),
                );
            }
        }
        let started_here = |id: &str| {
            self.run(id)
                .and_then(|run| run.starter)
                .is_some_and(|starter| starter == conversation)
        };
        let waits_on_members = self.integrated.ids().iter().any(|id| {
            id != session
                && (started_here(id)
                    || self
                        .conversation_of(id)
                        .is_some_and(|conversation| members.contains(&conversation)))
                && self.busy(id)
        });
        waits_on_members.then(|| Wait::Blocked("it waits on the sessions it started".into()))
    }

    fn diff_stat(&self, session: &str) -> Option<String> {
        let run = self.run(session)?;
        crate::git::diff_stat(run.cwd.as_deref().unwrap_or(&run.project))
    }

    fn judge(&self, session: &str, turn: &Turn) -> Result<Answer, String> {
        let run = self.run(session).ok_or("the session is not running")?;
        let home = self.home.as_deref().ok_or("no home directory")?;
        let vars = crate::env::environment().vars.clone();
        let config_dir = run
            .config_dir
            .as_deref()
            .filter(|dir| !dir.trim().is_empty())
            .map(|dir| crate::account::expand(home, dir));
        let signed_in = |harness: &dyn crate::adapter::Harness, dir: Option<&Path>| {
            let mut vars = vars.clone();
            let var = harness.describe().dir_var.to_string();
            if let Some(dir) = dir.filter(|_| !var.is_empty()) {
                vars.insert(var, dir.to_string_lossy().into_owned());
            }
            harness
                .signed_in(&crate::adapter::AccountCtx {
                    home,
                    vars: &vars,
                    keychain: &crate::setup::keychain_holds,
                })
                .unwrap_or(true)
        };
        let account = crate::judge::Account {
            harness: &run.agent,
            config_dir: config_dir.as_deref(),
            dirs: run.account.as_ref(),
        };
        let chosen = crate::judge::choose(&self.registry, &vars, &account, home, &signed_in)?;
        let folder = crate::home::dir(home).join(JUDGE_FOLDER);
        std::fs::create_dir_all(&folder)
            .map_err(|e| format!("{} could not be made: {e}", folder.display()))?;
        let ctx = crate::judge::RunCtx {
            vars: &vars,
            home,
            config_dir: chosen.config_dir.as_deref(),
            folder: &folder,
            deadline: std::time::Instant::now() + crate::judge::JUDGE_WAIT,
            models: &chosen.harness.describe().judge_models,
        };
        crate::judge::ask(chosen.runner, &ctx, turn)
    }

    fn deliver(
        &self,
        session: &str,
        conversation: &str,
        generation: &str,
        message: &str,
        text: &str,
        admit: &mut dyn FnMut(&Goal) -> Result<Goal, String>,
    ) -> Result<Goal, Refused> {
        let store = self
            .store
            .as_ref()
            .ok_or_else(|| Refused::No("no home directory".into()))?;
        self.lanes.run(conversation, || {
            deliver(store, generation, conversation, admit, || {
                if let Some(wait) = self.waits(session, conversation) {
                    return Err(Refused::Waits(wait));
                }
                crate::integrated::send_when_idle(
                    &self.integrated,
                    session,
                    conversation,
                    message,
                    text,
                )
                .map_err(Refused::No)
            })
        })
    }
}

/// Sends a goal line by `send` under the store's lock, which every goal
/// request and every other Chord on the store waits for: only while the
/// goal of `conversation` is the setting `generation` names, run by
/// Chord, and `admit` lets it. The goal is kept as `admit` made it once
/// the line went. Where that could not be written, it is tried once more,
/// with the try counted on whatever the goal is by then.
pub(super) fn deliver(
    store: &SessionStore,
    generation: &str,
    conversation: &str,
    admit: &mut dyn FnMut(&Goal) -> Result<Goal, String>,
    send: impl FnOnce() -> Result<(), Refused>,
) -> Result<Goal, Refused> {
    let mut went: Result<Goal, Refused> = Err(Refused::No("the goal was not read".into()));
    let mut send = Some(send);
    let kept = store.edit_goal(conversation, |kept| {
        let Some(goal) = kept
            .clone()
            .filter(|goal| goal.generation == generation)
            .filter(|goal| goal.engine.known() == Some(GoalEngine::Chord))
        else {
            went = Err(Refused::No("the goal was cleared or set again".into()));
            return Ok(kept);
        };
        let after = match admit(&goal) {
            Ok(after) => after,
            Err(why) => {
                went = Err(Refused::No(why));
                return Ok(kept);
            }
        };
        match send.take().map_or(Ok(()), |send| send()) {
            Ok(()) => {
                went = Ok(after.clone());
                Ok(Some(after))
            }
            Err(refused) => {
                went = Err(refused);
                Ok(kept)
            }
        }
    });
    if let (Err(error), Ok(after)) = (&kept, &went) {
        eprintln!("chord: a goal line went but was not counted: {error}");
        let tries = after.tries;
        return store
            .edit_goal(conversation, |kept| {
                Ok(kept.map(|mut kept| {
                    if kept.generation == generation {
                        kept.tries = kept.tries.max(tries);
                        kept.updated_at = after.updated_at;
                    }
                    kept
                }))
            })
            .ok()
            .flatten()
            .ok_or_else(|| Refused::No(format!("the line went but was not counted: {error}")));
    }
    if let Err(error) = kept {
        if went.is_err() {
            return Err(Refused::No(error));
        }
    }
    went
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::MOST_TRIES;
    use crate::scratch::Scratch;

    /// A store with a goal Chord runs for `c1`.
    fn store_with(name: &str, change: impl FnOnce(&mut Goal)) -> (Scratch, SessionStore, Goal) {
        let home = Scratch::new(name);
        let store = SessionStore::new(
            home.path(),
            Arc::new(crate::events::testing::Recorder::default()),
        );
        store
            .hand_over(crate::session_store::SessionData::default())
            .unwrap();
        let mut goal = Goal::new("ship", None, GoalEngine::Chord, 1).unwrap();
        change(&mut goal);
        store.edit_goal("c1", |_| Ok(Some(goal.clone()))).unwrap();
        (home, store, goal)
    }

    fn one_more(goal: &Goal) -> Result<Goal, String> {
        let mut after = goal.clone();
        match after.next_try(2) {
            crate::goals::Verdict::GoesOn => {
                after.went_on(2);
                Ok(after)
            }
            _ => Err("no try left".into()),
        }
    }

    /// A line goes and its try is counted in one step; a line refused,
    /// for a goal set again or paused or out of tries, counts nothing and
    /// is not sent.
    #[test]
    fn a_line_and_its_try_are_one_step_with_the_goal() {
        let (_home, store, goal) = store_with("goal-deliver", |_| {});
        let mut sent = 0;
        let went = deliver(&store, &goal.generation, "c1", &mut one_more, || {
            sent += 1;
            Ok(())
        });
        assert_eq!(went.unwrap().tries, 1);
        assert_eq!(store.goal("c1").unwrap().unwrap().tries, 1);
        assert_eq!(sent, 1);

        // Refused by the session: no try.
        let refused = deliver(&store, &goal.generation, "c1", &mut one_more, || {
            Err(Refused::No("not idle".into()))
        });
        assert_eq!(refused.unwrap_err(), Refused::No("not idle".into()));
        assert_eq!(store.goal("c1").unwrap().unwrap().tries, 1);

        // Another generation: nothing is sent.
        let mut sent = 0;
        let stale = deliver(&store, "another", "c1", &mut one_more, || {
            sent += 1;
            Ok(())
        });
        assert!(stale.is_err());
        assert_eq!(sent, 0);

        // Paused meanwhile: nothing is sent.
        store
            .edit_goal("c1", |kept| {
                Ok(kept.map(|mut kept| {
                    kept.pause(3);
                    kept
                }))
            })
            .unwrap();
        let paused = deliver(&store, &goal.generation, "c1", &mut one_more, || {
            sent += 1;
            Ok(())
        });
        assert!(paused.is_err());
        assert_eq!(sent, 0);
    }

    /// Two Chords that each found a try left both reach the store's step;
    /// only the tries the cap leaves go.
    #[test]
    fn two_deliveries_never_pass_the_cap() {
        let (_home, store, goal) =
            store_with("goal-deliver-cap", |goal| goal.tries = MOST_TRIES - 1);
        let mut sent = 0;
        for _ in 0..2 {
            let _ = deliver(&store, &goal.generation, "c1", &mut one_more, || {
                sent += 1;
                Ok(())
            });
        }
        assert_eq!(sent, 1);
        assert_eq!(store.goal("c1").unwrap().unwrap().tries, MOST_TRIES);
    }
}
