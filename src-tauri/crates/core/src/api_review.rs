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
    schedule_with(sink, attempt, at, seconds(), move |_| {
        wait_until(at, seconds, std::thread::sleep);
    });
}

fn wait_until(at: u64, now: impl Fn() -> u64, mut wait: impl FnMut(Duration)) {
    loop {
        let remaining = at.saturating_sub(now());
        if remaining == 0 {
            break;
        }
        wait(Duration::from_secs(remaining.min(20)));
    }
}

fn schedule_with(
    sink: Arc<dyn Sink>,
    attempt: Attempt,
    at: u64,
    now: u64,
    wait: impl FnOnce(Duration) + Send + 'static,
) -> bool {
    static TIMERS: OnceLock<Mutex<HashSet<(std::path::PathBuf, String, u64)>>> = OnceLock::new();
    let key = (attempt.worktree.clone(), attempt.token.clone(), at);
    if !TIMERS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key)
    {
        return false;
    }
    std::thread::spawn(move || {
        wait(Duration::from_secs(at.saturating_sub(now)));
        request(&sink, &attempt);
    });
    true
}

fn login_folder(
    registry: &crate::adapter::Registry,
    home: &std::path::Path,
    harness: &str,
    directory: Option<&str>,
) -> Option<std::path::PathBuf> {
    let description = registry.adapter_for(harness)?.describe();
    Some(crate::account::directory_identity(
        &crate::account::harness_dir(
            description,
            home,
            directory,
            &crate::env::environment().vars,
        ),
    ))
}

fn same_login(
    registry: &crate::adapter::Registry,
    home: &std::path::Path,
    harness: &str,
    first: Option<&str>,
    second: Option<&str>,
) -> bool {
    login_folder(registry, home, harness, first)
        .is_some_and(|folder| Some(folder) == login_folder(registry, home, harness, second))
}

fn login_account(
    registry: &crate::adapter::Registry,
    home: &std::path::Path,
    harness: &str,
    directory: Option<&str>,
    accounts: &crate::settings::Accounts,
) -> Option<String> {
    if same_login(registry, home, harness, directory, None) {
        return None;
    }
    accounts
        .list
        .iter()
        .find(|(_, account)| {
            account.directories.0.contains_key(harness)
                && same_login(
                    registry,
                    home,
                    harness,
                    directory,
                    account.directories.of(harness),
                )
        })
        .map(|(name, _)| name.clone())
}

fn register(
    registry: &crate::adapter::Registry,
    store: &crate::settings::Store,
    home: &std::path::Path,
    run: &Run,
) -> Result<(), String> {
    let Some(token) = run.token.as_deref() else {
        return Ok(());
    };
    if !run.reads_only || run.harness_agent.is_some() {
        return Ok(());
    }
    let Some(member) = crate::run::Runs::existing(home)?
        .map(|r| r.member(token))
        .transpose()?
        .flatten()
    else {
        return Ok(());
    };
    let settings = store.load();
    let Some(role) = crate::agents::find(registry, &settings.settings.agents, &member.agent) else {
        return Ok(());
    };
    if role.fallbacks()?.is_empty() && attempts::read(home, token)?.is_none() {
        return Ok(());
    }
    let Some(state) = crate::run::state(home, &member.lead)? else {
        return Ok(());
    };
    if run.project != state.run.folder
        && (crate::git::common_dir(&run.project).is_none()
            || crate::git::common_dir(&run.project) != crate::git::common_dir(&state.run.folder)
            || crate::git::prefix(&run.project).ok() != crate::git::prefix(&state.run.folder).ok())
    {
        return Ok(());
    }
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
    let named = login_account(
        registry,
        home,
        &run.agent,
        run.config_dir.as_deref(),
        &settings.settings.accounts,
    );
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
            limited_at: None,
            reported_signature: None,
            reason: None,
        },
    )
}

fn dispatched(home: &std::path::Path, token: &str, claim: bool) -> bool {
    static DISPATCHED: OnceLock<Mutex<HashSet<(std::path::PathBuf, String)>>> = OnceLock::new();
    let mut dispatched = DISPATCHED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let key = (home.to_path_buf(), token.to_string());
    if claim {
        dispatched.insert(key)
    } else {
        dispatched.contains(&key)
    }
}

impl Core {
    pub(super) fn review_register(&self, run: &Run) -> Result<(), String> {
        let registry = self.registry.snapshot();
        let Some(home) = self.home.as_deref() else {
            return Ok(());
        };
        if run.session.is_some() {
            return Ok(());
        }
        register(&registry, self.settings()?, home, run)
    }

    pub(super) fn review_start_context(&self, run: &mut Run) -> Result<(), String> {
        let (Some(home), Some(token)) = (self.home.as_deref(), run.token.as_deref()) else {
            return Ok(());
        };
        let Some(attempt) = attempts::read(home, token)? else {
            return Ok(());
        };
        if run.session.is_some() || attempt.choice == 0 {
            return Ok(());
        }
        let launch = attempt
            .launch
            .as_ref()
            .ok_or("The attempt has no saved start context.")?;
        let stored = self.settings()?.load();
        let mut dirs = match attempt.signature.account.as_deref() {
            Some("Default") => crate::account::Dirs::default(),
            Some(name) => stored
                .settings
                .accounts
                .list
                .get(name)
                .map(|a| a.directories.clone())
                .unwrap_or_else(|| launch.account.clone()),
            None => launch.account.clone(),
        };
        if let Some(dir) = &attempt.signature.directory {
            dirs.0.insert(run.agent.clone(), dir.clone());
        } else {
            dirs.0.remove(&run.agent);
        }
        let effort = if attempt.choice == 0 {
            launch.primary.as_ref().and_then(|s| s.effort.clone())
        } else {
            launch
                .choices
                .get(attempt.choice - 1)
                .and_then(|c| c.effort.clone())
        };
        if effort.is_some() {
            run.effort = effort;
        }
        run.config_dir = attempt.signature.directory.clone();
        run.account = Some(dirs);
        Ok(())
    }

    pub(super) fn review_start_check(&self, run: &Run) -> Result<(), String> {
        let registry = self.registry.snapshot();
        let (Some(home), Some(token)) = (self.home.as_deref(), run.token.as_deref()) else {
            return Ok(());
        };
        let Some(a) = attempts::read(home, token)? else {
            return Ok(());
        };
        if run.session.is_some() || a.choice == 0 {
            return Ok(());
        }
        let launch = a
            .launch
            .as_ref()
            .ok_or("The attempt has no saved start context.")?;
        let cap = launch
            .mode
            .as_deref()
            .and_then(|mode| registry.adapter_for(&launch.harness)?.describe().mode(mode))
            .map(|mode| mode.standing)
            .unwrap_or(0);
        let standing = run
            .mode
            .as_deref()
            .and_then(|mode| registry.adapter_for(&run.agent)?.describe().mode(mode))
            .map(|mode| mode.standing);
        let live_ids: Vec<String> = self
            .runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, r)| r.token.as_deref() == Some(token))
            .map(|(id, _)| id.clone())
            .collect();
        if live_ids.iter().any(|id| self.integrated.running(id)) {
            return Err("This review attempt is already running.".into());
        }
        let requested = if a.choice == 0 {
            launch.primary.as_ref().map(|s| s.model.as_str())
        } else {
            launch.choices.get(a.choice - 1).map(|c| c.model.as_str())
        };
        if a.state != "active" && !(a.state == "completed" && run.session.is_some())
            || !run.reads_only
            || run.harness_agent.is_some()
            || run.project != launch.project
            || run.agent != a.signature.harness
            || (run.model.as_deref().unwrap_or_default() != a.signature.model
                && run.model.as_deref() != requested)
            || !same_login(
                &registry,
                home,
                &run.agent,
                run.config_dir.as_deref(),
                a.signature.directory.as_deref(),
            )
            || run.cwd.as_deref().unwrap_or(&run.project) != a.worktree
            || standing.is_none_or(|s| s > cap)
        {
            return Err(
                "The start would change this review's saved identity, scope or permissions.".into(),
            );
        }
        Ok(())
    }

    pub(super) fn review_tap(&self, sink: Arc<dyn Sink>, run: &Run) -> Arc<dyn Sink> {
        let registry = self.registry.snapshot();
        match (self.home.as_ref(), run.token.as_deref()) {
            (Some(home), Some(token)) => Arc::new(Tap {
                sink,
                home: home.clone(),
                token: token.into(),
                register: self.settings.clone().map(|settings| {
                    let registry = (*registry).clone();
                    let home = home.clone();
                    let running = Mutex::new(run.clone());
                    Arc::new(move |event: &Value| {
                        let mut run = running.lock().unwrap_or_else(|e| e.into_inner());
                        match event["type"].as_str() {
                            Some("ready" | "configured") => {
                                if let Some(model) = event["model"].as_str() {
                                    run.model = Some(model.into());
                                }
                                if let Some(effort) = event["effort"].as_str() {
                                    run.effort = Some(effort.into());
                                }
                            }
                            Some("turnStarted") => {
                                let _ = register(&registry, &settings, &home, &run);
                            }
                            _ => {}
                        }
                    }) as Arc<dyn Fn(&Value) + Send + Sync>
                }),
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
                            && !dispatched(home, &attempt.token, false)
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
        self.review_advance(token, false)
    }
    pub fn review_retry(&self, token: &str) -> Result<Option<Attempt>, String> {
        self.review_advance(token, true)
    }
    fn review_advance(&self, token: &str, explicit: bool) -> Result<Option<Attempt>, String> {
        let registry = self.registry.snapshot();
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
        let Some(_role) = crate::agents::find(&registry, &stored.settings.agents, &old.role) else {
            return Ok(None);
        };
        crate::run::refresh(&registry, home, &old.lead)?;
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
            if !explicit && !dispatched(home, token, true) {
                return Ok(None);
            }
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
                .is_some_and(|a| {
                    a.resets_at.map_or(!explicit, |at| {
                        at > seconds()
                            || !explicit && a.limited_at.is_some_and(|limited| at <= limited)
                    })
                })
            {
                continue;
            }
            let Some(harness) = registry.adapter_for(&choice.harness) else {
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
            if all.iter().any(|attempt| {
                attempt.review == old.review
                    && attempt.signature.harness == choice.harness
                    && attempt.signature.model == choice.model
                    && same_login(
                        &registry,
                        home,
                        &choice.harness,
                        dir.as_deref(),
                        attempt.signature.directory.as_deref(),
                    )
                    && attempt.resets_at.map_or(!explicit, |at| {
                        at > seconds()
                            || !explicit && attempt.limited_at.is_some_and(|limited| at <= limited)
                    })
            }) {
                continue;
            }
            let account = choice.account.or_else(|| {
                login_account(
                    &registry,
                    home,
                    &choice.harness,
                    dir.as_deref(),
                    &stored.settings.accounts,
                )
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
            dispatched(home, &next.token, true);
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

type Registration = Arc<dyn Fn(&Value) + Send + Sync>;

struct Tap {
    sink: Arc<dyn Sink>,
    home: std::path::PathBuf,
    token: String,
    limit: Mutex<Option<Option<u64>>>,
    register: Option<Registration>,
}
impl Sink for Tap {
    fn emit(&self, event: &str, mut payload: Value) {
        let body = payload.get("event").unwrap_or(&payload);
        if event == crate::integrated::INTEGRATED_EVENT
            && body["type"] == "limitReached"
            && attempts::read(&self.home, &self.token)
                .ok()
                .flatten()
                .is_some_and(|a| {
                    a.state == "active" && a.launch.is_some_and(|l| !l.choices.is_empty())
                })
        {
            let body = if payload.get("event").is_some() {
                &mut payload["event"]
            } else {
                &mut payload
            };
            body["reviewTakeover"] = json!(true);
        }
        self.sink.emit(event, payload.clone());
        if event == crate::integrated::INTEGRATED_EVENT {
            if payload.get("event").unwrap_or(&payload)["type"] == "turnStarted" {
                let _ = attempts::taken_up(&self.home, &self.token);
            }
            if let Some(register) = &self.register {
                register(payload.get("event").unwrap_or(&payload));
            }
        }
        if event != crate::integrated::INTEGRATED_EVENT {
            return;
        }
        let body = payload.get("event").unwrap_or(&payload);
        match body["type"].as_str() {
            Some("ready" | "configured") => {
                let _ = attempts::reported(&self.home, &self.token, |a| {
                    if let Some(model) = body["model"].as_str() {
                        a.signature.model = model.into();
                    }
                    if let Some(effort) = body["effort"].as_str() {
                        a.signature.effort = Some(effort.into());
                    }
                    if let (Some(mode), Some(launch)) = (body["mode"].as_str(), a.launch.as_mut()) {
                        launch.mode = Some(mode.into());
                        launch.harness = a.signature.harness.clone();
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
        let mut a = Attempt {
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
            limited_at: None,
            reported_signature: None,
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
        a.choice = 1;
        a.launch.as_mut().unwrap().choices = vec![crate::agents::Fallback {
            harness: "claude-code".into(),
            model: "opus".into(),
            effort: Some("high".into()),
            account: None,
            later: Default::default(),
        }];
        attempts::begin(&home, &a).unwrap();
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
        assert!(core.starts_reading_only(Some(false), Some(&a.token)));
        let mut start = Run {
            agent: a.signature.harness.clone(),
            project: dir.to_path_buf(),
            cwd: Some(dir.to_path_buf()),
            token: Some(a.token.clone()),
            model: Some(a.signature.model.clone()),
            mode: Some("plan".into()),
            reads_only: true,
            config_dir: Some("/different/login".into()),
            ..Run::default()
        };
        core.review_start_context(&mut start).unwrap();
        assert_eq!(
            start.config_dir, None,
            "The GUI cannot substitute another login."
        );
        core.review_start_check(&start).unwrap();
        start.reads_only = false;
        assert!(core.review_start_check(&start).is_err());
        start.reads_only = true;
        start.mode = Some("bypassPermissions".into());
        assert!(core.review_start_check(&start).is_err());
        start.mode = Some("plan".into());
        start.cwd = Some(dir.join("other"));
        assert!(core.review_start_check(&start).is_err());

        attempts::notes(&home, &a.token, "Evidence checked; tests remain.").unwrap();
        let recorder = Arc::new(Recorder::default());
        let registered = Arc::new(Mutex::new(Vec::new()));
        let registered_events = registered.clone();
        let forwarded = recorder.clone();
        let tap = Tap {
            sink: recorder.clone(),
            home: home.to_path_buf(),
            token: a.token.clone(),
            limit: Mutex::new(None),
            register: Some(Arc::new(move |event| {
                assert!(
                    forwarded
                        .events
                        .lock()
                        .unwrap()
                        .iter()
                        .any(
                            |(name, payload)| name == crate::integrated::INTEGRATED_EVENT
                                && payload.get("event").unwrap_or(payload) == event
                        ),
                    "The window receives the event before registration reads git."
                );
                registered_events.lock().unwrap().push(event.clone());
            })),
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
            json!({"id":"review-session","seq":1,"event":{"type":"configured","model":"sonnet","effort":"medium"}}),
        );
        assert!(registered
            .lock()
            .unwrap()
            .iter()
            .any(|e| e["type"] == "configured"));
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
            .any(|(_, p)| p["type"] == "limitReached" && p["reviewTakeover"] == true));
        for state in ["limited", "held", "superseded", "completed"] {
            let conn = rusqlite::Connection::open(crate::run::folder(&home).join(crate::run::FILE))
                .unwrap();
            conn.execute("UPDATE review_attempts SET state=?1,data=json_set(data,'$.state',?1) WHERE token=?2", rusqlite::params![state,a.token]).unwrap();
            let mut start = start.clone();
            start.session = Some("conversation".into());
            start.model = Some("another-model".into());
            start.config_dir = Some("/user-chosen/login".into());
            core.review_start_context(&mut start).unwrap();
            assert_eq!(start.config_dir.as_deref(), Some("/user-chosen/login"));
            core.review_start_check(&start).unwrap();
            assert!(core.starts_reading_only(Some(false), Some(&a.token)));
        }

        assert!(recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|(name, _)| name == crate::show::CONDUCT_REQUEST));
    }
    #[test]
    fn reset_wait_uses_wall_time_after_the_machine_sleeps() {
        let clock = std::cell::Cell::new(100);
        let waits = std::cell::RefCell::new(Vec::new());
        wait_until(
            1000,
            || clock.get(),
            |duration| {
                waits.borrow_mut().push(duration);
                clock.set(1200);
            },
        );
        assert_eq!(*waits.borrow(), [Duration::from_secs(20)]);
    }

    #[test]
    fn a_saved_reset_wakes_once_at_its_deadline_without_polling() {
        let home = crate::scratch::Scratch::new("review-reset-wake");
        let attempt:Attempt=serde_json::from_value(json!({"token":"review-reset","lead":"lead","review":"scope","role":"Reviewer","scope":{"gate":1,"on":"change","plan":null,"folder":home.path(),"round":1},"worktree":home.path(),"brief":"Read.","findings":"Evidence.","signature":{"harness":"codex","model":"review-model","effort":"high","account":null,"directory":null},"choice":1,"state":"limited","resetsAt":120,"reason":"At usage limit","launch":{"project":home.path(),"harness":"codex","mode":null,"account":{},"instructions":"Read only."}})).unwrap();
        let restored: Attempt =
            serde_json::from_slice(&serde_json::to_vec(&attempt).unwrap()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let (asked, waiting) = std::sync::mpsc::channel();
        let (release, advance) = std::sync::mpsc::channel();
        assert!(schedule_with(
            recorder.clone(),
            attempt,
            120,
            100,
            move |delay| {
                asked.send(delay).unwrap();
                advance.recv().unwrap();
            }
        ));
        assert_eq!(waiting.recv().unwrap(), Duration::from_secs(20));
        assert!(recorder.events.lock().unwrap().is_empty());
        assert!(!schedule_with(recorder.clone(), restored, 120, 100, |_| {}));
        release.send(()).unwrap();
        crate::events::testing::Waits::default().until(
            || {
                recorder
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(name, _)| name == crate::show::CONDUCT_REQUEST)
                    .map(|(_, value)| value.clone())
                    .collect()
            },
            |_| true,
        );
        assert_eq!(recorder.events.lock().unwrap().len(), 1);
    }
}

#[cfg(test)]
mod selection_tests {
    use super::*;
    use crate::adapter::{Description, Harness, LaunchCtx, Surface};
    use crate::events::testing::Recorder;
    use crate::run::tests::started;
    use crate::team::QUICK_FIX;
    use std::path::PathBuf;

    struct Available(Description);
    impl Harness for Available {
        fn describe(&self) -> &Description {
            &self.0
        }
        fn detect(&self, _: &std::collections::HashMap<String, String>) -> Option<PathBuf> {
            Some("review-fixture".into())
        }
        fn signed_in(&self, _: &crate::adapter::AccountCtx<'_>) -> Option<bool> {
            Some(true)
        }
        fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
            Err("Not launched by this test.".into())
        }
        fn resume(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
            Err("Not launched by this test.".into())
        }
        fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
            crate::adapter::test_registry()
                .adapter_for("claude-code")?
                .integrated()
        }
    }

    #[cfg(unix)]
    #[test]
    fn review_identity_compares_login_folders_without_rewriting_launch_spelling() {
        let home = crate::scratch::Scratch::new("review-login-alias");
        let folder = home.join("login");
        let alias = home.join("alias");
        std::fs::create_dir_all(&folder).unwrap();
        std::os::unix::fs::symlink(&folder, &alias).unwrap();
        let registry = crate::adapter::Registry::default();
        assert!(same_login(
            &registry,
            &home,
            "claude-code",
            folder.to_str(),
            alias.to_str()
        ));
        assert!(!same_login(
            &registry,
            &home,
            "claude-code",
            folder.to_str(),
            home.join("other").to_str()
        ));
    }

    #[test]
    fn same_model_on_named_accounts_runs_in_order_and_exhaustion_stays_pending() {
        for explicit_default in [false, true] {
            let (home, dir) = started(
                "review-selection",
                QUICK_FIX,
                &[("review-a", "Reviewer", true)],
            );
            let mut registry = crate::adapter::Registry::default();
            let mut description = registry
                .adapter_for("claude-code")
                .unwrap()
                .describe()
                .clone();
            description.id = "review-fixture".into();
            registry.register(Arc::new(Available(description))).unwrap();
            let mut choices = vec![
                crate::agents::Fallback {
                    harness: "review-fixture".into(),
                    model: "review-model".into(),
                    effort: Some("high".into()),
                    account: Some("First".into()),
                    later: Default::default(),
                },
                crate::agents::Fallback {
                    harness: "review-fixture".into(),
                    model: "review-model".into(),
                    effort: Some("low".into()),
                    account: Some("Second".into()),
                    later: Default::default(),
                },
            ];
            choices.push(crate::agents::Fallback {
                harness: "review-fixture".into(),
                model: "review-model".into(),
                effort: None,
                account: Some("First alias".into()),
                later: Default::default(),
            });
            choices.push(crate::agents::Fallback {
                harness: "review-fixture".into(),
                model: "review-model".into(),
                effort: None,
                account: explicit_default.then(|| "Own".into()),
                later: Default::default(),
            });
            let file = crate::settings::settings_path(&home);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file,serde_json::to_string(&json!({"agents":[{"shipped":"Reviewer","title":"Reviewer","description":"Read it.","readsOnly":true,"fallbacks":choices}],"teams":[{"name":"Quick fix","build":"Developer","members":[{"agent":"Developer"},{"agent":"Reviewer","models":[{"harness":"review-fixture","model":"review-model"}]}],"gates":[{"who":"Reviewer","when":"change"}]}],"accounts":{"list":{"First":{"directories":{"review-fixture":"~/.review-first"}},"Second":{"directories":{"review-fixture":"~/.review-second"}},"First alias":{"directories":{"review-fixture":"~/.review-first"}},"Own":{"directories":{"claude-code":"~/.own-claude"},"own":["review-fixture"]}}}})).unwrap()).unwrap();
            let state = crate::run::state(&home, "lead").unwrap().unwrap();
            let scope = Scope {
                gate: state.gates[0].gate.id,
                on: state.places[0].change.clone().unwrap(),
                plan: None,
                folder: state.places[0].folder.clone(),
                round: 1,
            };
            let primary = Signature {
                harness: "claude-code".into(),
                model: "opus".into(),
                effort: Some("high".into()),
                account: None,
                directory: None,
            };
            let first = Attempt {
                token: "review-a".into(),
                lead: "lead".into(),
                review: "review".into(),
                role: "Reviewer".into(),
                scope,
                worktree: dir.to_path_buf(),
                brief: "Read it.".into(),
                findings: "Evidence.".into(),
                signature: primary.clone(),
                choice: 0,
                state: "active".into(),
                resets_at: None,
                limited_at: None,
                reported_signature: None,
                reason: None,
                launch: Some(Launch {
                    primary: Some(primary),
                    choices,
                    ask_every_start: false,
                    harness: "claude-code".into(),
                    project: dir.to_path_buf(),
                    mode: Some("default".into()),
                    account: Default::default(),
                    instructions: "Read only.".into(),
                }),
            };
            attempts::begin(&home, &first).unwrap();
            attempts::limited(&home, &first.token, Some(seconds().saturating_sub(1))).unwrap();
            let sink = Arc::new(Recorder::default());
            let core =
                Core::at_home_with_registry(sink.clone(), Some(home.to_path_buf()), registry);
            let loaded = core.settings().unwrap().load();
            assert!(!loaded.unreadable, "settings unreadable");
            assert_eq!(
                loaded.settings.agents[0].fallbacks().unwrap().len(),
                4,
                "{:?}",
                loaded.settings.unread_entries
            );
            assert!(crate::run::state(&home, "lead").unwrap().unwrap().gates[0]
                .standing
                .open());
            let current = crate::run::state(&home, "lead").unwrap().unwrap();
            assert!(
                current.places.iter().any(|p| p.folder == first.scope.folder
                    && p.change.as_deref() == Ok(first.scope.on.as_str())),
                "scope differs: {:?} {:?}",
                first.scope,
                current.places
            );
            assert!(!current.gates[0].at_limit);
            assert!(
                current
                    .run
                    .team
                    .members
                    .iter()
                    .any(|m| m.agent == "Reviewer" && m.models.is_empty()),
                "{:?}",
                current.run.team.members
            );
            assert!(
                loaded.settings.accounts.list.contains_key("First"),
                "{:?}",
                loaded.settings.unread_entries
            );
            assert!(
                loaded.settings.accounts.list["First"]
                    .directories
                    .0
                    .contains_key("review-fixture"),
                "{:?}",
                loaded.settings.accounts.list
            );
            assert!(core
                .registry()
                .adapter_for("review-fixture")
                .unwrap()
                .integrated()
                .is_some());
            let next = core.review_next(&first.token).unwrap().unwrap();
            assert_eq!(next.signature.account.as_deref(), Some("First"));
            assert_eq!(next.scope, first.scope);
            assert_eq!(next.findings, first.findings);
            attempts::limited(&home, &next.token, None).unwrap();
            let last = core.review_next(&next.token).unwrap().unwrap();
            assert_eq!(last.signature.account.as_deref(), Some("Second"));
            assert_eq!(last.signature.effort.as_deref(), Some("low"));
            attempts::limited(&home, &last.token, None).unwrap();
            let inherited = core.review_next(&last.token).unwrap().unwrap();
            assert_eq!(
                inherited.signature.account.as_deref(),
                explicit_default.then_some("Own"),
                "An own choice is Default; an unnamed choice follows the original inheritance."
            );
            assert_eq!(inherited.signature.directory, None);
            attempts::limited(&home, &inherited.token, None).unwrap();
            assert!(core.review_next(&inherited.token).unwrap().is_none());
            assert_eq!(
                attempts::read(&home, &inherited.token)
                    .unwrap()
                    .unwrap()
                    .state,
                "limited"
            );
            assert!(
                !sink
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(name, _)| name == crate::show::CONDUCT_REQUEST),
                "unknown resets schedule no poll"
            );
            let retry = core.review_retry(&inherited.token).unwrap().unwrap();
            assert_eq!(retry.signature.account.as_deref(), Some("First"));
            assert_eq!(retry.scope.round, 1);
        }
    }
}
