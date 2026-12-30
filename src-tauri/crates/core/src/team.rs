//! Teams: who leads, who plans, who builds, the other agents a lead may
//! call, and the gates their work passes.
//!
//! A team optionally names its lead's agent and models, who plans and who
//! builds (each one of its members, or the lead when left out), its
//! members (each an agent by title with the models it may run on), and its
//! gates. A gate says which member approves, and when: the plan, before
//! building, or the change, before handing over. A gate may hold only when
//! the work touches some paths. When the team names a builder, the lead
//! only reads and hands changes to it; otherwise the lead builds itself.
//! How many sessions of a member run at once and how many times a gate may
//! ask for changes are the workbench's, not the team's.
//!
//! The settings file keeps the teams beside the workflows, which stay as
//! written for a version that knows no teams. A field this version does
//! not know is kept as written, so a later version may add one back.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::agents::Agent;
use crate::workflow::{self, Step, Workflows};

/// How many teams the settings may hold, how many members and gates one
/// may have, how many models a member may list, how many globs a gate,
/// and how long a name, a glob or a model's name may be.
pub const MOST_TEAMS: usize = 16;
pub const MOST_MEMBERS: usize = 16;
pub const MOST_GATES: usize = 16;
pub const MOST_MODELS: usize = 16;
pub const MOST_GLOBS: usize = 16;
pub const LONGEST_NAME: usize = 40;
const LONGEST_GLOB: usize = 200;
const LONGEST_WORD: usize = 40;

/// How many sessions of a member run at once, which a team does not set,
/// and how many times a gate asks for changes before it waits for the
/// user where neither the gate nor its team sets it.
pub const AT_ONCE: u32 = 3;
pub const ROUNDS: u32 = 3;

/// The most rounds a team or a gate may set, as many as a workflow's
/// review may send work back.
pub const MOST_ROUNDS: u32 = workflow::MOST_ROUNDS;

/// The rounds a team or a gate sets, where it sets a whole number from 1
/// to [`MOST_ROUNDS`]. Any other value is kept as written and not used.
fn rounds_in(value: &Option<Value>) -> Option<u32> {
    value
        .as_ref()?
        .as_u64()
        .filter(|rounds| (1..=u64::from(MOST_ROUNDS)).contains(rounds))
        .map(|rounds| rounds as u32)
}

pub const SOLO_WITH_A_REVIEW: &str = "Solo with a review";
pub const SHIP_WITH_CHECKS: &str = "Ship with checks";
pub const QUICK_FIX: &str = "Quick fix";

/// The agent a workflow's work step becomes, and its review step.
pub const DEVELOPER: &str = "Developer";
pub const REVIEWER: &str = "Reviewer";

/// A model on one harness. A field this version does not know is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub harness: String,
    pub model: String,
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

/// An agent the lead may call, by title. An empty `models` lets it run on
/// the model its agent names, or any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub agent: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

/// When a gate holds: on the plan, before building, or on the change,
/// before handing over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    Plan,
    Change,
}

impl When {
    pub fn words(self) -> &'static str {
        match self {
            When::Plan => "before building",
            When::Change => "before handing over",
        }
    }
}

/// A member's approval the work waits for. With `touches`, the gate holds
/// only when the plan's paths or the branch's changes match one of them.
/// With `rounds`, it asks for changes that many times before it waits for
/// the user, in place of its team's rounds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gate {
    pub who: String,
    pub when: When,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touches: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds: Option<Value>,
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

/// Who leads the run: an optional agent by title, and optional models in
/// order of choice. Missing agent means a plain session. A field this
/// version does not know is kept, so an earlier file's `lead` holding
/// another shape (such as a single harness and model) stays as written
/// and is not used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lead {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

impl Lead {
    pub fn is_empty(&self) -> bool {
        self.agent.is_none() && self.models.is_empty() && self.later.is_empty()
    }
}

fn lead_is_empty(lead: &Option<Lead>) -> bool {
    lead.as_ref().is_none_or(Lead::is_empty)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub name: String,
    #[serde(default, skip_serializing_if = "lead_is_empty")]
    pub lead: Option<Lead>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    pub members: Vec<Member>,
    #[serde(default)]
    pub gates: Vec<Gate>,
    /// How many times each gate that sets none asks for changes before it
    /// waits for the user; unset, [`ROUNDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds: Option<Value>,
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

impl Team {
    pub fn member(&self, agent: &str) -> Option<&Member> {
        self.members
            .iter()
            .find(|member| member.agent.eq_ignore_ascii_case(agent))
    }

    /// Whether some gate names the agent as the one who approves.
    pub fn approves(&self, agent: &str) -> bool {
        self.gates
            .iter()
            .any(|gate| gate.who.eq_ignore_ascii_case(agent))
    }

    /// Whether the lead only reads and hands changes to its builder.
    pub fn lead_only_reads(&self) -> bool {
        self.build.is_some()
    }

    /// How many times a gate that sets none of its own asks for changes
    /// before it waits for the user: the team's rounds, or [`ROUNDS`].
    pub fn rounds(&self) -> u32 {
        rounds_in(&self.rounds).unwrap_or(ROUNDS)
    }

    /// How many times the gate asks for changes before it waits for the
    /// user: its own rounds, else the team's.
    pub fn rounds_of(&self, gate: &Gate) -> u32 {
        rounds_in(&gate.rounds).unwrap_or_else(|| self.rounds())
    }
}

/// The team as the settings file and run store write it: when no builder
/// is named, `startOnly: false` is written beside the team's fields so an
/// earlier version lets the lead change files and reading the file back
/// keeps `build` unset rather than carrying it over to a member.
pub fn for_file(team: &Team) -> Value {
    let mut value = serde_json::to_value(team).unwrap_or(Value::Null);
    if team.build.is_none() {
        if let Some(object) = value.as_object_mut() {
            object.insert("startOnly".into(), Value::Bool(false));
        }
    }
    value
}

/// A team's value as this version writes it, from one an earlier version
/// or this one wrote: an earlier team's `startOnly` carried over into
/// `build`, a missing one among them, asking `own_agents` which member may
/// change files, then as [`for_file`]. Two machines that hold the same
/// team so give the same value whichever version wrote it. A value that
/// is not a team is given back as it is.
pub fn as_written(value: &Value, own_agents: &[Agent]) -> Value {
    let Ok(mut team) = serde_json::from_value::<Team>(value.clone()) else {
        return value.clone();
    };
    carry_over(&mut team, own_agents, true);
    for_file(&team)
}

fn member(agent: &str) -> Member {
    Member {
        agent: agent.into(),
        models: Vec::new(),
        later: Map::new(),
    }
}

fn gate(who: &str, when: When, touches: Option<&[&str]>) -> Gate {
    Gate {
        who: who.into(),
        when,
        touches: touches.map(|globs| globs.iter().map(|glob| glob.to_string()).collect()),
        rounds: None,
        later: Map::new(),
    }
}

fn team(name: &str, build: Option<&str>, members: &[&str], gates: Vec<Gate>) -> Team {
    Team {
        name: name.into(),
        lead: None,
        plan: None,
        build: build.map(str::to_string),
        members: members.iter().map(|agent| member(agent)).collect(),
        gates,
        rounds: None,
        later: Map::new(),
    }
}

/// The teams Chord ships. Solo with a review: the lead plans and builds,
/// and a reviewer approves the change. Ship with checks: the lead plans,
/// a developer builds, a researcher and a tester may also be called, and
/// three approve: security on the plan and the change, the cloud
/// architect on a plan that touches infrastructure, and a reviewer on the
/// change. Quick fix: the lead plans, a developer builds, and a reviewer
/// approves the change.
pub fn shipped() -> Vec<Team> {
    vec![
        team(
            SOLO_WITH_A_REVIEW,
            None,
            &[REVIEWER],
            vec![gate(REVIEWER, When::Change, None)],
        ),
        team(
            SHIP_WITH_CHECKS,
            Some(DEVELOPER),
            &[
                "Researcher",
                DEVELOPER,
                "Tester",
                "Security reviewer",
                REVIEWER,
                "Cloud architect",
            ],
            vec![
                gate("Security reviewer", When::Plan, None),
                gate("Cloud architect", When::Plan, Some(&["infra/**"])),
                gate("Security reviewer", When::Change, None),
                gate(REVIEWER, When::Change, None),
            ],
        ),
        team(
            QUICK_FIX,
            Some(DEVELOPER),
            &[DEVELOPER, REVIEWER],
            vec![gate(REVIEWER, When::Change, None)],
        ),
    ]
}

fn fits_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.chars().count() <= LONGEST_NAME
        && !name.chars().any(|c| c.is_control())
}

fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= LONGEST_WORD
        && !text.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn check_model(
    registry: &crate::adapter::Registry,
    owner: &str,
    model: &Model,
) -> Result<(), String> {
    workflow::check_harness(registry, &registry.heard_ids(), owner, &model.harness)?;
    if !is_word(&model.model) {
        return Err(format!(
            "{owner} names a model that is one word, {LONGEST_WORD} characters at most, not {:?}",
            model.model
        ));
    }
    Ok(())
}

/// Whether a glob will do: a path pattern relative to the project, short,
/// on one line, whose parts are each a name or a pattern. A glob that
/// starts with `/` or `./`, ends with `/`, or has an empty, `.` or `..`
/// part would match no path git names, so it is refused, and so is one
/// with a backtick, which the lead is told each glob between.
fn fits_glob(glob: &str) -> bool {
    !glob.trim().is_empty()
        && glob.len() <= LONGEST_GLOB
        && !glob.chars().any(|c| c.is_control() || c == '`')
        && glob
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Why a team's name will not do, if it will not: it is told to the lead
/// between quotes, so it has none of its own.
fn name_problem(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        Some("a team needs a name".into())
    } else if name.chars().count() > LONGEST_NAME {
        Some(format!(
            "a team's name is {LONGEST_NAME} characters at most"
        ))
    } else if name.chars().any(|c| c.is_control() || c == '"') {
        Some("a team's name has no quotation marks and nothing unprintable".into())
    } else {
        None
    }
}

/// The rules a team's planner and builder break, each with the step it
/// is about: a planner or builder that is not one of its members, a
/// builder that only reads, and a lead working as an agent that only
/// reads with no builder named. Who only reads is asked of `own_agents`
/// where given.
fn step_problems(team: &Team, name: &str, own_agents: Option<&[Agent]>) -> Vec<(FlowStep, String)> {
    let mut problems = Vec::new();
    if let Some(plan) = &team.plan {
        let plan = plan.trim();
        if team.member(plan).is_none() {
            problems.push((
                FlowStep::Plan,
                format!("{name} names {plan:?} to plan, which is not one of its agents"),
            ));
        }
    }
    if let Some(build) = &team.build {
        let build = build.trim();
        if team.member(build).is_none() {
            problems.push((
                FlowStep::Build,
                format!("{name} names {build:?} to build, which is not one of its agents"),
            ));
        } else if own_agents.is_some_and(|own| crate::agents::reads_only(own, build) == Some(true))
        {
            problems.push((
                FlowStep::Build,
                format!("{build} only reads and cannot build for {name}"),
            ));
        }
    } else if let (Some(own), Some(lead_agent)) = (
        own_agents,
        team.lead
            .as_ref()
            .and_then(|lead| lead.agent.as_deref())
            .map(str::trim)
            .filter(|agent| !agent.is_empty()),
    ) {
        if crate::agents::reads_only(own, lead_agent) == Some(true) {
            problems.push((
                FlowStep::Build,
                format!(
                    "the lead of {name} works as {lead_agent}, which only reads, so {name} needs another agent to build"
                ),
            ));
        }
    }
    problems
}

/// A team's name as its problems say it, or "the team" for one with none.
fn name_or_team(name: &str) -> &str {
    match name {
        "" => "the team",
        name => name,
    }
}

/// Every rule a team breaks besides its name, in order: its agents, how
/// many gates it has, its lead, each agent, who plans and who builds, then
/// each gate. With `own_agents`, the user's own and changed shipped
/// agents, a builder that only reads is refused, and so is a lead that
/// works as an agent that only reads with no builder named; without, who
/// reads only is not asked.
fn rest_problems(
    registry: &crate::adapter::Registry,
    team: &Team,
    own_agents: Option<&[Agent]>,
) -> Vec<String> {
    let mut problems = Vec::new();
    let name = name_or_team(team.name.trim());
    if team.members.is_empty() {
        problems.push(format!("{name} needs at least one agent"));
    }
    if team.members.len() > MOST_MEMBERS {
        problems.push(format!("{name} has {MOST_MEMBERS} agents at most"));
    }
    if team.gates.len() > MOST_GATES {
        problems.push(format!("{name} has {MOST_GATES} approvals at most"));
    }
    if let Some(lead) = &team.lead {
        if let Some(agent) = &lead.agent {
            if !fits_name(agent) {
                problems.push(format!(
                    "the lead agent of {name} is named by its title, {LONGEST_NAME} characters at most"
                ));
            }
        }
        let owner = format!("the lead of {name}");
        if lead.models.len() > MOST_MODELS {
            problems.push(format!("{owner} lists {MOST_MODELS} models at most"));
        }
        for (at, model) in lead.models.iter().enumerate() {
            if let Err(problem) = check_model(registry, &owner, model) {
                problems.push(problem);
            } else if lead.models[..at]
                .iter()
                .any(|earlier| (&earlier.harness, &earlier.model) == (&model.harness, &model.model))
            {
                problems.push(format!("{owner} lists {} twice", model.model));
            }
        }
    }
    for (index, member) in team.members.iter().enumerate() {
        let agent = member.agent.trim();
        if !fits_name(agent) {
            problems.push(format!(
                "an agent of {name} is named by its title, {LONGEST_NAME} characters at most"
            ));
            continue;
        }
        if team.members[..index]
            .iter()
            .any(|earlier| earlier.agent.trim().eq_ignore_ascii_case(agent))
        {
            problems.push(format!("{name} has {agent} twice"));
        }
        let owner = format!("{agent} in {name}");
        if member.models.len() > MOST_MODELS {
            problems.push(format!("{owner} lists {MOST_MODELS} models at most"));
        }
        for (at, model) in member.models.iter().enumerate() {
            if let Err(problem) = check_model(registry, &owner, model) {
                problems.push(problem);
            } else if member.models[..at]
                .iter()
                .any(|earlier| (&earlier.harness, &earlier.model) == (&model.harness, &model.model))
            {
                problems.push(format!("{owner} lists {} twice", model.model));
            }
        }
    }
    problems.extend(
        step_problems(team, name, own_agents)
            .into_iter()
            .map(|(_, problem)| problem),
    );
    for (index, gate) in team.gates.iter().enumerate() {
        let who = gate.who.trim();
        if team.member(who).is_none() {
            problems.push(format!(
                "an approval in {name} waits for {who:?}, which is not one of its agents"
            ));
        }
        if team.gates[..index].iter().any(|earlier| {
            earlier.who.trim().eq_ignore_ascii_case(who) && earlier.when == gate.when
        }) {
            problems.push(format!(
                "{name} has {who} approve {} twice",
                gate.when.words()
            ));
        }
        if let Some(globs) = &gate.touches {
            if globs.is_empty() || globs.len() > MOST_GLOBS {
                problems.push(format!(
                    "{who}'s approval in {name} names between 1 and {MOST_GLOBS} paths it holds for"
                ));
            }
            for bad in globs.iter().filter(|glob| !fits_glob(glob)) {
                problems.push(format!(
                    "{who}'s approval in {name} holds for paths in the project, such as infra/**, not {bad:?}"
                ));
            }
        }
    }
    problems
}

/// What is wrong with the rounds a team or its gates set: each is a whole
/// number from 1 to [`MOST_ROUNDS`]. A change and the editor are held to
/// it; a team read from the settings file keeps a value that is not and
/// does not use it, so the team stays in use.
fn rounds_problems(team: &Team) -> Vec<String> {
    let name = name_or_team(team.name.trim());
    let mut problems = Vec::new();
    if team.rounds.is_some() && rounds_in(&team.rounds).is_none() {
        problems.push(format!(
            "approvals in {name} wait for you after 1 to {MOST_ROUNDS} rounds"
        ));
    }
    for gate in &team.gates {
        if gate.rounds.is_some() && rounds_in(&gate.rounds).is_none() {
            problems.push(format!(
                "{}'s approval in {name} waits for you after 1 to {MOST_ROUNDS} rounds",
                gate.who.trim()
            ));
        }
    }
    problems
}

/// Whether one team keeps the rules: a name, a lead whose agent and models
/// will do, members each named once with models that exist, planner and
/// builder naming members, and gates each naming one of its members, with
/// paths that will do. Refused, it gives the first rule it breaks. Whether
/// an agent only reads is not asked: that is checked when the user saves
/// the team, against the agents as they are then.
pub fn check_team(registry: &crate::adapter::Registry, team: &Team) -> Result<(), String> {
    check(registry, team, None)
}

/// As [`check_team`], refusing too a builder that only reads and a lead
/// working as an agent that only reads with no builder named, asked of the
/// user's own and changed shipped agents in `own_agents`, then the
/// shipped ones.
pub fn check_team_with(
    registry: &crate::adapter::Registry,
    team: &Team,
    own_agents: &[Agent],
) -> Result<(), String> {
    check(registry, team, Some(own_agents))
}

fn check(
    registry: &crate::adapter::Registry,
    team: &Team,
    own_agents: Option<&[Agent]>,
) -> Result<(), String> {
    match name_problem(&team.name)
        .into_iter()
        .chain(rest_problems(registry, team, own_agents))
        .next()
    {
        Some(problem) => Err(problem),
        None => Ok(()),
    }
}

/// The step of a team's flow a problem is about.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FlowStep {
    Plan,
    Build,
}

/// A problem with a team being edited, as a sentence.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub text: String,
    /// A hint that does not keep the team from being saved.
    pub quiet: bool,
    /// The step it is about, where it is about one: who plans or who
    /// builds, or an approval of the plan or of the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<FlowStep>,
}

/// Quiet hints for gates whose approver is also the planner or builder.
fn self_approval_hints(team: &Team) -> Vec<Problem> {
    let lead_agent = team
        .lead
        .as_ref()
        .and_then(|lead| lead.agent.as_deref())
        .map(str::trim)
        .filter(|agent| !agent.is_empty());
    let planner = team
        .plan
        .as_deref()
        .map(str::trim)
        .filter(|agent| !agent.is_empty())
        .or(lead_agent);
    let builder = team
        .build
        .as_deref()
        .map(str::trim)
        .filter(|agent| !agent.is_empty())
        .or(lead_agent);
    let mut hints = Vec::new();
    let mut seen: Vec<(String, When)> = Vec::new();
    for gate in &team.gates {
        let who = gate.who.trim();
        if team.member(who).is_none() {
            continue;
        }
        let key = (who.to_ascii_lowercase(), gate.when);
        if seen.contains(&key) {
            continue;
        }
        match gate.when {
            When::Plan if planner.is_some_and(|p| p.eq_ignore_ascii_case(who)) => {
                seen.push(key);
                hints.push(Problem {
                    text: format!("{who} both plans and approves the plan."),
                    quiet: true,
                    step: Some(FlowStep::Plan),
                });
            }
            When::Change if builder.is_some_and(|b| b.eq_ignore_ascii_case(who)) => {
                seen.push(key);
                hints.push(Problem {
                    text: format!("{who} both builds and approves the change."),
                    quiet: true,
                    step: Some(FlowStep::Build),
                });
            }
            _ => {}
        }
    }
    hints
}

/// A quiet hint for a team that names no builder and has no agent that may
/// change files: the lead builds, whatever it did in an earlier version.
fn lead_builds_hint(team: &Team, own_agents: &[Agent]) -> Option<Problem> {
    let writes = |agent: &str| crate::agents::reads_only(own_agents, agent) != Some(true);
    let none_writes = !team.members.is_empty()
        && team
            .members
            .iter()
            .all(|member| member.agent.trim().is_empty() || !writes(member.agent.trim()));
    (team.build.is_none() && none_writes).then(|| Problem {
        text: "The lead builds: no other agent of the team can change files.".into(),
        quiet: true,
        step: Some(FlowStep::Build),
    })
}

/// Every problem with a team being edited, beside the other teams in use,
/// the one that matters most first: its name, its name taken by another
/// team, no room for one more team, the rest of the rules it breaks, a
/// quiet hint for an approver who also plans or builds, a quiet hint when
/// no agent but the lead can build, and last a quiet
/// hint for each path a gate holds for that matches no file in `files`,
/// the files of each project it is checked against, which are listed only
/// when a gate has a path that will do. A draft that is not a team at all
/// has only that problem.
pub fn check_draft(
    registry: &crate::adapter::Registry,
    draft: &Value,
    others: &[Team],
    own_agents: &[Agent],
    files: impl FnOnce() -> Vec<Vec<String>>,
) -> Vec<Problem> {
    let refused = |text: String| Problem {
        text: format!("{}.", crate::run::capitalised(&text)),
        quiet: false,
        step: None,
    };
    let team: Team = match serde_json::from_value(draft.clone()) {
        Ok(team) => team,
        Err(_) => return vec![refused(ONE_SHAPE.into())],
    };
    let name = team.name.trim();
    let mut problems: Vec<Problem> = name_problem(name).into_iter().map(refused).collect();
    if !name.is_empty()
        && others
            .iter()
            .any(|other| other.name.trim().eq_ignore_ascii_case(name))
    {
        problems.push(refused(format!("there is already a team called {name}")));
    }
    if others.len() >= MOST_TEAMS {
        problems.push(refused(format!(
            "the settings hold {MOST_TEAMS} teams at most"
        )));
    }
    let steps = step_problems(&team, name_or_team(name), Some(own_agents));
    problems.extend(
        rest_problems(registry, &team, Some(own_agents))
            .into_iter()
            .map(|text| {
                let step = steps
                    .iter()
                    .find(|(_, said)| *said == text)
                    .map(|(step, _)| *step);
                Problem {
                    step,
                    ..refused(text)
                }
            }),
    );
    problems.extend(rounds_problems(&team).into_iter().map(refused));
    problems.extend(self_approval_hints(&team));
    problems.extend(lead_builds_hint(&team, own_agents));
    let globs: Vec<&String> = team
        .gates
        .iter()
        .filter_map(|gate| gate.touches.as_deref())
        .flatten()
        .filter(|glob| fits_glob(glob))
        .collect();
    let files = if globs.is_empty() {
        Vec::new()
    } else {
        files()
    };
    if !files.is_empty() {
        let mut hinted: Vec<&str> = Vec::new();
        for glob in globs {
            let one = std::slice::from_ref(glob);
            if hinted.contains(&glob.as_str()) || files.iter().any(|paths| touches(one, paths)) {
                continue;
            }
            hinted.push(glob);
            problems.push(Problem {
                text: format!("No file in the open projects matches {glob} yet."),
                quiet: true,
                step: None,
            });
        }
    }
    problems
}

/// A team in the settings file that does not read or keep the rules, with
/// the rule it breaks, its name where it has one, and where it stands in
/// the file's list.
#[derive(Debug, Clone, PartialEq)]
pub struct SetAside {
    pub at: usize,
    pub name: String,
    pub reason: String,
    pub entry: Value,
}

const SHAPE: &str = "teams is a list of teams";
const ONE_SHAPE: &str = "a team is a name, its agents, and its approvals (`gates`), each naming an agent who approves the plan or the change";

/// Carries an earlier team's `startOnly` over into `build` on read:
/// `startOnly: false` leaves `build` to the lead, while `startOnly: true`
/// (and a missing `startOnly` when `carry_over_missing` is true) gives
/// `build` the first member whose agent may change files. A boolean
/// `startOnly` is taken out of `later`.
fn carry_over(team: &mut Team, own_agents: &[Agent], carry_over_missing: bool) {
    let start_only = match team.later.get("startOnly") {
        Some(Value::Bool(flag)) => {
            let flag = *flag;
            team.later.remove("startOnly");
            Some(flag)
        }
        _ => None,
    };
    if team.build.is_none()
        && start_only != Some(false)
        && (carry_over_missing || start_only == Some(true))
    {
        team.build = team
            .members
            .iter()
            .find(|member| {
                let agent = member.agent.trim();
                !agent.is_empty() && crate::agents::reads_only(own_agents, agent) != Some(true)
            })
            .map(|member| member.agent.trim().to_string());
    }
}

/// Trims a team's names after checking.
fn trim_team(team: &mut Team) {
    team.name = team.name.trim().to_string();
    if let Some(lead) = &mut team.lead {
        if let Some(agent) = &mut lead.agent {
            *agent = agent.trim().to_string();
        }
        if lead.is_empty() {
            team.lead = None;
        }
    }
    if let Some(plan) = &mut team.plan {
        *plan = plan.trim().to_string();
    }
    if let Some(build) = &mut team.build {
        *build = build.trim().to_string();
    }
    for member in &mut team.members {
        member.agent = member.agent.trim().to_string();
    }
    for gate in &mut team.gates {
        gate.who = gate.who.trim().to_string();
    }
}

/// Reads a single team stored in a run's record, carrying over `startOnly`
/// from earlier versions. `own_agents` is asked only when an earlier
/// team's `build` must be carried over from its members.
pub fn read_stored(text: &str, own_agents: impl FnOnce() -> Vec<Agent>) -> Result<Team, String> {
    let mut team: Team =
        serde_json::from_str(text).map_err(|e| format!("the run's team could not be read: {e}"))?;
    let needs_carry =
        team.build.is_none() && team.later.get("startOnly") != Some(&Value::Bool(false));
    let own = if needs_carry {
        own_agents()
    } else {
        Vec::new()
    };
    carry_over(&mut team, &own, true);
    trim_team(&mut team);
    Ok(team)
}

/// The team an entry holds, its names trimmed, or the reason it will not
/// do beside the teams read before it. Names are unique, ignoring case.
fn one(
    registry: &crate::adapter::Registry,
    entry: &Value,
    earlier: &[Team],
    own_agents: &[Agent],
    carry_over_missing: bool,
) -> Result<Team, String> {
    let mut team: Team = serde_json::from_value(entry.clone()).map_err(|_| ONE_SHAPE)?;
    carry_over(&mut team, own_agents, carry_over_missing);
    check_team(registry, &team)?;
    trim_team(&mut team);
    if earlier
        .iter()
        .any(|kept| kept.name.eq_ignore_ascii_case(&team.name))
    {
        return Err(format!("there is already a team called {}", team.name));
    }
    Ok(team)
}

/// The teams a value holds, or the reason one will not do. A change sets
/// the teams this way, whole or not at all.
pub fn read(registry: &crate::adapter::Registry, value: &Value) -> Result<Vec<Team>, String> {
    read_with(registry, value, &[], &[])
}

/// As [`read`], also refusing a team the change makes or alters, one not
/// in `before` as it is, whose builder only reads, whose lead works as
/// an agent that only reads with no builder named, asked of `own_agents`,
/// or whose rounds or a gate's are not from 1 to [`MOST_ROUNDS`].
/// A team the change leaves as it was is kept even when an agent it names
/// has come to only read since it was saved.
pub fn read_with(
    registry: &crate::adapter::Registry,
    value: &Value,
    own_agents: &[Agent],
    before: &[Team],
) -> Result<Vec<Team>, String> {
    let list = value.as_array().ok_or(SHAPE)?;
    if list.len() > MOST_TEAMS {
        return Err(format!("the settings hold {MOST_TEAMS} teams at most"));
    }
    let mut teams: Vec<Team> = Vec::with_capacity(list.len());
    for entry in list {
        let team = one(registry, entry, &teams, own_agents, false)?;
        if !before.contains(&team) {
            check_team_with(registry, &team, own_agents)?;
            if let Some(problem) = rounds_problems(&team).into_iter().next() {
                return Err(problem);
            }
        }
        teams.push(team);
    }
    Ok(teams)
}

/// The teams a settings file's list holds, read one at a time: each one
/// that does not read or keep the rules, one whose name an earlier one
/// has, and one past the most the settings hold is set aside with the
/// reason, and the rest are used.
pub fn read_lenient(
    registry: &crate::adapter::Registry,
    list: &[Value],
) -> (Vec<Team>, Vec<SetAside>) {
    read_lenient_with(registry, list, &[], true)
}

/// As [`read_lenient`], carrying over an earlier team's builder from
/// `own_agents`, a missing `startOnly` among them when
/// `carry_over_missing`. Whether an agent only reads sets no team aside:
/// an agent changed to only read leaves the teams that name it in use.
pub fn read_lenient_with(
    registry: &crate::adapter::Registry,
    list: &[Value],
    own_agents: &[Agent],
    carry_over_missing: bool,
) -> (Vec<Team>, Vec<SetAside>) {
    let mut teams: Vec<Team> = Vec::new();
    let mut aside = Vec::new();
    for (at, entry) in list.iter().enumerate() {
        let reason = match one(registry, entry, &teams, own_agents, carry_over_missing) {
            Ok(team) if teams.len() < MOST_TEAMS => {
                teams.push(team);
                continue;
            }
            Ok(_) => format!("the settings hold {MOST_TEAMS} teams at most"),
            Err(reason) => reason,
        };
        let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
        aside.push(SetAside {
            at,
            name: name.trim().to_string(),
            reason,
            entry: entry.clone(),
        });
    }
    (teams, aside)
}

fn model_of(model: &workflow::Model) -> Model {
    Model {
        harness: model.agent.clone(),
        model: model.model.clone(),
        later: Map::new(),
    }
}

/// Adds models to a member's list, each once. A step that lists none
/// allows any, and so does the member then.
fn widen(models: &mut Option<Vec<Model>>, more: &[workflow::Model]) {
    match models {
        None => {}
        Some(_) if more.is_empty() => *models = None,
        Some(list) => {
            for model in more.iter().map(model_of) {
                if !list
                    .iter()
                    .any(|kept| (&kept.harness, &kept.model) == (&model.harness, &model.model))
                {
                    list.push(model);
                }
            }
        }
    }
}

/// The team a workflow becomes. Its work steps become one Developer, on
/// the models they list, and its review steps one Reviewer, on the models
/// they list, with a gate on the change. A workflow with no review has no
/// gate. Its review limit becomes the team's rounds (see
/// [`rounds_of_reviews`]). The rest is not carried over: how many sessions
/// a step ran at once, since a team uses the workbench's default; the
/// orchestrator's model, since the lead is the session the user starts;
/// and who agrees with a review and which step it goes back to, since a
/// team has no order.
pub fn from_workflow(source: &workflow::Workflow) -> Team {
    let mut work: Option<Option<Vec<Model>>> = None;
    let mut review: Option<Option<Vec<Model>>> = None;
    for step in &source.steps {
        let slot = match step {
            Step::Work { .. } => &mut work,
            Step::Review { .. } => &mut review,
        };
        widen(slot.get_or_insert_with(|| Some(Vec::new())), step.models());
    }
    let with_models = |agent: &str, models: Option<Vec<Model>>| Member {
        agent: agent.into(),
        models: models.unwrap_or_default(),
        later: Map::new(),
    };
    let mut members = Vec::new();
    let mut gates = Vec::new();
    let mut build = None;
    if let Some(models) = work {
        members.push(with_models(DEVELOPER, models));
        if source.start_only {
            build = Some(DEVELOPER.into());
        }
    }
    if let Some(models) = review {
        members.push(with_models(REVIEWER, models));
        gates.push(gate(REVIEWER, When::Change, None));
    }
    Team {
        name: source.name.trim().to_string(),
        lead: None,
        plan: None,
        build,
        members,
        gates,
        rounds: rounds_of_reviews(&source.steps).map(Value::from),
        later: Map::new(),
    }
}

/// The rounds a team gives its gates for a workflow's reviews, so the user
/// is asked after as many reviews as before. A review with limit L runs
/// L + 1 times before the user is asked, each but a passing one a request
/// for changes, and a gate waits for the user after as many requests as
/// its rounds: L + 1. Of several reviews the largest is taken, so no
/// review that ran unasked waits for the user now, and it is at most
/// [`MOST_ROUNDS`]. None where there is no review, or where it comes to
/// [`ROUNDS`], which an unset team has.
fn rounds_of_reviews(steps: &[Step]) -> Option<u32> {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Review { limit, .. } => Some(limit.saturating_add(1).min(MOST_ROUNDS)),
            Step::Work { .. } => None,
        })
        .max()
        .filter(|rounds| *rounds != ROUNDS)
}

/// The teams a file from before teams is given: each workflow it uses that
/// the user made or changed, in order, then each shipped team whose name
/// is free while there is room. A workflow equal, once read, to one the
/// workbench ships makes no team, so an untouched install gets only the
/// shipped teams. A workflow that is set aside stays in the workflows only.
/// Each team carries the workflow's agents, models and review limit over,
/// and no orchestrator model or parallel count (see [`from_workflow`]).
#[cfg(test)]
pub(crate) fn test_from_workflows(workflows: &Workflows) -> Vec<Team> {
    from_workflows(&crate::adapter::Registry::default(), workflows)
}

pub fn from_workflows(registry: &crate::adapter::Registry, workflows: &Workflows) -> Vec<Team> {
    let stock = Workflows::for_registry(registry).list;
    let mut teams: Vec<Team> = Vec::new();
    for source in workflows
        .list
        .iter()
        .filter(|source| !stock.contains(source))
    {
        let team = from_workflow(source);
        let taken = teams
            .iter()
            .any(|kept| kept.name.eq_ignore_ascii_case(&team.name));
        if teams.len() < MOST_TEAMS && !taken && check_team(registry, &team).is_ok() {
            teams.push(team);
        }
    }
    for team in shipped() {
        let taken = teams
            .iter()
            .any(|kept| kept.name.eq_ignore_ascii_case(&team.name));
        if teams.len() < MOST_TEAMS && !taken {
            teams.push(team);
        }
    }
    teams
}

/// Whether a path the work touches matches one of a gate's globs. In a
/// glob, `*` stands for any characters within one part of a path, `?` for
/// one character, and a part that is `**` for any number of parts, at
/// least one when it ends the glob, so `infra/**` holds for what is in
/// `infra` and not for a file named `infra`; the rest stands for itself.
pub fn touches(globs: &[String], paths: &[String]) -> bool {
    globs.iter().any(|glob| {
        let parts: Vec<&str> = glob.split('/').collect();
        paths.iter().any(|path| {
            let along: Vec<&str> = path.split('/').collect();
            parts_match(&parts, &along)
        })
    })
}

/// Whether any of the globs holds for a path a plan names, taking each path
/// as a file or as a folder: a folder holds for a glob when anything inside
/// it could match, so a plan that names `infra` puts an `infra/**` gate in
/// force.
pub fn plan_touches(globs: &[String], paths: &[String]) -> bool {
    touches(globs, paths)
        || globs.iter().any(|glob| {
            let parts: Vec<&str> = glob.split('/').collect();
            paths.iter().any(|path| {
                let along: Vec<&str> = path.split('/').collect();
                inside_could_match(&parts, &along)
            })
        })
}

/// Whether the glob could match a path inside the folder `path`: some
/// leading parts of the glob match the whole folder and at least one part
/// is left for what is inside it.
fn inside_could_match(glob: &[&str], path: &[&str]) -> bool {
    let width = path.len() + 1;
    // `reach[g * width + p]`: whether glob[..g] matches path[..p].
    let mut reach = vec![false; (glob.len() + 1) * width];
    reach[0] = true;
    for g in 0..glob.len() {
        for p in 0..=path.len() {
            if !reach[g * width + p] {
                continue;
            }
            if glob[g] == "**" {
                reach[(g + 1) * width + p] = true;
                if p < path.len() {
                    reach[g * width + p + 1] = true;
                }
            } else if p < path.len() && part_matches(glob[g], path[p]) {
                reach[(g + 1) * width + p + 1] = true;
            }
        }
    }
    (0..glob.len()).any(|g| reach[g * width + path.len()])
}

/// Whether the parts of a path match the parts of a glob, worked from the
/// end in a table of glob parts against path parts, so no glob takes long.
fn parts_match(glob: &[&str], path: &[&str]) -> bool {
    let width = path.len() + 1;
    // `fits[g * width + p]`: whether glob[g..] matches path[p..].
    let mut fits = vec![false; (glob.len() + 1) * width];
    fits[glob.len() * width + path.len()] = true;
    for g in (0..glob.len()).rev() {
        for p in (0..=path.len()).rev() {
            fits[g * width + p] = if glob[g] == "**" && g > 0 && g + 1 == glob.len() {
                p < path.len()
            } else if glob[g] == "**" {
                fits[(g + 1) * width + p] || (p < path.len() && fits[g * width + p + 1])
            } else {
                p < path.len() && part_matches(glob[g], path[p]) && fits[(g + 1) * width + p + 1]
            };
        }
    }
    fits[0]
}

fn part_matches(glob: &str, part: &str) -> bool {
    let glob: Vec<char> = glob.chars().collect();
    let part: Vec<char> = part.chars().collect();
    let (mut g, mut p) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while p < part.len() {
        match glob.get(g) {
            Some('*') => {
                star = Some((g, p));
                g += 1;
            }
            Some(&c) if c == '?' || c == part[p] => {
                g += 1;
                p += 1;
            }
            _ => match star {
                Some((at, from)) => {
                    g = at + 1;
                    p = from + 1;
                    star = Some((at, from + 1));
                }
                None => return false,
            },
        }
    }
    glob[g..].iter().all(|&c| c == '*')
}

/// A model as the start tool is given it: the harness, and the model
/// unless its harness uses its own default, which takes none.
fn model_words(registry: &crate::adapter::Registry, model: &Model) -> String {
    if registry
        .adapter_for(&model.harness)
        .is_some_and(|harness| harness.caps().default_model_only)
        && model.model == workflow::HARNESS_DEFAULT
    {
        return format!("{} with no model", model.harness);
    }
    format!("{} with the model {}", model.harness, model.model)
}

/// A name between quotes, with any quotation mark or backslash of its own
/// escaped, so it reads as one name.
pub(crate) fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The agents named to plan, to build or to approve a gate, of the team's
/// own or one `approvers` adds, that the team does not have, each once. A
/// run has some once the user takes an agent out of its team.
pub(crate) fn gone(team: &Team, approvers: &[&str]) -> Vec<String> {
    let mut gone: Vec<String> = Vec::new();
    let named = team
        .plan
        .iter()
        .chain(&team.build)
        .chain(team.gates.iter().map(|gate| &gate.who))
        .map(String::as_str)
        .chain(approvers.iter().copied());
    for agent in named.map(str::trim) {
        if team.member(agent).is_none() && !gone.iter().any(|seen| seen.eq_ignore_ascii_case(agent))
        {
            gone.push(agent.to_string());
        }
    }
    gone
}

/// What a lead is told of an agent of [`gone`].
pub(crate) fn gone_line(agent: &str) -> String {
    format!(
        "{} is no longer one of the team's agents, so no new session of it starts. A session of it already in the run can go on, and can still give the verdict on a gate it approves. With no such session, ask the user to waive that gate. Give its other work to another of the team's agents.",
        quoted(agent)
    )
}

/// What a lead is told of an agent it may start, and what it runs on.
pub(crate) fn member_line(registry: &crate::adapter::Registry, member: &Member) -> String {
    let agent = quoted(&member.agent);
    let models: Vec<String> = member
        .models
        .iter()
        .map(|model| model_words(registry, model))
        .collect();
    match models.split_first() {
        None => format!("{agent}, on the model its agent names."),
        Some((first, [])) => format!("{agent}, on {first}."),
        Some((first, rest)) => format!(
            "{agent}, on {first}; when you have a reason to, on {} instead.",
            rest.join(" or ")
        ),
    }
}

/// A count of times in words: once, twice, 3 times.
fn times(n: u32) -> String {
    match n {
        1 => "once".into(),
        2 => "twice".into(),
        n => format!("{n} times"),
    }
}

/// What a lead is told of one gate, and of its rounds where they are not
/// the team's.
fn gate_line(team: &Team, gate: &Gate) -> String {
    let rounds = match team.rounds_of(gate) {
        own if own != team.rounds() => format!(
            " It waits for the user once it asked for changes {}.",
            times(own)
        ),
        _ => String::new(),
    };
    let what = match gate.when {
        When::Plan => "the plan, before anything is built",
        When::Change => "the change, before it is handed over",
    };
    let who = quoted(&gate.who);
    match gate.touches.as_deref() {
        Some(globs) if !globs.is_empty() => {
            let globs: Vec<String> = globs.iter().map(|glob| format!("`{glob}`")).collect();
            format!(
                "{who} approves {what}, when it touches {}.{rounds}",
                globs.join(" or ")
            )
        }
        _ => format!("{who} approves {what}.{rounds}"),
    }
}

/// Small steps the lead handles without starting a session.
const OWN_STEPS: &str = "Do small steps yourself without starting a session: reads, git status, git fetch, CI checks, questions to members, marking a pull request ready or draft, editing its title, description, labels or reviewers, commenting on pull requests and issues, opening or closing issues. Prefer trusted read-only GitHub tools for issues and repo metadata when available. Never fetch just to read either. Separate reads from writes. If both a fetch and a GitHub read are required and need escalation, ask once for both where policy allows. When your sandbox refuses one, ask the user rather than starting a session.";

/// When a lead asks a gate's agent again and when it keeps the approval
/// it gave, told to a lead whose team has a gate on the change.
const KEEP_OR_ASK: &str = "Hand out all findings together. Ask the gate's agent for one review when the change is whole, not after each batch or rebase. For a follow-up the reviewer named or an edit that changes no behaviour (rename, comment, formatting), keep the change approval once with the keep tool and a one-sentence reason. Ask again after that, for behaviour changes, risks the reviewer flagged or any doubt. Never keep a plan approval or a gate that asked for changes, lacks approval or waits for the user.";

/// How a lead records that it handed the work over.
const HAND_OVER: &str = "When you report the work done, call hand_over, not to ask a question.";

/// What the lead of a team's run is told when it starts: which team it
/// leads, who builds and who plans, what it does itself, its members and
/// its gates, numbered.
#[cfg(test)]
pub fn lead_instructions(team: &Team) -> String {
    lead_instructions_for(&crate::adapter::Registry::default(), team, false)
}

/// What a lead is told about its team. With no builder named, a lead that
/// only reads is told it cannot build.
pub fn lead_instructions_for(
    registry: &crate::adapter::Registry,
    team: &Team,
    lead_reads_only: bool,
) -> String {
    let has_plan_gates = team.gates.iter().any(|gate| gate.when == When::Plan);
    let has_change_gates = team.gates.iter().any(|gate| gate.when == When::Change);
    let build = match &team.build {
        Some(builder) => format!(
            "You direct this work: do not edit files. Give the change itself, and anything else that edits a checkout such as resolving a conflict, to a session of {} that you start with Chord's start tool, never to your own subagents. In each start, name a team agent with agent, and its harness and model as listed below. Any other is refused.",
            quoted(builder.trim())
        ),
        None if lead_reads_only => "You only read, and the team names no agent to build: do not edit files. When the work needs a change, say what to change and leave it to the user. Start the team's other agents with Chord's start tool when you need them, naming one with agent and its harness and model as listed below; any other agent is refused.".into(),
        None => "You build the change yourself. Start the team's other agents with Chord's start tool when you need them, naming one with agent and its harness and model as listed below; any other agent is refused.".into(),
    };
    let record = if has_plan_gates {
        "record it yourself with the plan tool (what will be built and every path it touches) before the gates"
    } else {
        "record it yourself with the plan tool before building"
    };
    let plan = match &team.plan {
        Some(planner) => {
            let planner = quoted(planner.trim());
            let back = if has_plan_gates {
                format!(" Send a plan gate's findings back to {planner} to revise.")
            } else {
                String::new()
            };
            format!(
                "Start a session of {planner} with the user's request in full. Tell it to change no file and to answer with the plan and every path it touches. Check its plan against what the user asked for, then {record}.{back}"
            )
        }
        None if has_plan_gates => "You plan the work. Check the plan against what the user asked for first, then record it with the plan tool (what you will build and every path it touches) before the gates.".into(),
        None => "You plan the work. Check the plan against what the user asked for before building.".into(),
    };
    let mut lines = vec![
        build,
        plan,
        OWN_STEPS.to_string(),
        format!("Run at most {AT_ONCE} sessions of one agent at once. The user may change the agents; gates lists them."),
    ];
    lines.extend(
        team.members
            .iter()
            .map(|member| member_line(registry, member)),
    );
    lines.extend(gone(team, &[]).iter().map(|agent| gone_line(agent)));
    if team.gates.is_empty() {
        lines.push(format!(
            "The team has no gates. When the work is done, report to the user. {HAND_OVER}"
        ));
    } else {
        lines.extend(team.gates.iter().map(|gate| gate_line(team, gate)));
        lines.push("For a gate, start its agent to read what it approves and give its verdict with the verdict tool. The gates tool says how each gate stands, its last findings and follow-ups. You may add a gate with gate_add.".into());
        if has_change_gates {
            lines.push(KEEP_OR_ASK.into());
        }
        let own = if team
            .gates
            .iter()
            .any(|gate| team.rounds_of(gate) != team.rounds())
        {
            ", or as many as its line says,"
        } else {
            ""
        };
        lines.push(format!("A gate that asked for changes {}{own} on the plan, or in one folder, waits for the user there: report to them, and start its agent only for a round they want. When every gate stands approved, report the work done and call hand_over, not to ask a question.", times(team.rounds())));
    }
    let numbered: Vec<String> = lines
        .iter()
        .enumerate()
        .map(|(index, line)| format!("{}. {line}", index + 1))
        .collect();
    format!(
        "You lead the Chord team {}. Work this way:\n{}",
        quoted(team.name.trim()),
        numbered.join("\n")
    )
}

#[cfg(test)]
pub(crate) fn test_check_team(team: &Team) -> Result<(), String> {
    check_team(&crate::adapter::Registry::default(), team)
}

#[cfg(test)]
pub(crate) fn test_read(value: &Value) -> Result<Vec<Team>, String> {
    read(&crate::adapter::Registry::default(), value)
}

#[cfg(test)]
pub(crate) fn test_read_with_before(value: &Value, before: &[Team]) -> Result<Vec<Team>, String> {
    read_with(&crate::adapter::Registry::default(), value, &[], before)
}

#[cfg(test)]
pub(crate) fn test_read_lenient(list: &[Value]) -> (Vec<Team>, Vec<SetAside>) {
    read_lenient(&crate::adapter::Registry::default(), list)
}

#[cfg(test)]
pub(crate) fn test_check_draft(
    draft: &Value,
    others: &[Team],
    own_agents: &[Agent],
    files: impl FnOnce() -> Vec<Vec<String>>,
) -> Vec<Problem> {
    check_draft(
        &crate::adapter::Registry::default(),
        draft,
        others,
        own_agents,
        files,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_shipped_teams_keep_their_own_rules() {
        let teams = shipped();
        for team in &teams {
            test_check_team(team).unwrap();
        }
        let names: Vec<&str> = teams.iter().map(|team| team.name.as_str()).collect();
        assert_eq!(names, [SOLO_WITH_A_REVIEW, SHIP_WITH_CHECKS, QUICK_FIX]);
        assert_eq!(teams[0].plan, None);
        assert_eq!(teams[0].build, None);
        assert_eq!(teams[0].members.len(), 1);
        assert_eq!(teams[0].gates.len(), 1);
        assert_eq!(teams[1].plan, None);
        assert_eq!(teams[1].build.as_deref(), Some(DEVELOPER));
        assert_eq!(teams[1].members.len(), 6);
        assert_eq!(teams[1].gates.len(), 4);
        assert_eq!(teams[2].plan, None);
        assert_eq!(teams[2].build.as_deref(), Some(DEVELOPER));
        assert_eq!(teams[2].members.len(), 2);
        assert_eq!(teams[2].gates.len(), 1);
        // Each shipped member is an agent Chord ships.
        for team in &teams {
            for member in &team.members {
                assert!(crate::agents::SHIPPED_TITLES.contains(&member.agent.as_str()));
            }
        }
    }

    #[test]
    fn the_lead_is_told_its_team_members_and_gates() {
        let mut ship = shipped().remove(1);
        ship.members[1].models = vec![
            Model {
                harness: "claude-code".into(),
                model: "opus".into(),
                later: Map::new(),
            },
            Model {
                harness: "codex".into(),
                model: workflow::HARNESS_DEFAULT.into(),
                later: Map::new(),
            },
        ];
        let told = lead_instructions(&ship);
        assert!(told.starts_with(
            "You lead the Chord team \"Ship with checks\". Work this way:\n1. You direct this work: do not edit files."
        ));
        assert!(told.contains("Give the change itself, and anything else that edits a checkout such as resolving a conflict, to a session of \"Developer\" that you start with Chord's start tool"));
        assert!(told.contains("You plan the work. Check the plan against what the user asked for first, then record it with the plan tool"));
        assert!(told.contains("\"Developer\", on claude-code with the model opus; when you have a reason to, on codex with no model instead."));
        assert!(told.contains("\"Tester\", on the model its agent names."));
        assert!(told.contains("\"Cloud architect\" approves the plan, before anything is built, when it touches `infra/**`."));
        assert!(told.contains("start its agent to read"));
        assert!(told.contains("start its agent only for a round they want"));
        assert!(told.contains("Run at most 3 sessions"));
        assert!(told.contains("\n3. Do small steps yourself without starting a session"));
        assert!(told.contains("Prefer trusted read-only GitHub tools for issues and repo metadata"));
        assert!(told.contains("Never fetch just to read either. Separate reads from writes."));
        assert!(told.contains("If both a fetch and a GitHub read are required and need escalation, ask once for both where policy allows."));
        assert!(told.contains("marking a pull request ready or draft, editing its title, description, labels or reviewers, commenting on pull requests and issues, opening or closing issues"));
        assert!(told.contains(
            "When your sandbox refuses one, ask the user rather than starting a session."
        ));
        assert!(told.contains(KEEP_OR_ASK));

        // When a member plans, the lead hands it the task, checks against
        // what the user asked for, and records the plan itself.
        let mut member_plans = ship.clone();
        member_plans.plan = Some("Researcher".into());
        let told = lead_instructions(&member_plans);
        assert!(told.contains("Start a session of \"Researcher\" with the user's request in full. Tell it to change no file and to answer with the plan and every path it touches. Check its plan against what the user asked for, then record it yourself with the plan tool (what will be built and every path it touches) before the gates. Send a plan gate's findings back to \"Researcher\" to revise."));
        // With no gate on the plan, nothing is sent back.
        member_plans.gates.retain(|gate| gate.when == When::Change);
        let told = lead_instructions(&member_plans);
        assert!(told.contains("then record it yourself with the plan tool before building."));
        assert!(!told.contains("to revise"));

        // A lead working as an agent that only reads, with no builder, is
        // told it cannot build rather than to build.
        let mut reads = shipped().remove(0);
        let told = lead_instructions_for(&crate::adapter::Registry::default(), &reads, true);
        assert!(told
            .contains("You only read, and the team names no agent to build: do not edit files."));
        assert!(!told.contains("You build the change yourself."));
        reads.build = Some(REVIEWER.into());
        assert!(
            lead_instructions_for(&crate::adapter::Registry::default(), &reads, true)
                .contains("You direct this work: do not edit files.")
        );

        // When no builder is named, the lead builds itself.
        let mut solo = shipped().remove(0);
        let told = lead_instructions(&solo);
        assert!(told.contains("You build the change yourself."));
        assert!(!told.contains("do not edit files"));
        assert!(
            told.contains(OWN_STEPS),
            "a lead that may edit does these itself too"
        );
        assert!(told.contains("Check the plan against what the user asked for before building."));
        assert!(!told.contains("plan tool"), "no gate is on the plan");
        solo.gates[0].when = When::Plan;
        assert!(
            !lead_instructions(&solo).contains(KEEP_OR_ASK),
            "only an approval of the change is kept"
        );
        solo.gates.clear();
        let none = lead_instructions(&solo);
        assert!(none.contains("The team has no gates."));
        assert!(!none.contains(KEEP_OR_ASK));
    }

    #[test]
    fn the_leads_instructions_for_the_shipped_teams_do_not_grow() {
        // A lead reads these at every start, so words added to them are
        // paid for with cuts elsewhere in them.
        let told: Vec<usize> = shipped()
            .iter()
            .map(|team| lead_instructions(team).len())
            .collect();
        assert!(
            told[0] <= 2300 && told[1] <= 2900 && told[2] <= 2350,
            "{told:?}"
        );
    }

    #[test]
    fn a_lead_is_told_the_agents_may_change_and_of_one_its_team_no_longer_has() {
        let mut team = shipped().remove(2);
        let told = lead_instructions(&team);
        assert!(told.contains("gates lists them"));
        assert!(!told.contains("no longer one of"));
        team.members.retain(|member| member.agent != DEVELOPER);
        let told = lead_instructions(&team);
        assert!(told.contains("\"Developer\" is no longer one of the team's agents"));
        let verdict = told.find("can still give the verdict").unwrap();
        assert!(verdict < told.find("ask the user to waive that gate").unwrap());
        assert_eq!(gone(&team, &["developer", "Tester"]), [DEVELOPER, "Tester"]);
    }

    #[test]
    fn a_team_is_written_with_only_the_fields_that_say_something() {
        let solo = serde_json::to_value(&shipped()[0]).unwrap();
        assert_eq!(
            solo,
            json!({
                "name": "Solo with a review",
                "members": [{ "agent": "Reviewer" }],
                "gates": [{ "who": "Reviewer", "when": "change" }],
            })
        );
        assert_eq!(
            test_read(&json!([solo])).unwrap(),
            vec![shipped()[0].clone()]
        );

        let quick = serde_json::to_value(&shipped()[2]).unwrap();
        assert_eq!(
            quick,
            json!({
                "name": "Quick fix",
                "build": "Developer",
                "members": [{ "agent": "Developer" }, { "agent": "Reviewer" }],
                "gates": [{ "who": "Reviewer", "when": "change" }],
            })
        );
        assert_eq!(
            test_read(&json!([quick])).unwrap(),
            vec![shipped()[2].clone()]
        );
    }

    #[test]
    fn a_field_this_version_does_not_know_is_kept() {
        let entry = json!({
            "name": "Later",
            "build": "Developer",
            "members": [{ "agent": "Developer", "brief": "short" }],
            "gates": [{ "who": "Developer", "when": "plan", "letter": "A" }],
            "goal": "ship it",
        });
        let teams = test_read(&json!([entry])).unwrap();
        assert_eq!(serde_json::to_value(&teams[0]).unwrap(), entry);
    }

    #[test]
    fn the_lead_count_and_rounds_a_file_names_are_kept_and_not_used() {
        let entry = json!({
            "name": "Earlier",
            "members": [{ "agent": "Developer", "count": 0 }, { "agent": "Reviewer", "count": 99 }],
            "gates": [{ "who": "Reviewer", "when": "change", "rounds": 0 }],
            "lead": { "harness": "nowhere", "model": "two words" },
        });
        // Read as an incoming change: rounds of 0 are refused.
        assert_eq!(
            test_read(&json!([entry])).unwrap_err(),
            "Reviewer's approval in Earlier waits for you after 1 to 10 rounds"
        );
        // Without them, the old lead shape stays untouched and unused.
        let mut changed = entry.clone();
        changed["gates"][0]
            .as_object_mut()
            .unwrap()
            .remove("rounds");
        let teams = test_read(&json!([changed])).unwrap();
        assert_eq!(teams[0].gates.len(), 1);
        assert_eq!(teams[0].lead.as_ref().unwrap().agent, None);
        assert!(teams[0].lead.as_ref().unwrap().models.is_empty());
        assert_eq!(serde_json::to_value(&teams[0]).unwrap(), changed);
        // Read from an earlier file: carries over build, keeps old lead and
        // the rounds untouched, and the gate has the team's rounds.
        let (lenient, aside) = test_read_lenient(std::slice::from_ref(&entry));
        assert!(aside.is_empty());
        assert_eq!(lenient[0].build.as_deref(), Some(DEVELOPER));
        assert_eq!(lenient[0].lead.as_ref().unwrap().agent, None);
        assert!(lenient[0].lead.as_ref().unwrap().models.is_empty());
        assert_eq!(
            serde_json::to_value(&lenient[0]).unwrap()["lead"],
            json!({ "harness": "nowhere", "model": "two words" })
        );
        assert_eq!(
            serde_json::to_value(&lenient[0]).unwrap()["gates"],
            entry["gates"]
        );
        assert_eq!(lenient[0].rounds_of(&lenient[0].gates[0]), ROUNDS);
    }

    #[test]
    fn a_gates_own_rounds_come_before_its_teams_and_those_before_three() {
        let mut team = shipped()[1].clone();
        assert_eq!(team.rounds(), 3);
        assert!(team.gates.iter().all(|gate| team.rounds_of(gate) == 3));
        team.rounds = Some(json!(5));
        team.gates[3].rounds = Some(json!(1));
        assert_eq!(team.rounds(), 5);
        assert_eq!(team.rounds_of(&team.gates[0]), 5);
        assert_eq!(team.rounds_of(&team.gates[3]), 1);
        // Written as set, and read back the same.
        let written = serde_json::to_value(&team).unwrap();
        assert_eq!(written["rounds"], json!(5));
        assert_eq!(written["gates"][3]["rounds"], json!(1));
        assert!(written["gates"][0].get("rounds").is_none());
        assert_eq!(test_read(&json!([written])).unwrap()[0], team);
        // Unset, nothing is written.
        assert!(serde_json::to_value(&shipped()[1])
            .unwrap()
            .get("rounds")
            .is_none());
    }

    #[test]
    fn rounds_go_from_one_to_ten() {
        let with = |team_rounds: Value, gate_rounds: Option<Value>| {
            let mut team = shipped()[0].clone();
            team.rounds = Some(team_rounds);
            team.gates[0].rounds = gate_rounds;
            test_read(&json!([team]))
        };
        assert!(with(json!(1), Some(json!(10))).is_ok());
        assert_eq!(
            with(json!(0), None).unwrap_err(),
            "approvals in Solo with a review wait for you after 1 to 10 rounds"
        );
        assert!(with(json!(11), None).is_err());
        assert!(with(json!(2.5), None).is_err());
        assert!(with(json!("3"), None).is_err());
        assert_eq!(
            with(json!(3), Some(json!(11))).unwrap_err(),
            "Reviewer's approval in Solo with a review waits for you after 1 to 10 rounds"
        );
        // From the file, a value out of range sets nothing aside and is not
        // used; an earlier team without rounds reads as three.
        let mut odd = serde_json::to_value(&shipped()[0]).unwrap();
        odd["rounds"] = json!(40);
        let (teams, aside) = test_read_lenient(&[odd.clone()]);
        assert!(aside.is_empty());
        assert_eq!(teams[0].rounds(), ROUNDS);
        assert_eq!(serde_json::to_value(&teams[0]).unwrap(), odd);
        // A team the change leaves as it was keeps its value.
        let before = teams.clone();
        assert!(test_read_with_before(&json!([odd]), &before).is_ok());
    }

    #[test]
    fn the_editor_says_what_is_wrong_with_rounds() {
        let mut draft = serde_json::to_value(&shipped()[0]).unwrap();
        draft["name"] = json!("Mine");
        draft["rounds"] = json!(0);
        draft["gates"][0]["rounds"] = json!(12);
        let said: Vec<String> = test_check_draft(&draft, &[], &[], Vec::new)
            .into_iter()
            .filter(|problem| !problem.quiet)
            .map(|problem| problem.text)
            .collect();
        assert_eq!(
            said,
            [
                "Approvals in Mine wait for you after 1 to 10 rounds.",
                "Reviewer's approval in Mine waits for you after 1 to 10 rounds."
            ]
        );
    }

    #[test]
    fn a_workflows_review_limit_becomes_rounds_that_ask_after_as_many_reviews() {
        let review = |limit: u32| json!({ "kind": "review", "name": format!("Look {limit}"), "models": [], "reviewerApproves": true, "orchestratorAgrees": false, "backTo": "Build", "limit": limit });
        let rounds = |limits: &[u32]| {
            let mut steps =
                vec![json!({ "kind": "work", "name": "Build", "models": [], "parallel": 1 })];
            steps.extend(limits.iter().map(|limit| review(*limit)));
            let stored = json!({ "list": [{ "name": "Mine", "orchestrator": { "agent": "claude-code", "model": "opus" }, "startOnly": false, "steps": steps }], "default": "Mine", "overrides": {} });
            let team = from_workflow(&workflow::test_read(&stored).unwrap().list[0]);
            (
                team.rounds.clone(),
                team.rounds_of(
                    team.gates
                        .first()
                        .unwrap_or(&gate(REVIEWER, When::Change, None)),
                ),
            )
        };
        // A review that sends work back L times runs L + 1 times unasked.
        assert_eq!(rounds(&[1]), (Some(json!(2)), 2));
        assert_eq!(
            rounds(&[2]),
            (None, 3),
            "three is the default and is not written"
        );
        assert_eq!(rounds(&[3]), (Some(json!(4)), 4));
        assert_eq!(rounds(&[5]), (Some(json!(6)), 6));
        assert_eq!(rounds(&[10]), (Some(json!(10)), 10), "at most ten");
        // Of several reviews, the largest.
        assert_eq!(rounds(&[2, 5, 1]), (Some(json!(6)), 6));
        // No review, no rounds.
        assert_eq!(rounds(&[]).0, None);
    }

    #[test]
    fn the_lead_is_told_a_gates_own_rounds() {
        let mut team = shipped()[1].clone();
        let told = lead_instructions(&team);
        assert!(told.contains("A gate that asked for changes 3 times on the plan"));
        assert!(!told.contains("as many as its line says"));
        team.rounds = Some(json!(1));
        team.gates[3].rounds = Some(json!(5));
        let told = lead_instructions(&team);
        assert!(told.contains("\"Reviewer\" approves the change, before it is handed over. It waits for the user once it asked for changes 5 times."));
        assert!(
            told.contains("\"Security reviewer\" approves the change, before it is handed over.\n")
        );
        assert!(told.contains(
            "A gate that asked for changes once, or as many as its line says, on the plan"
        ));
    }

    #[test]
    fn earlier_teams_carry_over_start_only_into_build_on_read() {
        let list = vec![
            // Missing startOnly: first member that may change files builds.
            json!({
                "name": "Missing",
                "members": [{ "agent": "Researcher" }, { "agent": "Developer" }, { "agent": "Tester" }],
                "gates": [{ "who": "Researcher", "when": "plan" }]
            }),
            // Explicit startOnly: true carries over the same way, and drops startOnly.
            json!({
                "name": "True",
                "members": [{ "agent": "Reviewer" }, { "agent": "Tester" }],
                "gates": [],
                "startOnly": true
            }),
            // startOnly: false leaves build to the lead, and drops startOnly.
            json!({
                "name": "False",
                "members": [{ "agent": "Developer" }, { "agent": "Reviewer" }],
                "gates": [],
                "startOnly": false
            }),
            // No writable member leaves build to the lead.
            json!({
                "name": "ReadOnlyMembers",
                "members": [{ "agent": "Researcher" }, { "agent": "Reviewer" }],
                "gates": []
            }),
        ];
        let (teams, aside) = test_read_lenient(&list);
        assert!(aside.is_empty(), "{aside:?}");
        assert_eq!(teams[0].build.as_deref(), Some("Developer"));
        assert_eq!(teams[1].build.as_deref(), Some("Tester"));
        assert!(!teams[1].later.contains_key("startOnly"));
        assert_eq!(teams[2].build, None);
        assert!(!teams[2].later.contains_key("startOnly"));
        assert_eq!(teams[3].build, None);

        // A user-changed shipped agent that only reads is skipped during carry-over.
        let own = crate::agents::test_read(&json!([
            { "shipped": "Developer", "title": "Developer", "description": "Read only.", "readsOnly": true }
        ]))
        .unwrap();
        let (teams, aside) =
            read_lenient_with(&crate::adapter::Registry::default(), &list[..1], &own, true);
        assert!(aside.is_empty());
        assert_eq!(teams[0].build.as_deref(), Some("Tester"));

        // for_file writes startOnly: false when no builder is named, so
        // reading the file back keeps build unset even with writable members.
        let with_tester = team("Lead builds", None, &["Tester", REVIEWER], vec![]);
        let stored = for_file(&with_tester);
        assert_eq!(stored["startOnly"], json!(false));
        let (round_trip, aside) = test_read_lenient(&[stored]);
        assert!(aside.is_empty());
        assert_eq!(round_trip, vec![with_tester]);
    }

    fn with(change: impl FnOnce(&mut Value)) -> Result<Vec<Team>, String> {
        let mut value = serde_json::to_value(shipped()).unwrap();
        change(&mut value);
        test_read(&value)
    }

    #[test]
    fn a_team_is_refused_when_it_breaks_a_rule() {
        let registry = crate::adapter::Registry::default();
        assert!(with(|v| v[0]["name"] = json!(" ")).is_err());
        assert!(with(|v| v[0]["members"] = json!([])).is_err());
        assert!(with(|v| v[2]["name"] = json!("ship WITH checks"))
            .unwrap_err()
            .contains("already a team"));
        assert!(with(|v| v[2]["gates"][0]["who"] = json!("Tester"))
            .unwrap_err()
            .contains("not one of its agents"));
        assert!(with(|v| v[2]["gates"][0]["when"] = json!("done")).is_err());
        assert!(with(|v| v[2]["members"][1]["agent"] = json!("developer"))
            .unwrap_err()
            .contains("twice"));
        assert!(with(|v| v[2]["gates"][0]["touches"] = json!([])).is_err());
        assert!(with(|v| v[2]["gates"][0]["touches"] = json!(["/etc/**"])).is_err());
        assert!(with(
            |v| v[2]["members"][0]["models"] = json!([{ "harness": "gpt", "model": "x" }])
        )
        .unwrap_err()
        .contains(&format!(
            "which is one of {}",
            registry.heard_ids().join(", ")
        )));
        // A member runs on a harness whose turns are heard, as a workflow's
        // steps do, which Antigravity CLI's are off Windows.
        assert_eq!(
            with(|v| v[2]["members"][0]["models"] =
                json!([{ "harness": "antigravity", "model": "gemini-4-neon" }]))
            .is_ok(),
            !cfg!(windows)
        );
        assert!(with(|v| v[2]["gates"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "who": "Reviewer", "when": "change" })))
        .unwrap_err()
        .contains("twice"));
        // plan and build must name members.
        assert!(with(|v| v[2]["plan"] = json!("Researcher"))
            .unwrap_err()
            .contains("not one of its agents"));
        assert!(with(|v| v[2]["build"] = json!("Tester"))
            .unwrap_err()
            .contains("not one of its agents"));
        // A builder that only reads is refused.
        assert!(with(|v| v[2]["build"] = json!("Reviewer"))
            .unwrap_err()
            .contains("only reads"));
        // A read-only lead with no build is refused, and allowed with a builder.
        assert!(with(|v| v[0]["lead"] = json!({ "agent": "Researcher" }))
            .unwrap_err()
            .contains("only reads"));
        assert!(with(|v| v[2]["lead"] = json!({ "agent": "Researcher" })).is_ok());
        // Lead models follow the same rules as member models.
        assert!(with(|v| v[0]["lead"] = json!({ "agent": " " })).is_err());
        assert!(
            with(|v| v[0]["lead"] = json!({ "models": [{ "harness": "gpt", "model": "x" }] }))
                .is_err()
        );
        assert!(with(|v| v[0]["lead"] = json!({ "models": [
            { "harness": "claude-code", "model": "opus" },
            { "harness": "claude-code", "model": "opus" }
        ] }))
        .unwrap_err()
        .contains("twice"));
    }

    #[test]
    fn a_team_that_does_not_read_is_set_aside_and_the_rest_are_used() {
        let list = vec![
            json!({ "name": "Broken", "members": "none" }),
            serde_json::to_value(&shipped()[2]).unwrap(),
            serde_json::to_value(&shipped()[2]).unwrap(),
        ];
        let (teams, aside) = test_read_lenient(&list);
        assert_eq!(teams.len(), 1);
        assert_eq!(aside.len(), 2);
        assert_eq!(aside[0].at, 0);
        assert_eq!(aside[0].name, "Broken");
        assert_eq!(aside[1].at, 2);
        assert!(aside[1].reason.contains("already a team"));
    }

    /// The workflows a version before teams wrote by default: Build and
    /// review, and Direct, as the file holds them.
    fn stored_defaults() -> Value {
        json!({
            "list": [
                {
                    "name": "Build and review",
                    "orchestrator": { "agent": "claude-code", "model": "fable" },
                    "steps": [
                        { "kind": "work", "name": "Work", "models": [{ "agent": "claude-code", "model": "sonnet" }], "parallel": 1 },
                        { "kind": "review", "name": "Review", "models": [{ "agent": "claude-code", "model": "opus" }], "reviewerApproves": true, "orchestratorAgrees": true, "backTo": "Work", "limit": 3 }
                    ]
                },
                {
                    "name": "Direct",
                    "orchestrator": { "agent": "claude-code", "model": "fable" },
                    "steps": [{ "kind": "work", "name": "Work", "models": [], "parallel": 8 }]
                }
            ],
            "default": null,
            "overrides": {}
        })
    }

    #[test]
    fn a_workflow_the_user_changed_becomes_a_team_beside_the_shipped_teams() {
        let mut stored = stored_defaults();
        stored["list"][0]["name"] = json!("My build");
        stored["list"][1]["name"] = json!("My direct");
        let teams = test_from_workflows(&workflow::test_read(&stored).unwrap());
        let names: Vec<&str> = teams.iter().map(|team| team.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "My build",
                "My direct",
                SOLO_WITH_A_REVIEW,
                SHIP_WITH_CHECKS,
                QUICK_FIX
            ]
        );
        assert_eq!(
            serde_json::to_value(&teams[0]).unwrap(),
            json!({
                "name": "My build",
                "build": "Developer",
                "members": [
                    { "agent": "Developer", "models": [{ "harness": "claude-code", "model": "sonnet" }] },
                    { "agent": "Reviewer", "models": [{ "harness": "claude-code", "model": "opus" }] }
                ],
                "gates": [{ "who": "Reviewer", "when": "change" }],
                "rounds": 4
            })
        );
        // Direct has no gate and lets any model run; its eight at once and
        // the orchestrator's model are not carried over.
        assert_eq!(
            serde_json::to_value(&teams[1]).unwrap(),
            json!({
                "name": "My direct",
                "build": "Developer",
                "members": [{ "agent": "Developer" }],
                "gates": []
            })
        );
        for team in &teams {
            test_check_team(team).unwrap();
        }
    }

    #[test]
    fn a_workflow_of_the_users_own_keeps_what_it_set() {
        let stored = json!({
            "list": [{
                "name": "Careful",
                "orchestrator": { "agent": "codex", "model": "gpt-5.5" },
                "startOnly": false,
                "steps": [
                    { "kind": "work", "name": "Build", "models": [{ "agent": "codex", "model": "gpt-5.5" }, { "agent": "claude-code", "model": "sonnet" }], "parallel": 2 },
                    { "kind": "review", "name": "First look", "models": [{ "agent": "claude-code", "model": "opus" }], "reviewerApproves": true, "orchestratorAgrees": false, "backTo": "Build", "limit": 5 },
                    { "kind": "work", "name": "Polish", "models": [{ "agent": "claude-code", "model": "sonnet" }], "parallel": 4 },
                    { "kind": "review", "name": "Last look", "models": [{ "agent": "codex", "model": "default" }], "reviewerApproves": false, "orchestratorAgrees": true, "backTo": "Polish", "limit": 2 }
                ]
            }],
            "default": "Careful",
            "overrides": { "/Users/someone/project": "Careful" }
        });
        let teams = test_from_workflows(&workflow::test_read(&stored).unwrap());
        assert_eq!(teams.len(), 4);
        assert_eq!(
            serde_json::to_value(&teams[0]).unwrap(),
            json!({
                "name": "Careful",
                "members": [
                    { "agent": "Developer", "models": [{ "harness": "codex", "model": "gpt-5.5" }, { "harness": "claude-code", "model": "sonnet" }] },
                    { "agent": "Reviewer", "models": [{ "harness": "claude-code", "model": "opus" }, { "harness": "codex", "model": "default" }] }
                ],
                "gates": [{ "who": "Reviewer", "when": "change" }],
                "rounds": 6
            })
        );
        // A step that allows any model makes the member allow any.
        let mut any = stored.clone();
        any["list"][0]["steps"][2]["models"] = json!([]);
        let teams = test_from_workflows(&workflow::test_read(&any).unwrap());
        assert!(teams[0].members[0].models.is_empty());
    }

    #[test]
    fn a_workflow_named_like_a_shipped_team_keeps_the_name() {
        let mut stored = stored_defaults();
        stored["list"][1]["name"] = json!("quick fix");
        let teams = test_from_workflows(&workflow::test_read(&stored).unwrap());
        let names: Vec<&str> = teams.iter().map(|team| team.name.as_str()).collect();
        assert_eq!(names, ["quick fix", SOLO_WITH_A_REVIEW, SHIP_WITH_CHECKS]);
    }

    #[test]
    fn a_full_list_of_workflows_leaves_no_room_for_the_shipped_teams() {
        let mut stored = stored_defaults();
        let one = stored["list"][1].clone();
        let list: Vec<Value> = (0..MOST_TEAMS)
            .map(|at| {
                let mut each = one.clone();
                each["name"] = json!(format!("Flow {at}"));
                each
            })
            .collect();
        stored["list"] = Value::from(list);
        let teams = test_from_workflows(&workflow::test_read(&stored).unwrap());
        assert_eq!(teams.len(), MOST_TEAMS);
        assert!(!teams.iter().any(|team| team.name == QUICK_FIX));
    }

    #[test]
    fn a_gate_on_paths_holds_for_the_paths_it_names() {
        let globs = vec!["infra/**".to_string()];
        assert!(touches(&globs, &["infra/main.tf".into()]));
        assert!(touches(&globs, &["infra/modules/net/vpc.tf".into()]));
        assert!(!touches(&globs, &["src/infra.rs".into()]));
        assert!(!touches(&globs, &[]));
        let rust = vec!["*.rs".to_string()];
        assert!(touches(&rust, &["main.rs".into()]));
        assert!(!touches(&rust, &["src/main.rs".into()]));
        let deep = vec!["**/*.tf".to_string(), "docs/?.md".to_string()];
        assert!(touches(&deep, &["main.tf".into()]));
        assert!(touches(&deep, &["a/b/c.tf".into()]));
        assert!(touches(&deep, &["docs/a.md".into()]));
        assert!(!touches(&deep, &["docs/ab.md".into(), "main.tfx".into()]));
        // Many parts of `**` against a deep path answer at once.
        let many = vec![format!("{}x", "**/".repeat(100))];
        let path = vec!["a/".repeat(100) + "y"];
        assert!(!touches(&many, &path));
    }

    #[test]
    fn a_folder_a_plan_names_holds_for_the_globs_inside_it() {
        let globs = |list: &[&str]| -> Vec<String> { list.iter().map(|g| g.to_string()).collect() };
        let paths = |list: &[&str]| -> Vec<String> { list.iter().map(|p| p.to_string()).collect() };
        assert!(plan_touches(&globs(&["infra/**"]), &paths(&["infra"])));
        assert!(plan_touches(&globs(&["infra/*.tf"]), &paths(&["infra"])));
        assert!(plan_touches(&globs(&["**/*.rs"]), &paths(&["src"])));
        assert!(plan_touches(
            &globs(&["src/**/auth/*"]),
            &paths(&["src/app"])
        ));
        assert!(plan_touches(
            &globs(&["infra/**"]),
            &paths(&["infra/main.tf"])
        ));
        assert!(!plan_touches(&globs(&["infra/**"]), &paths(&["docs"])));
        assert!(!plan_touches(
            &globs(&["infra/*.tf"]),
            &paths(&["infra/modules/x"])
        ));
        assert!(plan_touches(
            &globs(&["src/*.rs"]),
            &paths(&["src/main.rs"])
        ));
        assert!(!touches(&globs(&["infra/**"]), &paths(&["infra"])));
    }

    #[test]
    fn a_glob_ending_in_two_stars_holds_for_what_is_inside_and_not_the_name() {
        let globs = vec!["infra/**".to_string()];
        assert!(!touches(&globs, &["infra".into()]));
        assert!(touches(&globs, &["infra/a".into()]));
        let within = ["a/**/b".to_string(), "**".to_string()];
        assert!(touches(&within[..1], &["a/b".into()]));
        assert!(touches(&within[..1], &["a/x/y/b".into()]));
        assert!(touches(&within[1..], &["top.md".into()]));
    }

    #[test]
    fn a_glob_that_could_match_no_path_is_refused() {
        for bad in [
            "./infra/**",
            "/infra/**",
            "infra/",
            "infra//main.tf",
            "../infra",
            "a/./b",
            " ",
        ] {
            let refused = with(|team| team[0]["gates"][0]["touches"] = json!([bad]));
            assert!(refused.is_err(), "{bad:?} was let through");
        }
        with(|team| team[0]["gates"][0]["touches"] = json!(["infra/**", "*.tf"])).unwrap();
    }

    #[test]
    fn a_workflow_equal_to_a_shipped_one_makes_no_team() {
        let teams = test_from_workflows(&Workflows::default());
        let names: Vec<&str> = teams.iter().map(|team| team.name.as_str()).collect();
        assert_eq!(names, [SOLO_WITH_A_REVIEW, SHIP_WITH_CHECKS, QUICK_FIX]);
        // The stock workflows as an earlier version writes them read the same.
        let teams = test_from_workflows(&workflow::test_read(&stored_defaults()).unwrap());
        let names: Vec<&str> = teams.iter().map(|team| team.name.as_str()).collect();
        assert_eq!(names, [SOLO_WITH_A_REVIEW, SHIP_WITH_CHECKS, QUICK_FIX]);
        // One the user changed becomes a team.
        let mut changed = stored_defaults();
        changed["list"][0]["steps"][1]["limit"] = json!(4);
        let teams = test_from_workflows(&workflow::test_read(&changed).unwrap());
        let names: Vec<&str> = teams.iter().map(|team| team.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Build and review",
                SOLO_WITH_A_REVIEW,
                SHIP_WITH_CHECKS,
                QUICK_FIX
            ]
        );
    }

    #[test]
    fn a_draft_is_given_every_problem_it_has_the_one_that_matters_most_first() {
        let others = shipped();
        let draft = json!({
            "name": "quick fix",
            "members": [],
            "gates": [{ "who": "Reviewer", "when": "change", "touches": ["nothing/**", "src/**", "nothing/**"] }]
        });
        let files = vec![
            vec!["src/main.rs".to_string()],
            vec!["docs/a.md".to_string()],
        ];
        let problems = test_check_draft(&draft, &others, &[], || files.clone());
        let texts: Vec<&str> = problems.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "There is already a team called quick fix.",
                "Quick fix needs at least one agent.",
                "An approval in quick fix waits for \"Reviewer\", which is not one of its agents.",
                "No file in the open projects matches nothing/** yet.",
            ]
        );
        let quiet: Vec<bool> = problems.iter().map(|p| p.quiet).collect();
        assert_eq!(quiet, [false, false, false, true]);
        // With no project to check against, no path is hinted at.
        assert!(test_check_draft(&draft, &others, &[], Vec::new)
            .iter()
            .all(|p| !p.quiet));
        // With no path that will do, no project's files are listed.
        let unlisted = |draft: Value| {
            test_check_draft(&draft, &others, &[], || panic!("the files were listed"));
        };
        unlisted(
            json!({ "name": "Plain", "members": [{ "agent": "Reviewer" }],
            "gates": [{ "who": "Reviewer", "when": "change" }] }),
        );
        unlisted(json!({ "name": "Odd", "members": [{ "agent": "Reviewer" }],
            "gates": [{ "who": "Reviewer", "when": "change", "touches": ["../up"] }] }));

        let named = |name: &str| {
            test_check_draft(
                &json!({ "name": name, "members": [{ "agent": "Developer" }] }),
                &others,
                &[],
                Vec::new,
            )
        };
        assert_eq!(named(" ")[0].text, "A team needs a name.");
        assert_eq!(
            named(&"x".repeat(41))[0].text,
            "A team's name is 40 characters at most."
        );
        assert!(named("Quote \" team")[0]
            .text
            .contains("no quotation marks"));
        assert!(named("Tab\tteam")[0].text.contains("nothing unprintable"));
        assert!(named("Fine").is_empty());
        // A new team past the most there may be is refused.
        let full: Vec<Team> = (0..MOST_TEAMS)
            .map(|at| team(&format!("Team {at}"), Some(DEVELOPER), &[DEVELOPER], vec![]))
            .collect();
        let more = test_check_draft(
            &json!({ "name": "One more", "members": [{ "agent": "Developer" }] }),
            &full,
            &[],
            Vec::new,
        );
        assert_eq!(more[0].text, "The settings hold 16 teams at most.");
        // What is not a team at all says only that.
        assert_eq!(test_check_draft(&json!(3), &others, &[], Vec::new).len(), 1);
        // A team's name with a quotation mark is refused in the file too.
        assert!(with(|v| v[0]["name"] = json!("Say \"hi\"")).is_err());
        assert!(with(|v| v[2]["gates"][0]["touches"] = json!(["a`b"])).is_err());
    }

    #[test]
    fn check_draft_refuses_read_only_builder_and_hints_on_self_approval() {
        let own = crate::agents::test_read(&json!([
            { "title": "Auditor", "description": "Audits.", "readsOnly": true }
        ]))
        .unwrap();
        // Read-only lead with no build is refused (both shipped and user's own).
        let ro_lead = test_check_draft(
            &json!({
                "name": "Bad lead",
                "lead": { "agent": "Auditor" },
                "members": [{ "agent": "Developer" }],
                "gates": []
            }),
            &[],
            &own,
            Vec::new,
        );
        assert_eq!(ro_lead.len(), 1);
        assert!(!ro_lead[0].quiet);
        assert!(ro_lead[0].text.contains("Auditor") && ro_lead[0].text.contains("only reads"));
        // Read-only builder is refused.
        let ro_build = test_check_draft(
            &json!({
                "name": "Bad build",
                "build": "Auditor",
                "members": [{ "agent": "Auditor" }],
                "gates": []
            }),
            &[],
            &own,
            Vec::new,
        );
        assert_eq!(ro_build.len(), 1);
        assert!(!ro_build[0].quiet);
        assert!(ro_build[0].text.contains("only reads"));
        // Approver who also plans or builds is allowed, with quiet problems.
        let self_ok = test_check_draft(
            &json!({
                "name": "Own check",
                "plan": "Researcher",
                "build": "Developer",
                "members": [{ "agent": "Researcher" }, { "agent": "Developer" }],
                "gates": [
                    { "who": "Researcher", "when": "plan" },
                    { "who": "Developer", "when": "change" }
                ]
            }),
            &[],
            &own,
            Vec::new,
        );
        assert_eq!(
            self_ok,
            vec![
                Problem {
                    text: "Researcher both plans and approves the plan.".into(),
                    quiet: true,
                    step: Some(FlowStep::Plan),
                },
                Problem {
                    text: "Developer both builds and approves the change.".into(),
                    quiet: true,
                    step: Some(FlowStep::Build),
                },
            ]
        );
        // Same when the lead runs as the agent that also approves.
        let lead_self = test_check_draft(
            &json!({
                "name": "Lead own",
                "lead": { "agent": "Developer" },
                "members": [{ "agent": "Developer" }],
                "gates": [
                    { "who": "Developer", "when": "plan" },
                    { "who": "Developer", "when": "change" }
                ]
            }),
            &[],
            &own,
            Vec::new,
        );
        assert!(lead_self.iter().all(|p| p.quiet) && lead_self.len() == 2);
    }

    #[test]
    fn a_team_naming_an_agent_that_came_to_only_read_stays_in_use() {
        let own = crate::agents::test_read(&json!([
            { "shipped": "Developer", "title": "Developer", "description": "Read only.", "readsOnly": true }
        ]))
        .unwrap();
        let registry = crate::adapter::Registry::default();
        let list: Vec<Value> = shipped()
            .iter()
            .map(|team| serde_json::to_value(team).unwrap())
            .collect();
        // Read from the file: every team is kept.
        let (teams, aside) = read_lenient_with(&registry, &list, &own, true);
        assert!(aside.is_empty(), "{aside:?}");
        assert_eq!(teams, shipped());
        // A change leaving the teams as they were takes them; one that
        // changes a team naming the read-only builder is refused.
        assert_eq!(
            read_with(&registry, &Value::from(list.clone()), &own, &teams).unwrap(),
            shipped()
        );
        let mut changed = list.clone();
        changed[2]["gates"] = json!([]);
        assert!(read_with(&registry, &Value::from(changed), &own, &teams)
            .unwrap_err()
            .contains("Developer only reads and cannot build"));
        // A run's check and a gate added during it do not ask who reads.
        let mut writable_reviewer = shipped().remove(2);
        writable_reviewer.build = Some(REVIEWER.into());
        check_team(&registry, &writable_reviewer).unwrap();
    }

    /// The shipped teams as the window offers them to add, in its own
    /// order.
    const SHIPPED_TEAMS: &str = include_str!("../../../../tests/fixtures/shipped-teams.json");

    #[test]
    fn the_shipped_teams_are_the_ones_the_window_offers() {
        let by_name = |teams: Value| -> Vec<Value> {
            let mut teams = teams.as_array().unwrap().clone();
            teams.sort_by_key(|team| team["name"].as_str().unwrap_or_default().to_string());
            teams
        };
        let offered = by_name(serde_json::from_str(SHIPPED_TEAMS).unwrap());
        assert_eq!(by_name(serde_json::to_value(shipped()).unwrap()), offered);
    }

    #[test]
    fn a_problem_about_who_plans_or_builds_names_its_step() {
        let steps = |draft: Value| -> Vec<(Option<FlowStep>, bool)> {
            test_check_draft(&draft, &[], &[], Vec::new)
                .into_iter()
                .map(|problem| (problem.step, problem.quiet))
                .collect()
        };
        // A lead that only reads, leaving the build to itself.
        assert_eq!(
            steps(json!({
                "name": "Readers lead",
                "lead": { "agent": "Researcher" },
                "members": [{ "agent": "Developer" }],
                "gates": []
            })),
            vec![(Some(FlowStep::Build), false)]
        );
        // A builder that only reads, a planner that is no member, and a
        // gate whose agent is none: the last is about no step.
        assert_eq!(
            steps(json!({
                "name": "Mixed up",
                "plan": "Tester",
                "build": "Reviewer",
                "members": [{ "agent": "Reviewer" }, { "agent": "Developer" }],
                "gates": [{ "who": "Nobody", "when": "change" }]
            })),
            vec![
                (Some(FlowStep::Plan), false),
                (Some(FlowStep::Build), false),
                (None, false)
            ]
        );
        let said = serde_json::to_value(Problem {
            text: "x".into(),
            quiet: true,
            step: Some(FlowStep::Build),
        })
        .unwrap();
        assert_eq!(said, json!({ "text": "x", "quiet": true, "step": "build" }));
        let none = serde_json::to_value(Problem {
            text: "x".into(),
            quiet: true,
            step: None,
        })
        .unwrap();
        assert_eq!(none, json!({ "text": "x", "quiet": true }));
    }

    #[test]
    fn a_team_where_only_the_lead_can_build_gets_a_quiet_hint() {
        let hint = "The lead builds: no other agent of the team can change files.";
        let texts = |draft: Value, own: &[Agent]| -> Vec<Problem> {
            test_check_draft(&draft, &[], own, Vec::new)
        };
        let readers = json!({ "name": "Readers", "members": [{ "agent": "Researcher" }, { "agent": "Reviewer" }] });
        assert_eq!(
            texts(readers.clone(), &[]),
            vec![Problem {
                text: hint.into(),
                quiet: true,
                step: Some(FlowStep::Build),
            }]
        );
        // A member that may change files, or a builder, leaves no hint.
        assert!(texts(
            json!({ "name": "Mixed", "members": [{ "agent": "Reviewer" }, { "agent": "Tester" }] }),
            &[]
        )
        .is_empty());
        assert!(texts(
            json!({ "name": "Built", "build": "Tester", "members": [{ "agent": "Tester" }] }),
            &[]
        )
        .is_empty());
        // The user's agents are asked: a Reviewer made writable can build.
        let own = crate::agents::test_read(&json!([
            { "shipped": "Reviewer", "title": "Reviewer", "description": "Writes.", "readsOnly": false }
        ]))
        .unwrap();
        assert!(texts(readers, &own).is_empty());
    }

    #[test]
    fn a_team_is_written_the_same_whichever_version_wrote_it() {
        let delegating = json!({
            "name": "Quick fix",
            "members": [{ "agent": "Developer" }, { "agent": "Reviewer" }],
            "gates": [{ "who": "Reviewer", "when": "change" }]
        });
        let mut quick = serde_json::to_value(&shipped()[2]).unwrap();
        assert_eq!(as_written(&delegating, &[]), quick);
        assert_eq!(as_written(&quick, &[]), quick);
        quick["startOnly"] = json!(true);
        assert_eq!(as_written(&quick, &[]), as_written(&delegating, &[]));
        let lead_builds = json!({
            "name": "Solo",
            "members": [{ "agent": "Tester" }],
            "gates": [],
            "startOnly": false
        });
        assert_eq!(as_written(&lead_builds, &[]), lead_builds);
        assert_eq!(as_written(&json!("not a team"), &[]), json!("not a team"));
    }

    #[test]
    fn names_and_paths_told_to_the_lead_cannot_run_into_the_line() {
        let mut quick = shipped().remove(2);
        quick.members[1].agent = "The \"best\" reviewer".into();
        quick.gates[0].who = quick.members[1].agent.clone();
        quick.gates[0].touches = Some(vec!["a or b/**".into(), "src/**".into()]);
        let told = lead_instructions(&quick);
        assert!(
            told.contains("\"The \\\"best\\\" reviewer\", on the model its agent names."),
            "{told}"
        );
        assert!(
            told.contains("when it touches `a or b/**` or `src/**`."),
            "{told}"
        );
    }
}
