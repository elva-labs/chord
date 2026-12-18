//! Reviewer takeover decisions and trusted harness signals.
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use super::{Core, Run};
use crate::events::Sink;
use crate::run::attempts::{self, Attempt, Launch, Scope, Signature};
use crate::team::When;

fn seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn request(sink: &Arc<dyn Sink>, attempt: &Attempt) {
    let Some(launch) = &attempt.launch else {
        return;
    };
    sink.emit(
        crate::show::CONDUCT_REQUEST,
        json!({
            "id": format!("review-{}-{}", attempt.token, seconds()), "tool":"review_takeover",
            "arguments":{"token":attempt.token,"project":launch.project},
            "cwd":launch.project,"session":attempt.lead
        }),
    );
}

/// One wake at the earliest known reset, restored from the run after restart.
fn schedule(sink: Arc<dyn Sink>, attempt: Attempt, at: u64) {
    static TIMERS: OnceLock<Mutex<HashSet<(std::path::PathBuf, String, u64)>>> = OnceLock::new();
    let key = (attempt.worktree.clone(), attempt.token.clone(), at);
    if !TIMERS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key)
    {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(at.saturating_sub(seconds())));
        request(&sink, &attempt);
    });
}

impl Core {
    pub(super) fn review_register(&self, run: &Run) -> Result<(), String> {
        let (Some(home), Some(token)) = (self.home.as_deref(), run.token.as_deref()) else {
            return Ok(());
        };
        if !run.reads_only || run.harness_agent.is_some() || attempts::read(home, token)?.is_some()
        {
            return Ok(());
        }
        let Some(member) = crate::run::Runs::existing(home)?
            .map(|r| r.member(token))
            .transpose()?
            .flatten()
        else {
            return Ok(());
        };
        let settings = self.settings()?.load();
        let Some(role) =
            crate::agents::find(&self.registry, &settings.settings.agents, &member.agent)
        else {
            return Ok(());
        };
        if role.fallbacks()?.is_empty() {
            return Ok(());
        }
        let Some(state) = crate::run::state(home, &member.lead)? else {
            return Ok(());
        };
        let Some(gate) = state.gates.iter().find(|g| {
            g.gate.who.eq_ignore_ascii_case(&member.agent) && g.standing.open() && !g.at_limit
        }) else {
            return Ok(());
        };
        let (on, plan, folder) = match gate.gate.when {
            When::Plan => {
                let Some(plan) = &state.plan else {
                    return Ok(());
                };
                (plan.hash.clone(), Some(plan.version), member.folder.clone())
            }
            When::Change => {
                let Some(place) = state
                    .places
                    .iter()
                    .find(|p| p.folder == member.folder)
                    .or_else(|| state.places.first())
                else {
                    return Ok(());
                };
                (place.change.clone()?, None, place.folder.clone())
            }
        };
        let account = run.account.clone().unwrap_or_default();
        let named = settings
            .settings
            .accounts
            .list
            .iter()
            .find(|(_, a)| a.directories == account)
            .map(|(name, _)| name.clone());
        let signature = Signature {
            harness: run.agent.clone(),
            model: run.model.clone().unwrap_or_default(),
            effort: run.effort.clone(),
            account: named,
            directory: run.config_dir.clone(),
        };
        let scope = Scope {
            gate: gate.gate.id,
            on,
            plan,
            folder,
            round: gate.asks + 1,
        };
        let review = serde_json::to_string(&scope).map_err(|e| e.to_string())?;
        let findings = gate
            .verdict
            .as_ref()
            .map(|v| v.findings.clone())
            .unwrap_or_default();
        attempts::begin(
            home,
            &Attempt {
                launch: Some(Launch {
                    choices: role.fallbacks()?,
                    ask_every_start: role
                        .later
                        .get("askEveryStart")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    primary: Some(signature.clone()),
                    project: run.project.clone(),
                    harness: run.agent.clone(),
                    mode: run.mode.clone(),
                    account,
                    instructions: role.description.clone(),
                }),
                token: token.into(),
                lead: member.lead,
                review,
                role: member.agent,
                scope,
                worktree: member.folder,
                brief: member.brief,
                findings,
                signature,
                choice: 0,
                state: "active".into(),
                resets_at: None,
                reason: None,
            },
        )
    }

    pub(super) fn review_start_check(&self, run: &Run) -> Result<(), String> {
        let (Some(home), Some(token)) = (self.home.as_deref(), run.token.as_deref()) else {
            return Ok(());
        };
        let Some(a) = attempts::read(home, token)? else {
            return Ok(());
        };
        let launch = a
            .launch
            .as_ref()
            .ok_or("The attempt has no saved start context.")?;
        let cap = launch
            .mode
            .as_deref()
            .and_then(|mode| {
                self.registry
                    .adapter_for(&launch.harness)?
                    .describe()
                    .mode(mode)
            })
            .map(|mode| mode.standing)
            .unwrap_or(0);
        let standing = run
            .mode
            .as_deref()
            .and_then(|mode| self.registry.adapter_for(&run.agent)?.describe().mode(mode))
            .map(|mode| mode.standing);
        if a.state != "active"
            || !run.reads_only
            || run.project != launch.project
            || run.agent != a.signature.harness
            || run.model.as_deref().unwrap_or_default() != a.signature.model
            || run.config_dir != a.signature.directory
            || run.cwd.as_deref().unwrap_or(&run.project) != a.worktree
            || standing.is_none_or(|s| s > cap)
        {
            return Err(
                "The start would change this review's saved identity, scope or permissions.".into(),
            );
        }
        Ok(())
    }

    pub(super) fn review_tap(&self, sink: Arc<dyn Sink>, token: Option<&str>) -> Arc<dyn Sink> {
        match (self.home.as_ref(), token) {
            (Some(home), Some(token)) => Arc::new(Tap {
                sink,
                home: home.clone(),
                token: token.into(),
                limit: Mutex::new(None),
            }),
            _ => sink,
        }
    }

    pub(super) fn review_recover(&self, lead: &str) {
        let Some(home) = self.home.as_deref() else {
            return;
        };
        if let Ok(all) = attempts::list(home, lead) {
            let mut seen = HashSet::new();
            for attempt in all.into_iter().rev() {
                if seen.insert(attempt.review.clone())
                    && (attempt.state == "limited"
                        || (attempt.state == "active"
                            && crate::run::Runs::existing(home)
                                .ok()
                                .flatten()
                                .and_then(|r| r.member(&attempt.token).ok().flatten())
                                .is_none()))
                {
                    schedule(self.sink.clone(), attempt, 0);
                }
            }
        }
    }

    pub fn review_hold(&self, token: &str) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("No home directory.")?;
        let ids: Vec<String> = self
            .runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, r)| r.token.as_deref() == Some(token))
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            crate::integrated::stop_for_takeover(&self.integrated, &id)?;
        }
        attempts::hold(home, token)?;
        if let Some(attempt) = attempts::read(home, token)? {
            self.run_changed(&attempt.lead);
        }
        Ok(())
    }

    /// Stops the exhausted process before atomically reserving the next saved choice.
    pub fn review_next(&self, token: &str) -> Result<Option<Attempt>, String> {
        let home = self.home.as_deref().ok_or("No home directory.")?;
        let Some(old) = attempts::read(home, token)? else {
            return Ok(None);
        };
        let reserved = old.state == "held"
            || old.state == "active"
                && crate::run::Runs::existing(home)?
                    .map(|r| r.member(token))
                    .transpose()?
                    .flatten()
                    .is_none();
        if !reserved && old.state != "limited" {
            return Ok(None);
        }
        let ids: Vec<String> = self
            .runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, r)| r.token.as_deref() == Some(token))
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            crate::integrated::stop_for_takeover(&self.integrated, &id)?;
        }
        let stored = self.settings()?.load();
        if stored.unreadable || !stored.settings.agents_on {
            return Ok(None);
        }
        let Some(_role) = crate::agents::find(&self.registry, &stored.settings.agents, &old.role)
        else {
            return Ok(None);
        };
        let Some(state) = crate::run::state(home, &old.lead)? else {
            return Ok(None);
        };
        let Some(gate) = state
            .gates
            .iter()
            .find(|g| g.gate.id == old.scope.gate && g.standing.open() && !g.at_limit)
        else {
            return Ok(None);
        };
        if gate.gate.when == When::Plan
            && state.plan.as_ref().map(|p| p.hash.as_str()) != Some(old.scope.on.as_str())
        {
            return Ok(None);
        }
        if gate.gate.when == When::Change
            && !state.places.iter().any(|p| {
                p.folder == old.scope.folder && p.change.as_deref() == Ok(old.scope.on.as_str())
            })
        {
            return Ok(None);
        }
        if reserved {
            let next = attempts::resume(home, token)?;
            self.run_changed(&next.lead);
            return Ok(Some(next));
        }
        let all = attempts::list(home, &old.lead)?;
        let launch = old
            .launch
            .as_ref()
            .ok_or("The review has no saved start context.")?;
        let primary = launch.primary.as_ref().unwrap_or(&old.signature);
        let mut choices = vec![crate::agents::Fallback {
            harness: primary.harness.clone(),
            model: primary.model.clone(),
            effort: primary.effort.clone(),
            account: None,
            later: Default::default(),
        }];
        choices.extend(launch.choices.clone());
        for (index, choice) in choices.into_iter().enumerate() {
            if all
                .iter()
                .rev()
                .find(|a| a.review == old.review && a.choice == index)
                .is_some_and(|a| a.resets_at.is_none_or(|at| at > seconds()))
            {
                continue;
            }
            let Some(harness) = self.registry.adapter_for(&choice.harness) else {
                continue;
            };
            if harness.integrated().is_none() {
                continue;
            }
            if state
                .run
                .team
                .members
                .iter()
                .find(|m| m.agent.eq_ignore_ascii_case(&old.role))
                .is_none_or(|m| {
                    !m.models.is_empty()
                        && !m.models.iter().any(|model| {
                            model.harness == choice.harness && model.model == choice.model
                        })
                })
            {
                continue;
            }
            let dirs = match choice.account.as_deref() {
                Some("Default") => crate::account::Dirs::default(),
                Some(name) => {
                    let Some(account) = stored.settings.accounts.list.get(name) else {
                        continue;
                    };
                    if !account.directories.0.contains_key(&choice.harness) {
                        continue;
                    }
                    account.directories.clone()
                }
                None => launch.account.clone(),
            };
            let mut vars = crate::env::environment().vars.clone();
            let dir = dirs.of(&choice.harness).map(str::to_string);
            if let Some(dir) = &dir {
                vars.insert(
                    harness.describe().dir_var.to_string(),
                    crate::account::expand(home, dir)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            if harness.detect(&vars).is_none()
                || harness.signed_in(&crate::adapter::AccountCtx {
                    home,
                    vars: &vars,
                    keychain: &crate::setup::keychain_holds,
                }) == Some(false)
            {
                continue;
            }
            let account = choice.account.or_else(|| {
                stored
                    .settings
                    .accounts
                    .list
                    .iter()
                    .find(|(_, a)| a.directories == dirs)
                    .map(|(name, _)| name.clone())
            });
            let signature = Signature {
                harness: choice.harness,
                model: choice.model,
                effort: choice.effort,
                account,
                directory: dir,
            };
            let next = attempts::replace(
                home,
                token,
                &uuid::Uuid::new_v4().to_string(),
                signature,
                index,
            )?;
            self.run_changed(&old.lead);
            return Ok(Some(next));
        }
        if let Some(at) = all
            .iter()
            .filter(|a| a.review == old.review)
            .filter_map(|a| a.resets_at)
            .filter(|at| *at > seconds())
            .min()
        {
            schedule(self.sink.clone(), old, at);
        }
        Ok(None)
    }
}

struct Tap {
    sink: Arc<dyn Sink>,
    home: std::path::PathBuf,
    token: String,
    limit: Mutex<Option<Option<u64>>>,
}
impl Sink for Tap {
    fn emit(&self, event: &str, payload: Value) {
        self.sink.emit(event, payload.clone());
        if event != crate::integrated::INTEGRATED_EVENT {
            return;
        }
        let body = payload.get("event").unwrap_or(&payload);
        match body["type"].as_str() {
            Some("ready" | "configured") => {
                let _ = attempts::update(&self.home, &self.token, |a| {
                    if let Some(model) = body["model"].as_str() {
                        a.signature.model = model.into();
                    }
                    if let Some(effort) = body["effort"].as_str() {
                        a.signature.effort = Some(effort.into());
                    }
                });
            }
            Some("limitReached") => {
                *self.limit.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(body["resetsAt"].as_u64());
            }
            Some("turnEnded") => {
                let limit = self.limit.lock().unwrap_or_else(|e| e.into_inner()).take();
                if body["outcome"] == "failed" {
                    if let Some(reset) = limit {
                        if attempts::limited(&self.home, &self.token, reset).unwrap_or(false) {
                            if let Ok(Some(attempt)) = attempts::read(&self.home, &self.token) {
                                request(&self.sink, &attempt);
                                self.sink
                                    .emit(crate::show::RUN_CHANGED, json!({"lead":attempt.lead}));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::testing::Recorder;
    use crate::run::tests::started;
    use crate::team::QUICK_FIX;

    #[test]
    fn only_a_failed_turn_with_a_trusted_limit_moves_attempt_ownership() {
        let (home, dir) = started(
            "review-runtime-signals",
            QUICK_FIX,
            &[("review-a", "Reviewer", true)],
        );
        let a = Attempt {
            token: "review-a".into(),
            lead: "lead".into(),
            review: "review".into(),
            role: "Reviewer".into(),
            scope: Scope {
                gate: 1,
                on: "change".into(),
                plan: None,
                folder: dir.to_path_buf(),
                round: 1,
            },
            worktree: dir.to_path_buf(),
            brief: "Read the change.".into(),
            findings: String::new(),
            signature: Signature {
                harness: "claude-code".into(),
                model: "opus".into(),
                effort: Some("high".into()),
                account: None,
                directory: None,
            },
            choice: 0,
            state: "active".into(),
            resets_at: None,
            reason: None,
            launch: Some(Launch {
                choices: Vec::new(),
                ask_every_start: false,
                primary: None,
                project: dir.to_path_buf(),
                harness: "claude-code".into(),
                mode: None,
                account: Default::default(),
                instructions: "Read only.".into(),
            }),
        };
        attempts::begin(&home, &a).unwrap();
        attempts::notes(&home, &a.token, "Evidence checked; tests remain.").unwrap();
        let recorder = Arc::new(Recorder::default());
        let tap = Tap {
            sink: recorder.clone(),
            home: home.to_path_buf(),
            token: a.token.clone(),
            limit: Mutex::new(None),
        };
        for event in [
            json!({"type":"textDelta","text":"usage limit reached"}),
            json!({"type":"error","kind":"notLoggedIn"}),
            json!({"type":"turnEnded","outcome":"failed"}),
        ] {
            tap.emit(crate::integrated::INTEGRATED_EVENT, event);
        }
        assert_eq!(
            attempts::read(&home, &a.token).unwrap().unwrap().state,
            "active"
        );
        tap.emit(
            crate::integrated::INTEGRATED_EVENT,
            json!({"type":"limitReached","resetsAt":1234}),
        );
        tap.emit(
            crate::integrated::INTEGRATED_EVENT,
            json!({"type":"turnEnded","outcome":"stopped"}),
        );
        assert_eq!(
            attempts::read(&home, &a.token).unwrap().unwrap().state,
            "active"
        );
        tap.emit(
            crate::integrated::INTEGRATED_EVENT,
            json!({"type":"configured","model":"sonnet","effort":"medium"}),
        );
        tap.emit(
            crate::integrated::INTEGRATED_EVENT,
            json!({"type":"limitReached","resetsAt":1234}),
        );
        tap.emit(
            crate::integrated::INTEGRATED_EVENT,
            json!({"type":"turnEnded","outcome":"failed"}),
        );
        let saved = attempts::read(&home, &a.token).unwrap().unwrap();
        assert_eq!(saved.state, "limited");
        assert_eq!(saved.findings, "Evidence checked; tests remain.");
        assert_eq!(saved.signature.model, "sonnet");
        assert!(recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|(name, _)| name == crate::show::CONDUCT_REQUEST));
    }
}
