//! Every registered harness, held to the contract.
//!
//! Each test takes every harness the registry holds and checks it the same
//! way: its description holds together, its caps say what parts it has,
//! its start and resume build a command, and a conversation of it opens and
//! ends a turn against a stand-in. A harness added to the registry is held
//! to all of it with no test written for it. One that speaks the Agent
//! Client Protocol is played by the ACP stand-in under its own program's
//! name; any other with a conversation needs a stand-in of its own, named in
//! [`stand_in`].

use std::collections::{BTreeSet, HashMap};
#[cfg(unix)]
use std::path::Path;

use crate::adapter::{Description, Harness, Registry};

/// Fails with every complaint at once, each naming its harness.
fn report(complaints: &[String]) {
    assert!(
        complaints.is_empty(),
        "harnesses that do not keep the contract:\n{}",
        complaints.join("\n")
    );
}

/// Whether `items` has no two the same, for a list a description gives.
fn unique<'a>(items: impl IntoIterator<Item = &'a str>) -> bool {
    let mut seen = BTreeSet::new();
    items.into_iter().all(|item| seen.insert(item))
}

/// What does not hold together in a description of the harness `id`.
fn incoherent(id: &str, harness: &Description) -> Vec<String> {
    let mut out = Vec::new();
    let mut fail = |what: &str| out.push(format!("{id}: {what}"));
    let words = [
        ("product", &harness.product),
        ("name", &harness.name),
        ("binary", &harness.binary),
        ("default_dir", &harness.default_dir),
        ("setup.link", &harness.setup.link),
        ("sign_in.setup_command", &harness.sign_in.setup_command),
        ("sign_in.setup_hint", &harness.sign_in.setup_hint),
        ("sign_in.hint", &harness.sign_in.hint),
        ("sign_in.no_plan", &harness.sign_in.no_plan),
        ("sign_in.page", &harness.sign_in.page),
    ];
    for (field, word) in words {
        if word.trim().is_empty() {
            fail(&format!("{field} is empty"));
        }
    }

    let modes = || harness.modes.iter().map(|mode| mode.id.as_ref());
    if !unique(modes()) {
        fail(&format!(
            "its modes repeat an id: {:?}",
            modes().collect::<Vec<_>>()
        ));
    }
    let first: Vec<&str> = harness
        .modes
        .iter()
        .filter(|mode| mode.asks_first)
        .map(|mode| mode.id.as_ref())
        .collect();
    match first.as_slice() {
        [first] if harness.starts_in(first) && harness.keeps(first) => {}
        [first] => fail(&format!(
            "the mode a session begins in, {first}, is not one it starts in and keeps"
        )),
        _ => fail(&format!(
            "has {} modes a session begins in, not one: {first:?}",
            first.len()
        )),
    }
    for mode in harness.modes.iter() {
        if mode.label.trim().is_empty() {
            fail(&format!("mode {} has no label", mode.id));
        }
        if mode.standing > 5 {
            fail(&format!("mode {} stands past the scale", mode.id));
        }
        // A kept mode can edit and still asks somewhere.
        if mode.kept && !(1..5).contains(&mode.standing) {
            fail(&format!(
                "mode {} is kept and edits nothing or asks nothing",
                mode.id
            ));
        }
        // A mode kept as another is kept as one that is kept.
        if let Some(stored) = &mode.stored_as {
            if !mode.kept || !harness.keeps(&stored.mode) || harness.keeps(&mode.id) {
                fail(&format!(
                    "mode {} is kept as {}, which is not kept",
                    mode.id, stored.mode
                ));
            }
        }
    }

    let models = || harness.models.iter().map(|model| model.id.as_ref());
    if !unique(models()) {
        fail(&format!(
            "its models repeat an id: {:?}",
            models().collect::<Vec<_>>()
        ));
    }
    if harness
        .models
        .iter()
        .any(|model| model.id.trim().is_empty() || model.label.trim().is_empty())
    {
        fail("a model has no id or no label");
    }
    let tiers: Vec<u8> = harness
        .models
        .iter()
        .filter_map(|model| model.tier)
        .collect();
    if !tiers.windows(2).all(|pair| pair[0] < pair[1]) {
        fail(&format!(
            "its models' tiers are not in menu order: {tiers:?}"
        ));
    }
    if harness.caps.default_model_only && models().collect::<Vec<_>>() != ["default"] {
        fail("takes only its own default model and names others");
    }
    let efforts = || harness.efforts.iter().map(|effort| effort.as_ref());
    if !unique(efforts()) || efforts().any(|effort| effort.trim().is_empty()) {
        fail(&format!(
            "its efforts repeat or are empty: {:?}",
            efforts().collect::<Vec<_>>()
        ));
    }

    if let (Some(cold), Some(started)) = (
        harness.caps.cold_after_minutes,
        harness.caps.started_cold_after_minutes,
    ) {
        if started > cold {
            fail("a started conversation's cache outlasts any other's");
        }
    }
    out
}

/// What does not hold together in the descriptions of `registry`'s
/// harnesses.
fn descriptions(registry: &Registry) -> Vec<String> {
    let home = crate::scratch::Scratch::new("conformance-describe");
    let mut complaints = Vec::new();
    if !unique(registry.agent_ids()) {
        complaints.push(format!("ids repeat: {:?}", registry.agent_ids()));
    }
    for harness in registry.adapters() {
        let id = harness.id();
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            complaints.push(format!("{id:?}: an id is lowercase words joined by dashes"));
        }
        if harness.describe().id != id || registry.adapter_for(id).map(Harness::id) != Some(id) {
            complaints.push(format!("{id}: is not found by its own id"));
        }
        let plain = harness.describe().clone().with_sign_in_defaults();
        complaints.extend(incoherent(id, &plain));
        // Under a home, only its modes move with the user's settings.
        let at = harness.describe_at(Some(&home)).with_sign_in_defaults();
        complaints.extend(incoherent(&format!("{id} under a home"), &at));
        let without_modes = |description: &Description| {
            let mut value = serde_json::to_value(description).unwrap();
            value.as_object_mut().unwrap().remove("modes");
            value
        };
        if without_modes(&at) != without_modes(&plain) {
            complaints.push(format!(
                "{id}: under a home it says more than its modes differently"
            ));
        }
    }
    complaints
}

/// Where the caps of `registry`'s harnesses do not say the parts they have.
fn parts(registry: &Registry) -> Vec<String> {
    let mut complaints = Vec::new();
    for harness in registry.adapters() {
        let id = harness.id();
        let caps = harness.caps();
        let description = harness.describe();
        let mut check = |holds: bool, what: &str| {
            if !holds {
                complaints.push(format!("{id}: {what}"));
            }
        };
        let conversation = harness.integrated().is_some();
        let records = harness.records().is_some();
        check(
            caps.integrated == conversation,
            "integrated is not whether it has a conversation",
        );
        check(
            caps.lists_models == harness.models().is_some(),
            "lists_models is not whether it has models",
        );
        check(
            caps.has_profiles == harness.profiles().is_some(),
            "has_profiles is not whether it has profiles",
        );
        check(
            caps.carries == harness.carry().is_some(),
            "carries is not whether it has carry",
        );
        let native_goals = caps.goals == Some(crate::goals::GoalEngine::Native);
        check(
            native_goals == harness.goals().is_some(),
            "runs goals natively is not whether it has goals of its own",
        );
        check(
            caps.goals.is_none() || conversation,
            "takes a goal with no conversation",
        );
        check(
            !caps.goal_budget || native_goals,
            "has a goal budget with no goals of its own to keep it",
        );
        check(
            native_goals != description.goal_check.trim().is_empty(),
            "says how its goals are checked other than exactly when it runs its own",
        );
        check(
            harness.judge().is_some() == !description.judge_models.is_empty(),
            "judges goals is not whether it names small models to judge on",
        );
        check(
            !caps.heard || harness.installer().is_some(),
            "is heard with no installer to hear it by",
        );
        check(
            harness.takes_id() != caps.mints_own_id,
            "takes an id it says it mints",
        );
        check(
            !caps.reports_mode || caps.heard,
            "reports its mode through hooks it is not heard by",
        );
        check(!caps.acp || conversation, "speaks ACP with no conversation");
        for (cap, name) in [
            (caps.goes_back, "goes_back"),
            (caps.forks, "forks"),
            (caps.goes_on_after_limit, "goes_on_after_limit"),
            (caps.commands, "commands"),
            (caps.compacts_when_asked, "compacts_when_asked"),
            (caps.reviews, "reviews"),
            (caps.message_closes_questions, "message_closes_questions"),
            (caps.knows_subagents, "knows_subagents"),
            (caps.subagent_threads, "subagent_threads"),
        ] {
            check(
                !cap || conversation,
                &format!("{name} with no conversation"),
            );
        }
        for (cap, name) in [
            (caps.goes_on_from_notes, "goes_on_from_notes"),
            (caps.turn_models, "turn_models"),
            (caps.turn_usage, "turn_usage"),
        ] {
            check(!cap || records, &format!("{name} with no records"));
        }
        check(
            !caps.subagent_threads || (caps.knows_subagents && records),
            "has subagents of their own conversations it neither follows nor reads",
        );
        check(
            !caps.files_back || caps.goes_back,
            "puts files back with no going back",
        );
        check(
            !caps.forks_at_message || (caps.forks && caps.goes_back),
            "forks at a message it cannot go back to, or forks at a message and not at the end",
        );
        check(
            !caps.restarts_on_going_back || caps.goes_back || caps.goes_on_after_limit,
            "restarts on going back, which it never does",
        );
        check(
            !caps.terminal_effort || !description.efforts.is_empty() || harness.models().is_some(),
            "takes an effort in its terminal and names none",
        );
    }
    complaints
}

/// The id the suite gives a session, and the token that names it to Chord's
/// tools.
#[cfg(unix)]
const SESSION: &str = "0199aaaa-0000-7000-8000-00000000c0de";
#[cfg(unix)]
const TOKEN: &str = "conformance-token";

/// A terminal start or resume in `project` on the environment given, with
/// nothing asked of it beyond the mode and the model.
#[cfg(unix)]
fn launch_ctx<'a>(
    project: &'a Path,
    env: &'a HashMap<String, String>,
    mode: Option<&'a str>,
    model: Option<&'a str>,
    start: &'a crate::adapter::Start,
) -> crate::adapter::LaunchCtx<'a> {
    crate::adapter::LaunchCtx {
        project,
        env,
        session: Some(SESSION),
        token: Some(TOKEN),
        prompt: None,
        model,
        effort: None,
        mode,
        config_dir: None,
        orchestrator: false,
        instructions: None,
        start_only: false,
        server: None,
        wakes: false,
        start,
    }
}

/// The arguments and the program of a command a harness built.
#[cfg(unix)]
fn argv(surface: crate::adapter::Surface) -> (Vec<String>, portable_pty::CommandBuilder) {
    let crate::adapter::Surface::Pty(command) = surface;
    let args = command
        .get_argv()
        .iter()
        .map(|arg| arg.to_string_lossy().to_string())
        .collect();
    (args, command)
}

/// A model no harness names, as a harness that lists its models at run
/// time could list it.
#[cfg(unix)]
const LISTED_MODEL: &str = "conformance-listed-model";

/// A mode no harness offers.
#[cfg(unix)]
const NO_SUCH_MODE: &str = "no-such-mode";

/// Where `registry`'s harnesses build no command to start or resume, or one
/// that does not run their program on the session, in the mode and on the
/// model it was given.
#[cfg(unix)]
fn commands(registry: &Registry) -> Vec<String> {
    use crate::adapter::{LaunchCtx, StartCtx, Surface, SESSION_VAR};

    let mut complaints = Vec::new();
    for harness in registry.adapters() {
        let id = harness.id();
        let description = harness.describe();
        let dir = crate::scratch::Scratch::new(&format!("conformance-command-{id}"));
        let (home, project, bin) = (dir.join("home"), dir.join("project"), dir.join("bin"));
        for folder in [&home, &project, &bin] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let binary = bin.join(description.binary.as_ref());
        crate::executable::write(
            &binary,
            format!("#!/bin/sh\necho \"{} 0.2.5\"\n", description.binary),
        )
        .unwrap();
        let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
        if harness.detect(&vars).as_deref() != Some(binary.as_path()) {
            complaints.push(format!(
                "{id}: its program is not found on the PATH by its binary"
            ));
            continue;
        }
        let start_on = |model: Option<&str>| {
            harness.start(&StartCtx {
                home: Some(&home),
                project: &project,
                config_dir: None,
                vars: &vars,
                model,
                cache_ttl: None,
                compact_at: None,
                profile: None,
                afresh: false,
                wrap_up_at: None,
                agent: None,
            })
        };
        conversation_on_disk(harness, &home);
        let start = match start_on(None) {
            Ok(start) => start,
            Err(e) => {
                complaints.push(format!("{id}: a plain start is refused: {e}"));
                continue;
            }
        };
        type Build = fn(&dyn Harness, &LaunchCtx, &str) -> Result<Surface, String>;
        let ways: [(&str, Build, bool); 2] = [
            ("start", |h, ctx, s| h.launch(ctx, s), harness.takes_id()),
            ("resume", |h, ctx, s| h.resume(ctx, s), true),
        ];
        for (how, build, names_session) in ways {
            // The arguments of a command that runs its program on the
            // session in the project, or None after saying what is wrong.
            let built = |what: &str, ctx: &LaunchCtx, complaints: &mut Vec<String>| {
                let (args, command) = match build(harness, ctx, SESSION).map(argv) {
                    Ok(built) => built,
                    Err(e) => {
                        complaints.push(format!("{id}: its {what} is refused: {e}"));
                        return None;
                    }
                };
                if args.first().map(String::as_str) != Some(binary.to_str().unwrap()) {
                    complaints.push(format!(
                        "{id}: its {what} does not run its program: {args:?}"
                    ));
                }
                if command.get_cwd().map(Path::new) != Some(project.as_path()) {
                    complaints.push(format!("{id}: its {what} does not run in the project"));
                }
                if command.get_env(SESSION_VAR).and_then(|v| v.to_str()) != Some(TOKEN) {
                    complaints.push(format!(
                        "{id}: its {what} does not name the session to its tools"
                    ));
                }
                Some(args)
            };
            let Some(plain) = built(
                how,
                &launch_ctx(&project, &vars, None, None, &start),
                &mut complaints,
            ) else {
                continue;
            };
            if names_session && !plain.iter().any(|arg| arg.contains(SESSION)) {
                complaints.push(format!(
                    "{id}: its {how} does not name the session: {plain:?}"
                ));
            }

            // A model it names, or one it lists, reaches the command; the
            // one model of a harness that runs on its own default changes
            // nothing.
            let mut models: Vec<&str> = Vec::new();
            if description.caps.default_model_only {
                if let Some(own) = description.models.first() {
                    let started = start_on(Some(&own.id)).unwrap();
                    if let Some(args) = built(
                        &format!("{how} on {}", own.id),
                        &launch_ctx(&project, &vars, None, Some(&own.id), &started),
                        &mut complaints,
                    ) {
                        if args != plain {
                            complaints.push(format!(
                                "{id}: its {how} on its own default model is not a plain one: {args:?}"
                            ));
                        }
                    }
                }
            } else {
                models.extend(description.models.first().map(|model| model.id.as_ref()));
            }
            if harness.models().is_some() {
                models.push(LISTED_MODEL);
            }
            for model in models {
                let started = match start_on(Some(model)) {
                    Ok(started) => started,
                    Err(e) => {
                        complaints.push(format!("{id}: a start on {model} is refused: {e}"));
                        continue;
                    }
                };
                if let Some(args) = built(
                    &format!("{how} on {model}"),
                    &launch_ctx(&project, &vars, None, Some(model), &started),
                    &mut complaints,
                ) {
                    if !args.iter().any(|arg| arg.contains(model)) {
                        complaints.push(format!(
                            "{id}: its {how} does not take the model {model}: {args:?}"
                        ));
                    }
                }
            }

            // A mode reaches the command: one a session does not begin in
            // is not a plain start, and two that stand differently are not
            // the same. A mode it does not offer is refused.
            let mut by_mode: Vec<(&str, u8, Vec<String>)> = Vec::new();
            for mode in description.startable_modes() {
                let what = format!("{how} in {}", mode.id);
                let Some(args) = built(
                    &what,
                    &launch_ctx(&project, &vars, Some(&mode.id), None, &start),
                    &mut complaints,
                ) else {
                    continue;
                };
                if !mode.asks_first && args == plain {
                    complaints.push(format!("{id}: its {what} is a plain {how}"));
                }
                for (other, standing, built) in &by_mode {
                    if *standing != mode.standing && *built == args {
                        complaints.push(format!(
                            "{id}: its {what} is the same as in {other}, which stands differently"
                        ));
                    }
                }
                by_mode.push((&mode.id, mode.standing, args));
            }
            if build(
                harness,
                &launch_ctx(&project, &vars, Some(NO_SUCH_MODE), None, &start),
                SESSION,
            )
            .is_ok()
            {
                complaints.push(format!(
                    "{id}: its {how} is not refused in a mode it does not offer"
                ));
            }
        }
        let nowhere = HashMap::from([(
            "PATH".to_string(),
            dir.join("empty").to_string_lossy().to_string(),
        )]);
        if harness
            .launch(&launch_ctx(&project, &nowhere, None, None, &start), SESSION)
            .is_ok()
        {
            complaints.push(format!("{id}: starts with its program nowhere on the PATH"));
        }
    }
    complaints
}

/// What a conversation of the suite is given, for its stand-in to check
/// that it reached the agent. A stand-in ends at once where it did not.
#[cfg(unix)]
#[derive(Default)]
pub(crate) struct Given<'a> {
    /// The session it resumes, where it is resumed.
    pub resume: Option<&'a str>,
    /// The model it starts on, which the agent is told.
    pub model: Option<&'a str>,
    /// The model it is handed that the agent is not told: the harness's
    /// own default, where it runs on no other.
    pub unsaid: Option<&'a str>,
    /// The mode it starts in, which the agent is told.
    pub mode: Option<&'a str>,
}

/// What writes a stand-in for a harness's conversation into a folder under
/// the program's name, and gives the environment that finds it, to play a
/// conversation that ends at once where what it was `Given` did not reach
/// it.
#[cfg(unix)]
type StandIn = fn(&Path, &str, &Given) -> HashMap<String, String>;

/// The stand-in that plays a conversation of `harness`: the ACP one for a
/// harness that speaks ACP, and a harness's own for the others.
#[cfg(unix)]
fn stand_in(harness: &dyn Harness) -> Option<StandIn> {
    if harness.caps().acp {
        return Some(crate::acp::stand_in::one_turn);
    }
    match harness.id() {
        crate::claude_harness::ID => Some(crate::integrated::stand_in::one_turn),
        crate::codex_harness::ID => Some(crate::integrated::codex_stand_in::one_turn),
        _ => None,
    }
}

/// Lays the session's conversation under `home` for a harness that refuses
/// to resume a conversation it does not have on disk.
#[cfg(unix)]
fn conversation_on_disk(harness: &dyn Harness, home: &std::path::Path) {
    if harness.id() == crate::antigravity::ANTIGRAVITY_HARNESS.id {
        crate::antigravity::store_conversation(home, SESSION);
    }
}

/// How long a conversation of the suite is waited on for each thing it
/// does, long enough for a stand-in on a loaded machine.
#[cfg(unix)]
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(120);

/// Where a conversation of `registry`'s harnesses, played by the stand-in
/// `stand_ins` gives it, does not open and end a turn, started and resumed.
#[cfg(unix)]
fn conversations(
    registry: &Registry,
    stand_ins: fn(&dyn Harness) -> Option<StandIn>,
    patience: std::time::Duration,
) -> Vec<String> {
    let mut complaints = Vec::new();
    for harness in registry.adapters() {
        let id = harness.id();
        if harness.integrated().is_none() {
            continue;
        }
        let Some(stand_in) = stand_ins(harness) else {
            complaints.push(format!(
                "{id}: has a conversation and no stand-in to play it; give this suite one"
            ));
            continue;
        };
        // A start on a model it names, or one it lists, in a mode a session
        // does not begin in, then a resume and, where it runs on its own
        // default model alone, a start on that, each once the one before
        // went through.
        let description = harness.describe();
        let model = if description.caps.default_model_only {
            None
        } else {
            description.models.first().map(|model| model.id.as_ref())
        }
        .or_else(|| harness.models().map(|_| LISTED_MODEL));
        let mode = description
            .startable_modes()
            .find(|mode| !mode.asks_first)
            .map(|mode| mode.id.as_ref());
        let own = description
            .models
            .first()
            .filter(|_| description.caps.default_model_only)
            .map(|model| model.id.as_ref());
        let mut tries = vec![
            Given {
                model,
                mode,
                ..Given::default()
            },
            Given {
                resume: Some(SESSION),
                ..Given::default()
            },
        ];
        tries.extend(own.map(|own| Given {
            unsaid: Some(own),
            ..Given::default()
        }));
        for given in &tries {
            let went = conversation(registry, harness, stand_in, given, patience);
            if !went.is_empty() {
                complaints.extend(went);
                break;
            }
        }
    }
    complaints
}

/// What goes wrong in a conversation of `harness` played by `stand_in`,
/// started or resumed under the suite's session id as `given` says, that
/// opens, takes a message, ends its turn and is stopped.
#[cfg(unix)]
fn conversation(
    registry: &Registry,
    harness: &dyn Harness,
    stand_in: StandIn,
    given: &Given,
    patience: std::time::Duration,
) -> Vec<String> {
    use std::sync::Arc;
    use std::time::Duration;

    use crate::events::testing::{Recorder, Waits};
    use crate::integrated::{send, start, stop, Deadlines, Launch, Sessions, INTEGRATED_EVENT};

    let resume = given.resume.is_some();
    let model = given.model.or(given.unsaid);
    let mut who = harness.id().to_string();
    if resume {
        who.push_str(" resumed");
    }
    if let Some(model) = model {
        who.push_str(&format!(" on {model}"));
    }
    if let Some(mode) = given.mode {
        who.push_str(&format!(" in {mode}"));
    }
    let mut complaints = Vec::new();
    let protocol = harness.integrated().unwrap();
    let how = if resume { "resumed" } else { "started" };
    let dir = crate::scratch::Scratch::new(&format!("conformance-{how}-{}", harness.id()));
    let vars = stand_in(&dir, &harness.describe().binary, given);
    let own = harness
        .start(&crate::adapter::StartCtx {
            home: None,
            project: &dir,
            config_dir: None,
            vars: &vars,
            model,
            cache_ttl: None,
            compact_at: None,
            profile: None,
            afresh: false,
            wrap_up_at: None,
            agent: None,
        })
        .unwrap();
    let names = resume || harness.takes_id();
    let launch = Launch {
        policy: None,
        registry,
        project: &dir,
        env: &vars,
        session: names.then_some(SESSION),
        token: Some(TOKEN),
        resume,
        model,
        mode: given.mode,
        effort: None,
        config_dir: None,
        tool_server: None,
        orchestrator: false,
        instructions: None,
        start_only: false,
        resume_at: None,
        fork: None,
        reads_only: false,
        home: None,
        start: &own,
        agent: &crate::integrated::NO_AGENT_SETTINGS,
    };
    let recorder = Arc::new(Recorder::default());
    // A stand-in on a loaded machine can be slow to end once its input
    // closes, which a stop waits for.
    let sessions = Arc::new(Sessions::with_deadlines(Deadlines {
        stop_grace: Duration::from_secs(120),
        ..Deadlines::default()
    }));
    let started = match start(
        recorder.clone(),
        Arc::clone(&sessions),
        protocol,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    ) {
        Ok(started) => started,
        Err(e) => {
            complaints.push(format!("{who}: its conversation does not start: {e}"));
            return complaints;
        }
    };
    if names && started.session_id.as_deref() != Some(SESSION) {
        complaints.push(format!(
            "{who}: its conversation is not under the id it was given"
        ));
    }
    let events = || {
        recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, payload)| name == INTEGRATED_EVENT && payload["id"] == started.id)
            .map(|(_, payload)| payload.clone())
            .collect::<Vec<_>>()
    };
    let waits = Waits::default();
    // The events up to the one of type `what`, or what to say where it
    // never came, as when the conversation ended first.
    let wait = |what: &str| {
        waits
            .within(
                events,
                |event| event["type"] == what || event["type"] == "ended",
                patience,
            )
            .filter(|got| got.last().unwrap()["type"] == what)
            .ok_or_else(|| {
                let _ = stop(&sessions, &started.id);
                format!(
                    "{who}: its conversation never came to {what}: {:?}",
                    events()
                        .iter()
                        .map(|event| event["type"].clone())
                        .collect::<Vec<_>>()
                )
            })
    };
    let ready = match wait("ready") {
        Ok(ready) => ready,
        Err(e) => {
            complaints.push(e);
            return complaints;
        }
    };
    if names && ready.last().unwrap()["sessionId"] != SESSION {
        complaints.push(format!("{who}: its conversation is ready under another id"));
    }
    send(
        &sessions,
        &started.id,
        "0199aaaa-0000-7000-8000-0000000c0de1",
        "Say hello",
        &[],
    )
    .unwrap();
    let duplicate = "0199aaaa-0000-7000-8000-0000000c0de1";
    assert_eq!(
        send(&sessions, &started.id, duplicate, "Say hello", &[]).unwrap_err(),
        format!("message {duplicate} was sent already"),
        "{who}: run ledger reply"
    );
    let mut front = crate::api::Core::in_home(recorder.clone(), dir.to_path_buf());
    front.integrated = Arc::clone(&sessions);
    assert_eq!(
        front
            .integrated_send_as(&started.id, duplicate, "Say hello", &[], &[], None)
            .unwrap_err(),
        "that message was sent already",
        "{who}: phone API reply"
    );
    let turn = match wait("turnEnded") {
        Ok(turn) => turn,
        Err(e) => {
            complaints.push(e);
            return complaints;
        }
    };
    if turn.last().unwrap()["outcome"] != "done" {
        complaints.push(format!(
            "{who}: its turn did not end done: {:?}",
            turn.last()
        ));
    }
    if !turn.iter().any(|event| event["type"] == "turnStarted") {
        complaints.push(format!("{who}: its turn ended with no start"));
    }
    // Chord's judge may run the goal of any harness with goals: one
    // whose own goals are off falls back to it.
    if harness.caps().goals.is_some() {
        complaints.extend(judgeable(&who, ready.last().unwrap(), &turn));
    }
    stop(&sessions, &started.id).unwrap();
    let ended = match wait("ended") {
        Ok(ended) => ended,
        Err(e) => {
            complaints.push(e);
            return complaints;
        }
    };
    if ended.last().unwrap()["clean"] != true {
        complaints.push(format!(
            "{who}: its conversation did not end cleanly: {:?}",
            ended.last()
        ));
    }
    if sessions.holds(&started.id) {
        complaints.push(format!(
            "{who}: its conversation is still held once it ended"
        ));
    }
    if events().iter().any(|event| event["type"] == "error") {
        complaints.push(format!(
            "{who}: its conversation told of an error: {:#?}",
            events()
        ));
    }
    complaints
}

/// What keeps Chord's goal loop from judging a turn of a harness with
/// goals, which Chord's judge may run, or from sending the session on
/// after it:
/// the conversation it is `ready` under, the session's activity the
/// turn's end says, and the text the `turn` ended with, told whole.
fn judgeable(who: &str, ready: &serde_json::Value, turn: &[serde_json::Value]) -> Vec<String> {
    let mut complaints = Vec::new();
    if !ready["sessionId"].as_str().is_some_and(|id| !id.is_empty()) {
        complaints.push(format!(
            "{who}: Chord's judge runs its goals and its conversation is ready under no id"
        ));
    }
    if turn
        .last()
        .and_then(|ended| ended["activity"].as_u64())
        .is_none()
    {
        complaints.push(format!(
            "{who}: Chord's judge runs its goals and its turn's end says no activity"
        ));
    }
    let said = turn.iter().any(|event| {
        event["type"] == "text"
            && event["parent"].is_null()
            && event["done"] == true
            && event["text"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty())
    });
    if !said {
        complaints.push(format!(
            "{who}: Chord's judge runs its goals and its turn's text is not told whole"
        ));
    }
    complaints
}

#[test]
fn a_turn_chord_s_judge_cannot_take_up_is_told_of() {
    use serde_json::json;

    let ready = json!({"type": "ready", "sessionId": "c1"});
    let turn = [
        json!({"type": "turnStarted"}),
        json!({"type": "text", "parent": null, "text": "Done", "done": true}),
        json!({"type": "turnEnded", "outcome": "done", "activity": 2}),
    ];
    assert!(judgeable("agy", &ready, &turn).is_empty());
    let unready = json!({"type": "ready", "sessionId": ""});
    let unsaid = [
        json!({"type": "turnStarted"}),
        json!({"type": "text", "parent": null, "text": "Do", "done": false}),
        json!({"type": "text", "parent": "task-1", "text": "Done", "done": true}),
        json!({"type": "turnEnded", "outcome": "done"}),
    ];
    assert_eq!(
        judgeable("agy", &unready, &unsaid),
        [
            "agy: Chord's judge runs its goals and its conversation is ready under no id",
            "agy: Chord's judge runs its goals and its turn's end says no activity",
            "agy: Chord's judge runs its goals and its turn's text is not told whole",
        ]
    );
}

#[test]
fn every_harness_s_description_holds_together() {
    report(&descriptions(&Registry::default()));
}

#[test]
fn every_harness_s_caps_say_the_parts_it_has() {
    report(&parts(&Registry::default()));
}

#[cfg(unix)]
#[test]
fn every_harness_builds_a_command_to_start_and_to_resume() {
    report(&commands(&Registry::default()));
}

#[cfg(unix)]
#[test]
fn every_harness_s_conversation_opens_and_ends_a_turn_started_and_resumed() {
    report(&conversations(&Registry::default(), stand_in, PATIENCE));
}

/// A harness that breaks the contract in the ways named, registered after
/// the built-in ones.
struct Broken {
    description: Description,
    conversation: bool,
}

impl Harness for Broken {
    fn describe(&self) -> &Description {
        &self.description
    }

    fn detect(&self, vars: &HashMap<String, String>) -> Option<std::path::PathBuf> {
        crate::env::find_on_path(vars, &self.description.binary)
    }

    /// Runs another program than its own, and names no session.
    fn launch(
        &self,
        ctx: &crate::adapter::LaunchCtx,
        _session: &str,
    ) -> Result<crate::adapter::Surface, String> {
        let mut command = portable_pty::CommandBuilder::new("/bin/sh");
        command.cwd(ctx.project);
        Ok(crate::adapter::Surface::Pty(command))
    }

    fn resume(
        &self,
        ctx: &crate::adapter::LaunchCtx,
        session: &str,
    ) -> Result<crate::adapter::Surface, String> {
        self.launch(ctx, session)
    }

    fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
        self.conversation
            .then_some(&crate::claude_stream::CLAUDE_STREAM as &dyn crate::integrated::Protocol)
    }
}

/// The complaints about the harness `id` alone, so a fault of a built-in
/// one does not fail a test of another.
fn about(id: &str, complaints: Vec<String>) -> Vec<String> {
    let mine = [format!("{id}: "), format!("{id} ")];
    complaints
        .into_iter()
        .filter(|line| mine.iter().any(|prefix| line.starts_with(prefix.as_str())))
        .collect()
}

#[test]
fn a_harness_added_later_is_held_to_the_contract_with_no_test_of_its_own() {
    use std::borrow::Cow;

    let mut broken = crate::adapter::MADE_UP_HARNESS;
    broken.name = Cow::Borrowed(" ");
    broken.caps.acp = false;
    broken.caps.heard = true;
    broken.caps.files_back = true;
    broken.caps.lists_models = true;
    broken.caps.goals = Some(crate::goals::GoalEngine::Chord);
    broken.caps.goal_budget = true;
    broken.judge_models = Cow::Borrowed(&[Cow::Borrowed("gemini-flash")]);
    broken.models = Cow::Borrowed(&[crate::models::ModelEntry {
        id: Cow::Borrowed("gemini-pro"),
        label: Cow::Borrowed("Gemini Pro"),
        tier: None,
    }]);
    let mut registry = Registry::default();
    registry
        .register(std::sync::Arc::new(Broken {
            description: broken.clone(),
            conversation: true,
        }))
        .unwrap();
    assert_eq!(
        about("gemini", descriptions(&registry)),
        [
            "gemini: name is empty",
            "gemini under a home: name is empty"
        ]
    );
    assert_eq!(
        about("gemini", parts(&registry)),
        [
            "gemini: integrated is not whether it has a conversation",
            "gemini: lists_models is not whether it has models",
            "gemini: has a goal budget with no goals of its own to keep it",
            "gemini: judges goals is not whether it names small models to judge on",
            "gemini: is heard with no installer to hear it by",
            "gemini: puts files back with no going back",
        ]
    );
    #[cfg(unix)]
    {
        let commands = about("gemini", commands(&registry));
        for complaint in [
            "gemini: its start does not run its program: [\"/bin/sh\"]",
            "gemini: its start does not name the session to its tools",
            "gemini: its resume does not name the session: [\"/bin/sh\"]",
            "gemini: its start does not take the model gemini-pro: [\"/bin/sh\"]",
            "gemini: its resume does not take the model gemini-pro: [\"/bin/sh\"]",
            "gemini: its start in auto_edit is a plain start",
            "gemini: its resume in plan is a plain resume",
            "gemini: its start in auto_edit is the same as in default, which stands differently",
            "gemini: its start is not refused in a mode it does not offer",
            "gemini: its resume is not refused in a mode it does not offer",
            "gemini: starts with its program nowhere on the PATH",
        ] {
            assert!(
                commands.iter().any(|line| line == complaint),
                "{complaint}\n{commands:#?}"
            );
        }
        // Only a harness that speaks ACP has a stand-in without one of its
        // own.
        assert_eq!(
            about(
                "gemini",
                conversations(
                    &registry,
                    |harness| (harness.id() == "gemini")
                        .then(|| stand_in(harness))
                        .flatten(),
                    PATIENCE,
                )
            ),
            ["gemini: has a conversation and no stand-in to play it; give this suite one"]
        );
        // A conversation that cannot be put in the mode it is given is told
        // of. Its conversation is Claude Code's, played by Claude Code's
        // stand-in.
        fn as_claude(dir: &Path, _: &str, given: &Given) -> HashMap<String, String> {
            crate::integrated::stand_in::one_turn(dir, "claude", given)
        }
        assert_eq!(
            about(
                "gemini",
                conversations(
                    &registry,
                    |harness| (harness.id() == "gemini").then_some(as_claude as StandIn),
                    PATIENCE,
                )
            ),
            [
                r#"gemini on gemini-pro in auto_edit: its conversation does not start: "auto_edit" is not a permission mode"#
            ]
        );
        // A turn that never ends is told of by its harness, and the suite
        // goes on to the next. Its harness offers no mode, so it starts.
        broken.modes = Cow::Borrowed(&[]);
        let mut registry = Registry::default();
        registry
            .register(std::sync::Arc::new(Broken {
                description: broken,
                conversation: true,
            }))
            .unwrap();
        fn never_ends(dir: &Path, _: &str, given: &Given) -> HashMap<String, String> {
            let vars = as_claude(dir, "claude", given);
            let scenario = dir.join("scenario");
            let played: Vec<String> = std::fs::read_to_string(&scenario)
                .unwrap()
                .lines()
                .filter(|step| !step.starts_with(r#"say {"type":"result""#))
                .map(str::to_string)
                .collect();
            std::fs::write(&scenario, played.join("\n")).unwrap();
            vars
        }
        let never = about(
            "gemini",
            conversations(
                &registry,
                |harness| (harness.id() == "gemini").then_some(never_ends as StandIn),
                std::time::Duration::from_secs(5),
            ),
        );
        assert!(
            matches!(
                never.as_slice(),
                [line] if line.starts_with("gemini") && line.contains(": its conversation never came to turnEnded")
            ),
            "{never:#?}"
        );
    }
}

/// The manifest harnesses the suite holds to the contract: one with every
/// part a manifest can fill in, one that runs only in a terminal, and the
/// Grok Build example Chord gives.
fn with_manifests() -> Registry {
    use crate::manifest::{parse, tests};
    let mut registry = Registry::default();
    for (id, text) in [
        ("kestrel", tests::FULL),
        ("wren", tests::TERMINAL_ONLY),
        ("grok", tests::GROK),
    ] {
        let manifest = parse(text, id).unwrap();
        registry
            .register(std::sync::Arc::new(
                crate::manifest_harness::ManifestHarness::new(&format!("{id}.toml"), manifest),
            ))
            .unwrap();
    }
    registry
}

#[test]
fn a_manifest_harness_keeps_the_contract() {
    let registry = with_manifests();
    let mut complaints = Vec::new();
    for id in ["kestrel", "wren", "grok"] {
        complaints.extend(about(id, descriptions(&registry)));
        complaints.extend(about(id, parts(&registry)));
        #[cfg(unix)]
        {
            complaints.extend(about(id, commands(&registry)));
            // The built-in harnesses' conversations are played by the test
            // above; only the manifest's is played here. Grok's is played
            // by an agent that offers no mode, as Grok's offers none.
            complaints.extend(about(
                id,
                conversations(
                    &registry,
                    |harness| match harness.id() {
                        "grok" => Some(crate::acp::stand_in::one_turn_without_modes as StandIn),
                        _ => harness.source().and_then(|_| stand_in(harness)),
                    },
                    PATIENCE,
                ),
            ));
        }
    }
    report(&complaints);
}
