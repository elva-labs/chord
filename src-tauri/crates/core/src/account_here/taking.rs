//! A session another of the user's machines sends here. That machine holds
//! the session and offers it in the account under a claim, and this one
//! continues it as a window here would. The run belongs to this machine: it
//! goes on without the connection it was asked for on, and the asking
//! machine calls again to hear how far it is. The account alone says where
//! the session is once the run ended.
use super::continuing::{
    CheckLine, ContinueChecks, ContinueChoice, ContinueOutcome, ContinueProgress, MovedHere, Step,
    StepState,
};
use super::holding::held;
use super::AccountHere;
use crate::account_signin::Cancel;
use serde::{Deserialize, Serialize};

/// What the machine that sends a session asks.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeIn {
    pub token: String,
    /// The sender can describe its agent even before publishing an offer.
    pub harness: Option<String>,
    pub harness_account: Option<String>,
    pub version: Option<crate::carry::Version>,
    /// A checkout chosen on this machine, also just after a clone.
    #[serde(default)]
    pub folder: Option<String>,
    /// The claim the session is offered under. Without one only the checks
    /// are answered.
    #[serde(default)]
    pub claim: Option<String>,
    /// Another harness account to continue under.
    #[serde(default)]
    pub account: Option<String>,
    /// The ids of the warnings the user went on past.
    #[serde(default)]
    pub warnings: Vec<String>,
    /// Stops the run of `claim` before its next step.
    #[serde(default)]
    pub cancel: bool,
    /// Asks only what is kept here of the move made under `claim`.
    #[serde(default)]
    pub arrival: bool,
}

/// How far a session is on its way here.
#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TakenIn {
    /// Nothing runs: what continuing it here would do, and the device id an
    /// offer to this machine names.
    Checks {
        device: String,
        /// None while the account does not show the session here.
        checks: Option<Box<ContinueChecks>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        prerequisites: Option<Vec<CheckLine>>,
        signed_out: bool,
        notes_on: bool,
        /// The messages of other devices are taken in as such, which the
        /// hold of the session is to say.
        takes_messages: bool,
    },
    Working {
        progress: Option<ContinueProgress>,
        /// Its home is being written, when it is too late to cancel.
        late: bool,
    },
    Ended {
        outcome: Box<ContinueOutcome>,
    },
    /// The move made under the claim, as it is kept here until the session
    /// goes on; none once it did, or went elsewhere.
    Arrival {
        moved: Option<Box<MovedHere>>,
    },
    /// It ended on an error, or was cancelled before it began.
    Failed {
        reason: String,
    },
}

/// The run of a session sent here.
pub(super) struct Taking {
    claim: String,
    cancel: Cancel,
    progress: Option<ContinueProgress>,
    late: bool,
    ended: Option<Result<ContinueOutcome, String>>,
    at: u64,
}

/// How long the end of a run is kept for the machine that asked.
const TOLD_FOR_MS: u64 = 10 * 60 * 1000;

impl Taking {
    fn view(&self) -> TakenIn {
        match &self.ended {
            None => TakenIn::Working {
                progress: self.progress.clone(),
                late: self.late,
            },
            Some(Ok(outcome)) => TakenIn::Ended {
                outcome: Box::new(outcome.clone()),
            },
            Some(Err(reason)) => TakenIn::Failed {
                reason: reason.clone(),
            },
        }
    }
}

/// Ends the run of `claim` however its thread ends.
struct Ending {
    here: AccountHere,
    token: String,
    claim: String,
    ended: Result<ContinueOutcome, String>,
}

impl Ending {
    fn run(&mut self, choice: &ContinueChoice, cancel: &Cancel) {
        self.ended = self.here.continue_here(
            choice,
            |progress| {
                self.here.with_run(&self.token, &self.claim, |run| {
                    run.late |= progress.step == Step::Home && progress.state == StepState::Started;
                    run.progress = Some(progress);
                });
            },
            cancel,
        );
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        let ended = std::mem::replace(&mut self.ended, Err(String::new()));
        self.here.with_run(&self.token, &self.claim, |run| {
            run.ended = Some(ended);
        });
        // The window lists what moved here, or what waits on the account.
        self.here.inner.poke();
    }
}

impl AccountHere {
    fn with_run(&self, token: &str, claim: &str, act: impl FnOnce(&mut Taking)) {
        let mut all = held(&self.inner.moves.taking);
        if let Some(run) = all.get_mut(token).filter(|run| run.claim == claim) {
            act(run);
        }
    }

    /// What is kept here of the move of `token` made under `claim`. Fails
    /// while that is not written yet.
    fn arrival(&self, token: &str, claim: &str) -> Result<TakenIn, String> {
        if crate::held_moves::check_claimed(&self.inner.home, token).is_err()
            || self
                .continue_waiting()
                .iter()
                .any(|run| run.token == token && run.taken_in && !run.waiting.only_forget)
        {
            return Err("The move is not finished yet.".into());
        }
        // What cannot be read now is not the same as no move kept.
        self.inner.moves_here(|_| ())?;
        self.inner
            .engine_now()?
            .homed_here()
            .map_err(|e| e.to_string())?;
        let moved = self
            .moved_here()
            .into_iter()
            .find(|one| {
                let ticket = one.continued.transfer.as_ref();
                one.token == token && ticket.is_some_and(|ticket| ticket.id == claim)
            })
            .map(Box::new);
        Ok(TakenIn::Arrival { moved })
    }

    /// Takes in the session `asked` names into the project of it among
    /// `folders`, or answers how far that is. Asked again under a claim it
    /// knows it starts nothing, and under one this machine forgot when it
    /// restarted the account refuses what was claimed already.
    pub fn take_in(&self, asked: &TakeIn, folders: &[String]) -> Result<TakenIn, String> {
        let folders = asked
            .folder
            .as_ref()
            .map(std::slice::from_ref)
            .unwrap_or(folders);
        let Some(claim) = &asked.claim else {
            let device = self.hold_destination()?;
            self.inner
                .engine_now()?
                .pull(self.inner.time.now())
                .map_err(|e| e.to_string())?;
            let listed = self
                .inner
                .engine_now()?
                .carrying(&asked.token)
                .map_err(|e| e.to_string())?
                .is_some_and(|one| one.offer.is_some());
            let checks = listed
                .then(|| {
                    self.continue_checks(&asked.token, folders, None, asked.account.as_deref())
                })
                .transpose()?
                .map(Box::new);
            let mut signed_out = false;
            let prerequisites = asked.harness.as_deref().map(|id| {
                let account = asked
                    .account
                    .as_deref()
                    .or(asked.harness_account.as_deref())
                    .filter(|name| !name.eq_ignore_ascii_case(super::continuing::OWN_ACCOUNT));
                let (lines, dir) =
                    self.inner
                        .agent_checks(Some(id), account, asked.version.as_ref());
                if let (Some(dir), Some(agent)) =
                    (dir, self.inner.settings.registry().adapter_for(id))
                {
                    let mut vars = crate::env::environment().vars.clone();
                    let var = &agent.describe().dir_var;
                    if !var.is_empty() {
                        vars.insert(var.to_string(), dir.to_string_lossy().into_owned());
                    }
                    // A login that might be in the keychain is unknown.
                    signed_out = agent.signed_in(&crate::adapter::AccountCtx {
                        home: &self.inner.home,
                        vars: &vars,
                        keychain: &|_| cfg!(target_os = "macos"),
                    }) == Some(false);
                }
                lines
            });
            return Ok(TakenIn::Checks {
                prerequisites,
                signed_out,
                notes_on: self.inner.settings.load().settings.notes_on,
                device,
                checks,
                takes_messages: true,
            });
        };
        if asked.arrival {
            return self.arrival(&asked.token, claim);
        }
        let now = self.inner.time.now();
        let cancel = Cancel::new();
        {
            let mut all = held(&self.inner.moves.taking);
            all.retain(|_, run| run.ended.is_none() || now.saturating_sub(run.at) < TOLD_FOR_MS);
            match all.get_mut(&asked.token) {
                Some(run) if run.claim == *claim => {
                    if asked.cancel {
                        run.cancel.cancel();
                    }
                    return Ok(run.view());
                }
                // An earlier run of it takes back what it did first.
                Some(run) if run.ended.is_none() => {
                    return Ok(TakenIn::Working {
                        progress: None,
                        late: false,
                    })
                }
                _ => {}
            }
            let ended = asked
                .cancel
                .then(|| Err("The move was cancelled.".to_string()));
            let run = Taking {
                claim: claim.clone(),
                cancel: cancel.clone(),
                progress: None,
                late: false,
                ended,
                at: now,
            };
            let view = run.view();
            all.insert(asked.token.clone(), run);
            if asked.cancel {
                return Ok(view);
            }
        }
        let choice = ContinueChoice {
            claim: Some(claim.clone()),
            token: asked.token.clone(),
            folders: folders.to_vec(),
            into: None,
            account: asked.account.clone(),
            warnings: asked.warnings.clone(),
        };
        let mut ending = Ending {
            here: self.clone(),
            token: asked.token.clone(),
            claim: claim.clone(),
            ended: Err("Taking the session in was cut off.".into()),
        };
        // A thread that does not start drops the run, which says so.
        std::thread::Builder::new()
            .name("account-take-in".into())
            .spawn(move || ending.run(&choice, &cancel))
            .map_err(|e| e.to_string())?;
        Ok(TakenIn::Working {
            progress: None,
            late: false,
        })
    }
}
