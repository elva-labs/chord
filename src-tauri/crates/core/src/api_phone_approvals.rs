//! A paired phone reads a projection of a held team's run. The decision
//! names the work without sending checkout paths to the phone.
use super::Core;
use crate::caller;
use crate::run::{self, GateState, State};
use crate::sessions_held::{
    ApprovalSummary, HeldRow, TeamHandOver, TeamRun, WaitingApproval, Waits,
};
use crate::team::When;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const CHANGED: &str = "That approval or the work has changed. Read the run again.";
const UNAVAILABLE: &str = "This team's run is no longer available.";
const REFUSED: &str = "Only a paired phone can answer here.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read {
    token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Answer {
    token: String,
    gate: i64,
    seen: String,
    reason: Option<String>,
}

fn digest(value: impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(&value).map_err(|_| UNAVAILABLE)?;
    Ok(crate::history_part::hex(Sha256::digest(bytes)))
}

fn seen(state: &State, gate: &GateState) -> Result<String, String> {
    digest((
        state.round_id(gate),
        state.seen(),
        state.plan.as_ref().map(|p| p.version),
        gate,
    ))
}

fn cut(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn hand_over(state: &State) -> Option<TeamHandOver> {
    state.handed_over.as_ref().map(|h| TeamHandOver {
        line: cut(&h.line, run::HAND_OVER_MOST),
        at: h.at,
    })
}

fn detail(state: &State) -> Result<Value, String> {
    let mut gates = Vec::new();
    for g in &state.gates {
        let v = g.verdict.as_ref().map(|v| {
            json!({
                "token":v.token, "approved":v.approved, "at":v.at,
                "findings":cut(&v.findings, run::FINDINGS_MOST),
                "followUps":cut(&v.follow_ups, run::FINDINGS_MOST),
            })
        });
        let folders: Vec<_> = g
            .folders
            .iter()
            .map(|f| {
                json!({
                    "name": f.folder.file_name().map(|n| n.to_string_lossy()),
                    "standing":f.standing, "asks":f.asks, "allowed":f.allowed, "atLimit":f.at_limit
                })
            })
            .collect();
        gates.push(json!({
            "id":g.gate.id, "who":g.gate.who, "when":g.gate.when, "rounds":g.gate.rounds,
            "standing":g.standing, "asks":g.asks, "atLimit":g.at_limit, "allowed":g.allowed,
            "allowedAt":g.allowed_at, "verdict":v, "folders":folders,
            "kept":g.kept.as_ref().map(|k| json!({"reason":cut(&k.reason,run::REASON_MOST),"at":k.at})),
            "waiver":g.waiver.as_ref().map(|w| json!({"reason":cut(&w.reason,run::REASON_MOST),"at":w.at,"by":w.by.as_ref().map(run::DecisionBy::public)})),
            "seen":seen(state,g)?,
        }));
    }
    let members: Vec<_> = state
        .members
        .iter()
        .map(|m| json!({"token":m.token,"agent":m.agent}))
        .collect();
    Ok(json!({
        "lead":state.run.lead, "team":state.run.team.name, "planner":state.run.team.plan,
        "builder":state.run.team.build, "members":members, "reasonMost":run::REASON_MOST,
        "plan":state.plan.as_ref().map(|p| json!({"version":p.version,"text":cut(&p.text,run::PLAN_MOST),"at":p.at})),
        "gates":gates, "handedOver":hand_over(state),
    }))
}

struct Summary {
    read: Instant,
    merged: bool,
    started: bool,
    agents: HashMap<String, String>,
    line: Option<String>,
    data: TeamRun,
}

impl Summary {
    fn new(state: &State) -> Result<Self, String> {
        let waiting: Vec<_> = state
            .gates
            .iter()
            .filter(|g| g.at_limit && g.standing.open())
            .map(|g| WaitingApproval {
                id: g.gate.id,
                who: g.gate.who.clone(),
                when: g.gate.when,
                asks: g.asks,
                rounds: g.gate.rounds,
                allowed: g.allowed,
            })
            .collect();
        let line = state.approval_wait();
        let when = waiting.first().map(|g| g.when).unwrap_or_else(|| {
            if state
                .gates
                .iter()
                .any(|g| g.gate.when == When::Plan && g.standing.open())
            {
                When::Plan
            } else {
                When::Change
            }
        });
        let gates: Vec<_> = state
            .gates
            .iter()
            .filter(|g| g.gate.when == when && g.standing != run::Standing::NotNeeded)
            .collect();
        let passed = gates.iter().filter(|g| !g.standing.open()).count();
        let round = gates
            .iter()
            .filter(|g| g.standing.open())
            .map(|g| g.asks.saturating_add(u32::from(!g.at_limit)))
            .max();
        let agents: HashMap<_, _> = state
            .members
            .iter()
            .map(|m| (m.token.clone(), m.agent.clone()))
            .collect();
        let team = &state.run.team;
        let has_change = state.places.iter().any(|place| {
            place.merged || place.changed.as_ref().is_ok_and(|paths| !paths.is_empty())
        });
        let merged = has_change
            && state.places.iter().all(|place| {
                place.merged
                    || (place.change.is_ok() && place.changed.as_ref().is_ok_and(Vec::is_empty))
            });
        let started = state.plan.is_some()
            || has_change
            || team
                .build
                .as_ref()
                .is_some_and(|b| agents.values().any(|a| a == b))
            || state.gates.iter().any(|g| g.verdict.is_some());
        let revision = digest((
            &state.approval_epoch,
            &team.name,
            &team.plan,
            &team.build,
            has_change,
            merged,
            state.seen(),
            &state.plan,
            &state.gates,
            &state.handed_over,
            state
                .members
                .iter()
                .map(|m| (&m.token, &m.agent))
                .collect::<Vec<_>>(),
        ))?;
        Ok(Self {
            read: Instant::now(),
            merged,
            started,
            agents,
            line,
            data: TeamRun {
                team: team.name.clone(),
                planner: team.plan.clone(),
                builder: team.build.clone(),
                has_plan: state.plan.is_some(),
                has_change,
                handed_over: hand_over(state),
                approvals: state
                    .gates
                    .iter()
                    .map(|g| ApprovalSummary {
                        id: g.gate.id,
                        who: g.gate.who.clone(),
                        when: g.gate.when,
                        standing: g.standing,
                    })
                    .collect(),
                lead: state.run.lead.clone(),
                when,
                passed,
                of: gates.len(),
                round,
                waiting,
                revision,
                at: crate::notes::now(),
                agent: None,
                step: None,
                words: None,
            },
        })
    }
    /// Use the same order as the window's stepOf when the lead is out
    /// of view. Activity comes from the current list, not the last scan.
    fn step(&self, running: &HashSet<&str>) -> Option<&'static str> {
        let data = &self.data;
        let active = |agent: &str| {
            self.agents
                .iter()
                .any(|(token, name)| name == agent && running.contains(token.as_str()))
        };
        let lead = running.contains(data.lead.as_str());
        let plan = data
            .approvals
            .iter()
            .any(|g| g.when == When::Plan && g.standing.open());
        let change = data
            .approvals
            .iter()
            .any(|g| g.when == When::Change && g.standing.open());
        if self.merged && !plan && !change {
            return Some("done");
        }
        let building = data.builder.as_deref().is_some_and(active);
        if !building && data.handed_over.is_some() {
            return Some("done");
        }
        if !lead
            && !self
                .agents
                .keys()
                .any(|token| running.contains(token.as_str()))
        {
            return None;
        }
        if !self.started || (plan && !data.has_plan) {
            return Some("plan");
        }
        if plan {
            return Some("planGates");
        }
        if building || !data.has_change {
            return Some("build");
        }
        if data
            .approvals
            .iter()
            .any(|g| g.when == When::Change && g.standing.open() && active(&g.who))
        {
            return Some("changeGates");
        }
        let applicable = data
            .approvals
            .iter()
            .any(|g| g.when == When::Change && g.standing != run::Standing::NotNeeded);
        if data.builder.is_none() && lead && (change || !applicable) {
            Some("build")
        } else if change {
            Some("changeGates")
        } else {
            Some("handOver")
        }
    }
}

/// A move makes the last good reading due, but keeps it visible.
/// Only this lead's moves and accepted readings advance its cutoff.
#[derive(Default)]
struct Lead {
    since: u64,
    due: bool,
    summary: Option<Summary>,
}

impl Lead {
    fn replace(&mut self, began: u64, mut next: Summary) -> bool {
        if began < self.since {
            return false;
        }
        let same = self
            .summary
            .as_ref()
            .filter(|old| old.data.revision == next.data.revision);
        if let Some(old) = same {
            next.data.at = old.data.at;
        }
        let changed = same.is_none();
        self.since = began;
        self.due = false;
        self.summary = Some(next);
        changed
    }
}

#[derive(Default)]
pub(super) struct Summaries {
    leads: HashMap<String, Lead>,
    teams: HashMap<String, String>,
    order: u64,
    inventory: u64,
    stamp: Option<std::time::SystemTime>,
}

impl Summaries {
    /// Order starts and moves even when the clock cannot distinguish them.
    pub(super) fn begin(&mut self) -> u64 {
        self.order += 1;
        self.order
    }

    pub(super) fn forget(&mut self, lead: &str) {
        let since = self.begin();
        if let Some(entry) = self.leads.get_mut(lead) {
            entry.since = since;
            entry.due = true;
        }
    }
}

impl Core {
    #[cfg(unix)]
    pub(crate) fn teams_held(&self) -> bool {
        !self.team_summaries.lock().unwrap().leads.is_empty()
    }

    /// The window can read through a member, so the lead is known only
    /// after the reading. Compare its start with that lead's last move.
    pub(super) fn remember_team(&self, began: u64, state: &State) {
        if !self.sessions_held.window_tells() {
            return;
        }
        let Ok(next) = Summary::new(state) else {
            return;
        };
        let mut cache = self.team_summaries.lock().unwrap();
        if let Some(entry) = cache.leads.get_mut(&state.run.lead) {
            if !entry.replace(began, next) {
                return;
            }
        }
        drop(cache);
        self.tell_sessions_held();
    }

    pub(super) fn refresh_teams(&self) {
        self.refresh_with(run::state_at_once);
    }

    /// Reading a run hashes its working trees. Do that before taking
    /// the send lock and without holding the summary cache.
    fn refresh_with(
        &self,
        mut read: impl FnMut(&std::path::Path, &str) -> Result<Option<State>, String>,
    ) {
        let Some(home) = self.home() else { return };
        let inventory = self.team_summaries.lock().unwrap().begin();
        let Ok(store) = run::Runs::existing(home) else {
            return;
        };
        let mut teams = match store {
            Some(runs) => match runs.active_teams() {
                Ok(teams) => teams,
                Err(_) => return,
            },
            None => HashMap::new(),
        };
        if !teams.is_empty() {
            if self.switched_on(|s| s.agents_on) {
                let rows = self.held_rows();
                let held: HashSet<_> = rows.iter().map(|r| &r.token).collect();
                teams.retain(|token, _| held.contains(token));
            } else {
                teams.clear();
            }
        }
        let stamp = run::folder(home)
            .join(run::FILE)
            .metadata()
            .and_then(|m| m.modified())
            .ok();
        let mut cache = self.team_summaries.lock().unwrap();
        if inventory > cache.inventory {
            let leads: HashSet<_> = teams.values().cloned().collect();
            cache.leads.retain(|lead, _| leads.contains(lead));
            for lead in leads {
                let changed = cache.stamp != stamp;
                let entry = cache.leads.entry(lead).or_insert_with(|| Lead {
                    since: inventory,
                    ..Default::default()
                });
                entry.due |= changed;
            }
            cache.inventory = inventory;
            cache.stamp = stamp;
            cache.teams = teams;
        }
        let interval = Duration::from_millis(crate::sessions_held::CHECK_EVERY_MS);
        let due: Vec<_> = cache
            .leads
            .iter()
            .filter(|(_, entry)| {
                entry.due
                    || entry
                        .summary
                        .as_ref()
                        .is_none_or(|s| s.read.elapsed() >= interval)
            })
            .map(|(lead, _)| lead.clone())
            .collect();
        drop(cache);
        for lead in due {
            loop {
                let began = self.team_summaries.lock().unwrap().begin();
                let next = read(home, &lead)
                    .and_then(|state| state.as_ref().map(Summary::new).transpose());
                let mut cache = self.team_summaries.lock().unwrap();
                let Some(entry) = cache.leads.get_mut(&lead) else {
                    break;
                };
                if began < entry.since {
                    if entry.due {
                        continue;
                    }
                    break;
                }
                match next {
                    Ok(Some(summary)) => {
                        entry.replace(began, summary);
                    }
                    Ok(None) => {
                        entry.since = began;
                        entry.summary = None;
                        entry.due = false;
                    }
                    Err(_) => entry.due = true,
                }
                break;
            }
        }
    }

    pub(super) fn team_rows(&self, rows: &mut [HeldRow]) {
        let window = self.sessions_held.window_tells();
        let cache = self.team_summaries.lock().unwrap();
        if cache.leads.is_empty() {
            return;
        }
        let mut steps = HashMap::new();
        if window {
            let running = rows
                .iter()
                .filter(|row| row.running == Some(true))
                .map(|row| row.token.as_str())
                .collect();
            for (lead, entry) in &cache.leads {
                if let Some(step) = entry.summary.as_ref().and_then(|s| s.step(&running)) {
                    steps.insert(lead, step);
                }
            }
        }
        for row in rows {
            let Some(lead) = cache.teams.get(&row.token) else {
                continue;
            };
            let Some(summary) = cache
                .leads
                .get(lead)
                .and_then(|entry| entry.summary.as_ref())
            else {
                continue;
            };
            let mut data = summary.data.clone();
            data.agent = summary.agents.get(&row.token).cloned();
            data.step = row
                .team_step
                .clone()
                .or_else(|| steps.get(lead).map(|step| (*step).to_owned()));
            data.words.clone_from(&row.team_words);
            row.team_run = Some(data);
            if row.token == *lead && row.waits.is_none() && row.conduct.is_empty() {
                if let Some(line) = &summary.line {
                    row.waits = Some(Waits::Permission);
                    row.waits_for = chord_link::wait_line::WaitLine::of(line);
                }
            }
        }
    }

    fn paired(&self) -> Result<(), String> {
        if caller::phone() && caller::device().is_some_and(|d| self.phone_allowed(&d)) {
            Ok(())
        } else {
            Err(REFUSED.into())
        }
    }

    fn phone_team(&self, token: &str) -> Result<String, String> {
        self.paired()?;
        if !self.switched_on(|s| s.agents_on) {
            return Err(UNAVAILABLE.into());
        }
        let rows = self.sessions_held();
        let listed = self.phone_rows(&rows);
        let row = listed
            .iter()
            .find(|r| r.token == token)
            .ok_or(UNAVAILABLE)?;
        let lead = row
            .team_run
            .as_ref()
            .map(|s| s.lead.as_str())
            .ok_or(UNAVAILABLE)?;
        if !listed.iter().any(|r| r.token == lead) {
            return Err(UNAVAILABLE.into());
        }
        Ok(lead.to_owned())
    }

    pub(crate) fn phone_approvals(&self, request: Read) -> Result<Value, String> {
        let lead = self.phone_team(&request.token)?;
        let state = run::state_of(self.home().ok_or(UNAVAILABLE)?, &request.token)
            .ok()
            .flatten()
            .filter(|s| s.run.lead == lead)
            .ok_or(UNAVAILABLE)?;
        self.paired()?;
        detail(&state)
    }

    pub(crate) fn phone_decide(&self, request: Answer, waive: bool) -> Result<Value, String> {
        let lead = self.phone_team(&request.token)?;
        let home = self.home().ok_or(UNAVAILABLE)?;
        if !waive && request.reason.is_some() {
            return Err("Only a waiver takes a reason.".into());
        }
        let reason = request.reason.as_deref().unwrap_or_default().trim();
        if waive && (reason.is_empty() || reason.chars().count() > run::REASON_MOST) {
            return Err(format!(
                "Give a reason of 1 to {} characters.",
                run::REASON_MOST
            ));
        }
        let (round, line) = run::decide(home, &lead, |runs, state| {
            let gate = state
                .gates
                .iter()
                .find(|g| g.gate.id == request.gate && g.at_limit && g.standing.open())
                .ok_or(CHANGED)?;
            if runs.lead_of(&request.token)?.as_deref() != Some(&lead)
                || request.seen != seen(state, gate)?
            {
                return Err(CHANGED.into());
            }
            self.paired()?;
            if !self.switched_on(|s| s.agents_on) {
                return Err(UNAVAILABLE.into());
            }
            if waive {
                run::waive_in(runs, state, request.gate, reason, &state.seen())?;
            } else {
                run::allow_in(runs, state, request.gate, &state.seen())?;
            }
            self.paired()?;
            let when = match gate.gate.when {
                When::Plan => "plan",
                When::Change => "change",
            };
            Ok((
                state.round_id(gate),
                format!("I allowed {} another round on the {when}.", gate.gate.who),
            ))
        })
        .map_err(|error| match error.as_str() {
            REFUSED | CHANGED | UNAVAILABLE => error,
            _ => "This approval could not be recorded. Read the run again.".into(),
        })?;
        self.run_changed(&lead);
        let answered = self.finish_gate_question(&lead, request.gate, &round, waive);
        self.tell_sessions_held();
        if waive {
            return Ok(json!({"waived":true}));
        }
        let message = uuid::Uuid::new_v4().to_string();
        let told = answered
            || self
                .live_run(&lead)
                .or_else(|| {
                    self.sessions_held_resume(&lead)
                        .ok()
                        .map(|started| started.id)
                })
                .is_some_and(|id| self.integrated_send(&id, &message, &line, &[], &[]).is_ok());
        Ok(json!({"allowed":true,"told":told,"message":message,"text":line,"lead":lead}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::tests::{spend_rounds, started, write};
    use crate::{account_crypto::wire::Platform, caller::RelayDevice, scratch::Scratch, team};

    fn setup(label: &str) -> (Scratch, Scratch, Core) {
        let (home, dir) = started(label, team::QUICK_FIX, &[("rev", team::REVIEWER, true)]);
        let core = Core::in_home(crate::hub::Hub::new(Default::default()), home.to_path_buf());
        core.sessions_held_here(
            ["lead", "rev"]
                .into_iter()
                .map(|token| {
                    serde_json::from_value(json!({
                        "token":token,"project":dir.path(),"harness":"test"
                    }))
                    .unwrap()
                })
                .collect(),
        );
        (home, dir, core)
    }

    fn peer(n: u8) -> RelayDevice {
        RelayDevice {
            id: [n; 16].into(),
            platform: Some(if n == 1 {
                Platform::Ios
            } else {
                Platform::Android
            }),
        }
    }

    fn call(
        core: &Core,
        device: Option<RelayDevice>,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        caller::from_device(device, || {
            crate::protocol::dispatch(core, method, params, |_| Box::new(|_| true))
        })
    }

    fn answer(core: &Core) -> Value {
        let view = call(
            core,
            Some(peer(1)),
            "phone_approvals",
            json!({"token":"rev"}),
        )
        .unwrap();
        json!({"token":"lead","gate":1,"seen":view["gates"][0]["seen"],"reason":"Checked it."})
    }

    /// The rows with the lead in the folder of the chats, or not held at all.
    #[test]
    fn a_team_whose_lead_the_phone_is_not_given_is_not_on_its_members() {
        let (home, dir, core) = setup("unseen-lead");
        let phone_rows = |tokens: &[(&str, &std::path::Path)]| {
            core.sessions_held_here(
                tokens
                    .iter()
                    .map(|(token, project)| {
                        serde_json::from_value(json!({
                            "token":token,"project":project,"harness":"test"
                        }))
                        .unwrap()
                    })
                    .collect(),
            );
            let list = json!({"phoneList":true});
            call(&core, Some(peer(1)), "sessions_held", list).unwrap()["rows"].clone()
        };
        let member = ("rev", dir.path());
        let rows = phone_rows(&[("lead", dir.path()), member]);
        assert_eq!(rows[1]["teamRun"]["lead"], "lead");
        let chats = crate::chats::path(&home);
        for held in [&[("lead", chats.as_path()), member][..], &[member][..]] {
            let rows = phone_rows(held);
            assert_eq!(rows.as_array().unwrap().len(), 1);
            assert_eq!(rows[0]["token"], "rev");
            assert!(rows[0].get("teamRun").is_none_or(Value::is_null), "{rows}");
        }
    }

    #[test]
    fn only_a_listed_phone_can_answer_a_held_team_at_its_limit() {
        let (home, dir, core) = setup("paired-approval");
        let hello = call(
            &core,
            None,
            "hello",
            json!({"protocol":[1,1],"phoneList":true}),
        )
        .unwrap();
        assert!(chord_link::protocol::can(&hello, "phoneApprovals"));
        for method in ["run_state", "run_waive", "run_allow_round", "run_end"] {
            assert!(!caller::may_call(Some(peer(1)), method));
        }
        let early = answer(&core);
        let waive = |device, params| call(&core, device, "phone_approvals_waive", params);
        assert!(waive(Some(peer(1)), early.clone()).is_err());
        spend_rounds(&home, "rev");
        let shown = answer(&core);
        assert!(waive(Some(peer(1)), early).is_err());
        for platform in [None, Some(Platform::Linux)] {
            assert!(waive(
                Some(RelayDevice {
                    platform,
                    ..peer(1)
                }),
                shown.clone()
            )
            .is_err());
        }
        assert!(waive(None, shown.clone()).is_err());
        for (field, wrong) in [
            ("token", json!("absent")),
            ("gate", json!(2)),
            ("reason", json!("   ")),
            ("reason", json!("x".repeat(run::REASON_MOST + 1))),
            ("device", json!("spoof")),
        ] {
            let mut bad = shown.clone();
            bad[field] = wrong;
            assert!(waive(Some(peer(1)), bad).is_err());
        }
        core.phone_removed(&peer(1).id.to_string());
        assert!(waive(Some(peer(1)), shown.clone()).is_err());
        let view = call(
            &core,
            Some(peer(2)),
            "phone_approvals",
            json!({"token":"lead"}),
        )
        .unwrap();
        assert_eq!(view["gates"][0]["verdict"]["findings"], "Fix it.");
        assert!(!view.to_string().contains("brief"));
        assert!(!view.to_string().contains(&json!(dir.path()).to_string()));
        let rows = call(
            &core,
            Some(peer(2)),
            "sessions_held",
            json!({"phoneList":true}),
        )
        .unwrap();
        assert_eq!(rows["rows"][0]["waitsFor"], "Reviewer waits for you");
        assert_eq!(
            rows["rows"][0]["teamRun"]["waiting"][0]["asks"],
            team::ROUNDS
        );
        assert_eq!(rows["rows"][1]["teamRun"]["agent"], "Reviewer");
        let summary = &rows["rows"][0]["teamRun"];
        assert_eq!(summary["team"], team::QUICK_FIX);
        assert_eq!(
            summary["approvals"],
            json!([{
                "id":1,"who":"Reviewer","when":"change","standing":"waiting"
            }])
        );
        assert!(rows["rows"][1]["waits"].is_null());
        waive(Some(peer(2)), shown.clone()).unwrap();
        assert!(waive(Some(peer(2)), shown).is_err());
        let after = call(
            &core,
            Some(peer(2)),
            "phone_approvals",
            json!({"token":"lead"}),
        )
        .unwrap();
        assert_eq!(
            after["gates"][0]["waiver"]["by"],
            json!({"user":true, "phone":true})
        );
        assert!(!after.to_string().contains(&peer(2).id.to_string()));
        let record = core
            .run_state("lead")
            .unwrap()
            .unwrap()
            .state
            .gates
            .remove(0)
            .waiver
            .unwrap();
        assert_eq!(record.reason, "Checked it.");
        let by = record.by.unwrap();
        assert!(by.user && by.phone);
        assert_eq!(by.device, Some(peer(2).id.to_string()));
        assert!(core.sessions_held()[0].waits.is_none());
    }

    #[test]
    fn the_work_round_and_life_of_the_run_must_still_match() {
        let (home, dir, core) = setup("late-approval");
        spend_rounds(&home, "rev");
        let shown = answer(&core);
        let waive = |params| call(&core, Some(peer(1)), "phone_approvals_waive", params);
        write(&dir, "more", "moved");
        assert!(waive(shown).is_err());
        let shown = answer(&core);
        assert!(core.run_end("lead").unwrap());
        assert!(waive(shown.clone()).is_err());
        run::test_begin(&home, "lead", &run::tests::team(team::QUICK_FIX), &dir).unwrap();
        assert!(waive(shown).is_err());
        let mut shown = answer(&core);
        shown.as_object_mut().unwrap().remove("reason");
        let allow = || {
            call(
                &core,
                Some(peer(2)),
                "phone_approvals_allow_round",
                shown.clone(),
            )
        };
        assert_eq!(
            allow().unwrap()["text"],
            "I allowed Reviewer another round on the change."
        );
        assert!(allow().is_err());
        write(&dir, "more", "next");
        let state = run::state(&home, "lead").unwrap().unwrap();
        let change = state.places[0].change.as_ref().unwrap();
        run::verdict(
            &home,
            "rev",
            run::Read::Change {
                folder: None,
                change,
            },
            false,
            "Again.",
            "",
            None,
        )
        .unwrap();
        assert!(allow().is_err());
        shown["reason"] = json!("Late.");
        assert!(waive(shown).is_err());
        waive(answer(&core)).unwrap();
    }

    fn open_questions(core: &Core) -> run::Seen {
        use crate::conduct_questions::Open;
        let view = core.run_state("lead").unwrap().unwrap();
        let round = &view.approvals[&1];
        for (request, id, shown) in [
            ("conduct-one", 1, round.as_str()),
            ("conduct-other", 2, round),
            ("conduct-old", 1, "old"),
        ] {
            core.questions.lock().unwrap().push(Open {
                question: serde_json::from_value(json!({
                    "request":request,"call":request,"session":"lead","from":"here","project":"here",
                    "prompt":"Please read again.","worktree":false,"kind":"gate","gate":id,
                    "who":"Reviewer","roundId":shown,"title":"Review","fact":"","line":"Review","choices":[]
                })).unwrap(),
                mark:request.into(),run:"run".into(),conductor:"window".into()
            });
        }
        let mut seen = view.state.seen();
        seen.approvals = Some(view.approvals);
        seen
    }

    #[test]
    fn the_grant_records_its_source_and_answers_the_card_without_a_second_message() {
        for phone in [true, false] {
            let (home, _dir, core) = setup("allow-by");
            spend_rounds(&home, "rev");
            let seen = open_questions(&core);
            if phone {
                let mut params = answer(&core);
                params.as_object_mut().unwrap().remove("reason");
                let reply =
                    call(&core, Some(peer(1)), "phone_approvals_allow_round", params).unwrap();
                // There is no live lead here to accept a separate message.
                assert_eq!(reply["told"], true);
            } else {
                let grants = core.run_allow_round("lead", 1, &seen).unwrap();
                assert!(grants[0].answered);
            }
            assert_eq!(
                core.claim_question("window", "conduct-one", Some("conduct-one"), false),
                json!({"phone":"allow"})
            );
            let grants = run::Runs::open(&home).unwrap().allowances("lead").unwrap();
            let by = grants[0].by.as_ref().unwrap();
            assert!(by.user);
            assert_eq!(by.phone, phone);
            assert_eq!(by.device, phone.then(|| peer(1).id.to_string()));
            assert_eq!(json!(grants[0])["by"], json!({"user":true,"phone":phone}));
            assert!(!grants[0].answered);
        }
    }

    #[test]
    fn the_sheet_closes_only_the_question_for_that_round() {
        let (home, _dir, core) = setup("approval-card");
        spend_rounds(&home, "rev");
        open_questions(&core);
        call(&core, Some(peer(1)), "phone_approvals_waive", answer(&core)).unwrap();
        let remaining: Vec<_> = core
            .questions
            .lock()
            .unwrap()
            .iter()
            .map(|q| q.question.request.clone())
            .collect();
        assert_eq!(remaining, ["conduct-other", "conduct-old"]);
        assert_eq!(
            core.claim_question("window", "conduct-one", Some("conduct-one"), false),
            json!({"phone":"deny"})
        );
    }

    #[test]
    fn two_approvals_wait_independently_and_count_a_waiver_as_settled() {
        let mut team = run::tests::team(team::SHIP_WITH_CHECKS);
        team.gates.retain(|g| g.when == When::Change);
        let (home, _dir) = run::tests::started_with(
            "two-approvals",
            &team,
            &[
                ("rev", team::REVIEWER, true),
                ("security", "Security reviewer", true),
            ],
        );
        let core = Core::in_home(crate::hub::Hub::new(Default::default()), home.to_path_buf());
        spend_rounds(&home, "rev");
        spend_rounds(&home, "security");
        core.sessions_held_here(vec![serde_json::from_value(
            json!({"token":"lead","project":"/work","harness":"test"}),
        )
        .unwrap()]);
        let row = || serde_json::to_value(core.sessions_held().remove(0)).unwrap();
        assert_eq!(row()["waitsFor"], "2 approvals wait for you");
        let view = call(
            &core,
            Some(peer(2)),
            "phone_approvals",
            json!({"token":"lead"}),
        )
        .unwrap();
        for (n, gate) in view["gates"].as_array().unwrap().iter().enumerate() {
            call(
                &core,
                Some(peer(2)),
                "phone_approvals_waive",
                json!({"token":"lead","gate":gate["id"],"seen":gate["seen"],"reason":"Reviewed."}),
            )
            .unwrap();
            let next = row();
            assert_eq!(next["teamRun"]["passed"], n + 1);
            assert_eq!(next["teamRun"]["waiting"].as_array().unwrap().len(), 1 - n);
        }
    }

    #[test]
    fn two_phones_and_a_window_record_one_waiver() {
        let (home, _dir, core) = setup("competing-approval");
        spend_rounds(&home, "rev");
        let shown = answer(&core);
        let view = core.run_state("lead").unwrap().unwrap();
        let mut seen = view.state.seen();
        seen.approvals = Some(view.approvals);
        let barrier = std::sync::Barrier::new(3);
        let decide = |n| {
            barrier.wait();
            if n == 0 {
                core.run_waive("lead", 1, "Window.", &seen).is_ok()
            } else {
                call(&core, Some(peer(n)), "phone_approvals_waive", shown.clone()).is_ok()
            }
        };
        std::thread::scope(|s| {
            let one = s.spawn(|| decide(1));
            let two = s.spawn(|| decide(2));
            assert_eq!(
                [decide(0), one.join().unwrap(), two.join().unwrap()]
                    .into_iter()
                    .filter(|won| *won)
                    .count(),
                1
            );
        });
        let saved = run::Runs::open(&home).unwrap().waivers("lead").unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(
            saved[0].by.as_ref().unwrap().phone,
            saved[0].reason != "Window."
        );
    }

    #[test]
    fn a_move_during_refresh_keeps_the_wait_and_notifies_only_once() {
        let (home, _dir, core) = setup("moving-wait");
        spend_rounds(&home, "rev");
        let sent = core
            .integrated
            .notifications
            .as_ref()
            .unwrap()
            .watch_test_approvals();
        core.run_changed("lead");
        core.sessions_held_here(vec![serde_json::from_value(json!({
            "token":"lead","project":"/project","harness":"codex","run":"agent","running":false
        }))
        .unwrap()]);
        let check = || {
            let row = core.held_snapshot().remove(0);
            assert_eq!(row.team_run.unwrap().waiting.len(), 1);
            assert_eq!(row.waits, Some(Waits::Permission));
            assert_eq!(row.waits_for.unwrap().as_str(), "Reviewer waits for you");
            assert_eq!(sent(), 1);
        };
        check();
        core.run_changed("lead");
        let mut reads = 0;
        core.refresh_with(|home, lead| {
            let state = run::state_at_once(home, lead)?;
            reads += 1;
            match reads {
                1 => {
                    core.run_changed(lead);
                    check();
                }
                2 => core.run_changed("another-lead"),
                _ => panic!("a different lead invalidated this reading"),
            }
            Ok(state)
        });
        assert_eq!(reads, 2);
        check();

        // A phone can also read while the first refresh is outstanding.
        core.run_changed("lead");
        core.refresh_with(|home, lead| {
            let state = run::state_at_once(home, lead)?;
            core.run_changed(lead);
            let detail = call(
                &core,
                Some(peer(1)),
                "phone_approvals",
                json!({"token":"lead"}),
            )
            .unwrap();
            assert_eq!(detail["gates"][0]["atLimit"], true);
            Ok(state)
        });
        check();
    }

    #[test]
    fn a_window_read_begun_before_a_waiver_cannot_restore_the_wait() {
        let (home, _dir, core) = setup("late-window");
        spend_rounds(&home, "rev");
        let began = core.team_summaries.lock().unwrap().begin();
        let old = run::state_of(&home, "rev").unwrap().unwrap();
        assert!(old.gates[0].at_limit);
        call(&core, Some(peer(1)), "phone_approvals_waive", answer(&core)).unwrap();
        core.remember_team(began, &old);
        let row = core.held_snapshot().remove(0);
        assert!(row.waits.is_none() && row.waits_for.is_none());
        assert_eq!(
            row.team_run.unwrap().approvals[0].standing,
            run::Standing::Waived
        );
    }

    #[test]
    fn an_undrawn_run_reports_building_and_the_complete_away_sheet() {
        let (home, dir) = started(
            "away-sheet",
            team::QUICK_FIX,
            &[("dev", team::DEVELOPER, false)],
        );
        let core = Core::in_home(crate::hub::Hub::new(Default::default()), home.to_path_buf());
        let rows = |building| {
            core.sessions_held_here(
                ["lead", "dev"]
                    .into_iter()
                    .map(|token| {
                        serde_json::from_value(json!({
                            "token":token, "project":dir.path(),"harness":"test",
                            "running": token == "dev" && building
                        }))
                        .unwrap()
                    })
                    .collect(),
            );
            json!(core.held_snapshot())[0]["teamRun"].clone()
        };
        let empty = rows(false);
        assert_eq!(empty["hasPlan"], false);
        assert_eq!(empty["hasChange"], false);
        assert!(empty["step"].is_null());
        run::plan(&home, "lead", "Check the change.", &[]).unwrap();
        write(&dir, "src/main.rs", "fn main() { println!(); }");
        core.run_changed("lead");
        let build = rows(true);
        assert_eq!(build["step"], "build");
        assert_eq!(build["builder"], team::DEVELOPER);
        assert!(build["planner"].is_null());
        assert_eq!(build["hasPlan"], true);
        assert_eq!(build["hasChange"], true);
        assert!(build["handedOver"].is_null());
        assert!(rows(false)["step"].is_null());
        run::tests::waived(&home, 1, "Checked it.").unwrap();
        let handed = run::test_hand_over(&home, "lead", "Ready for review.").unwrap();
        core.run_changed("lead");
        let done = rows(false);
        assert_eq!(done["step"], "done");
        assert_eq!(
            done["handedOver"],
            json!({"line":handed.line,"at":handed.at})
        );
        assert_ne!(done["revision"], build["revision"]);
    }

    #[test]
    fn a_member_cannot_reach_an_unlisted_lead() {
        let (home, dir, core) = setup("member-alone");
        spend_rounds(&home, "rev");
        let mut waive = answer(&core);
        waive["token"] = json!("rev");
        let mut allow = waive.clone();
        allow.as_object_mut().unwrap().remove("reason");
        let requests = [
            ("phone_approvals", json!({"token":"rev"})),
            ("phone_approvals_waive", waive),
            ("phone_approvals_allow_round", allow),
        ];
        for (method, params) in &requests {
            for caller in [
                None,
                Some(RelayDevice {
                    platform: None,
                    ..peer(3)
                }),
                Some(RelayDevice {
                    platform: Some(Platform::Macos),
                    ..peer(3)
                }),
            ] {
                assert!(call(&core, caller, method, params.clone()).is_err());
            }
        }
        core.sessions_held_here(vec![serde_json::from_value(
            json!({"token":"rev","project":dir.path(),"harness":"test"}),
        )
        .unwrap()]);
        for (method, params) in requests {
            assert!(call(&core, Some(peer(1)), method, params).is_err());
        }
    }

    #[test]
    fn a_waiver_and_an_allowance_from_two_phones_have_one_winner() {
        let (home, _dir, core) = setup("competing-round");
        spend_rounds(&home, "rev");
        let waive = answer(&core);
        let mut allow = waive.clone();
        allow.as_object_mut().unwrap().remove("reason");
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                barrier.wait();
                call(&core, Some(peer(1)), "phone_approvals_allow_round", allow).is_ok()
            });
            barrier.wait();
            let waived = call(&core, Some(peer(2)), "phone_approvals_waive", waive).is_ok();
            assert_ne!(waived, other.join().unwrap());
        });
        let store = run::Runs::open(&home).unwrap();
        assert_eq!(
            store.waivers("lead").unwrap().len() + store.allowances("lead").unwrap().len(),
            1
        );
    }
}
