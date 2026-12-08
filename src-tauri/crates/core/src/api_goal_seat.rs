//! The core's [`Seat`] for Chord's goal loop: the goals in the session
//! store, the integrated sessions as the core started them, their runs,
//! and the judge under each session's account.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::goal_loop::Seat;
use crate::goals::{Goal, Lanes};
use crate::integrated::{Event, SessionState};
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
    pub(super) settings: Option<Arc<crate::settings::Store>>,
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

    /// Whether an integrated session is at work or asks: not idle.
    fn busy(&self, session: &str) -> bool {
        crate::integrated::snapshot(&self.integrated, session)
            .is_ok_and(|snapshot| snapshot.state != SessionState::Idle)
    }

    /// The conversation an integrated session runs, once it said.
    fn conversation_of(&self, session: &str) -> Option<String> {
        match crate::integrated::snapshot(&self.integrated, session)
            .ok()?
            .ready
        {
            Some(Event::Ready { session_id, .. }) => Some(session_id),
            _ => None,
        }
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

    fn waits(&self, session: &str, conversation: &str) -> Option<String> {
        let Ok(snapshot) = crate::integrated::snapshot(&self.integrated, session) else {
            return Some("the session is not running".into());
        };
        match snapshot.state {
            SessionState::Working => return Some("the session is working".into()),
            SessionState::Asking => return Some("the session asks the user".into()),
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
                    return Some("a gate of its run is open".into());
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
        waits_on_members.then(|| "it waits on the sessions it started".into())
    }

    fn diff_stat(&self, session: &str) -> Option<String> {
        let run = self.run(session)?;
        crate::git::diff_stat(run.cwd.as_deref().unwrap_or(&run.project))
    }

    fn judge(&self, session: &str, turn: &Turn) -> Result<Answer, String> {
        let run = self.run(session).ok_or("the session is not running")?;
        let home = self.home.as_deref().ok_or("no home directory")?;
        let vars = crate::env::environment().vars.clone();
        let accounts: Vec<crate::account::Dirs> = self
            .settings
            .as_ref()
            .map(|settings| {
                settings
                    .load()
                    .settings
                    .accounts
                    .list
                    .into_values()
                    .map(|account| account.directories)
                    .collect()
            })
            .unwrap_or_default();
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
        let chosen = crate::judge::choose(
            &self.registry,
            &vars,
            &run.agent,
            config_dir.as_deref(),
            &accounts,
            home,
            &signed_in,
        )?;
        let folder = crate::home::dir(home).join(JUDGE_FOLDER);
        std::fs::create_dir_all(&folder)
            .map_err(|e| format!("{} could not be made: {e}", folder.display()))?;
        let ctx = crate::judge::RunCtx {
            vars: &vars,
            config_dir: chosen.config_dir.as_deref(),
            folder: &folder,
            deadline: std::time::Instant::now() + crate::judge::JUDGE_WAIT,
        };
        crate::judge::ask(chosen.runner, &ctx, turn)
    }

    fn send(&self, session: &str, message: &str, text: &str) -> Result<(), String> {
        crate::integrated::send(&self.integrated, session, message, text, &[])
    }
}
