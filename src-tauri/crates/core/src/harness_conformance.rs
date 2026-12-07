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
            (caps.goes_on_after_limit, "goes_on_after_limit"),
            (caps.commands, "commands"),
            (caps.compacts_when_asked, "compacts_when_asked"),
            (caps.message_closes_questions, "message_closes_questions"),
            (caps.knows_subagents, "knows_subagents"),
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
            !caps.files_back || caps.goes_back,
            "puts files back with no going back",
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
/// nothing asked of it beyond the mode.
#[cfg(unix)]
fn launch_ctx<'a>(
    project: &'a Path,
    env: &'a HashMap<String, String>,
    mode: Option<&'a str>,
    start: &'a crate::adapter::Start,
) -> crate::adapter::LaunchCtx<'a> {
    crate::adapter::LaunchCtx {
        project,
        env,
        session: Some(SESSION),
        token: Some(TOKEN),
        prompt: None,
        model: None,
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

/// Where `registry`'s harnesses build no command to start or resume, or one
/// that does not run their program on the session.
#[cfg(unix)]
fn commands(registry: &Registry) -> Vec<String> {
    use crate::adapter::{StartCtx, SESSION_VAR};

    let mut complaints = Vec::new();
    for harness in registry.adapters() {
        let id = harness.id();
        let dir = crate::scratch::Scratch::new(&format!("conformance-command-{id}"));
        let (home, project, bin) = (dir.join("home"), dir.join("project"), dir.join("bin"));
        for folder in [&home, &project, &bin] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let binary = bin.join(harness.describe().binary.as_ref());
        crate::executable::write(&binary, "#!/bin/sh\n").unwrap();
        let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
        if harness.detect(&vars).as_deref() != Some(binary.as_path()) {
            complaints.push(format!(
                "{id}: its program is not found on the PATH by its binary"
            ));
            continue;
        }
        let start = match harness.start(&StartCtx {
            home: Some(&home),
            project: &project,
            config_dir: None,
            vars: &vars,
            model: None,
            cache_ttl: None,
            compact_at: None,
            profile: None,
            afresh: false,
            wrap_up_at: None,
        }) {
            Ok(start) => start,
            Err(e) => {
                complaints.push(format!("{id}: a plain start is refused: {e}"));
                continue;
            }
        };
        let ctx = |mode, env| launch_ctx(&project, env, mode, &start);
        let built = |how: &str, surface: Result<crate::adapter::Surface, String>| {
            surface
                .map(argv)
                .map_err(|e| format!("{id}: its {how} is refused: {e}"))
        };
        let mut check = |how: &str, surface, names_session: bool| match built(how, surface) {
            Err(e) => complaints.push(e),
            Ok((args, command)) => {
                if args.first().map(String::as_str) != Some(binary.to_str().unwrap()) {
                    complaints.push(format!(
                        "{id}: its {how} does not run its program: {args:?}"
                    ));
                }
                if command.get_cwd().map(Path::new) != Some(project.as_path()) {
                    complaints.push(format!("{id}: its {how} does not run in the project"));
                }
                if command.get_env(SESSION_VAR).and_then(|v| v.to_str()) != Some(TOKEN) {
                    complaints.push(format!(
                        "{id}: its {how} does not name the session to its tools"
                    ));
                }
                if names_session && !args.iter().any(|arg| arg.contains(SESSION)) {
                    complaints.push(format!(
                        "{id}: its {how} does not name the session: {args:?}"
                    ));
                }
            }
        };
        check(
            "start",
            harness.launch(&ctx(None, &vars), SESSION),
            harness.takes_id(),
        );
        check("resume", harness.resume(&ctx(None, &vars), SESSION), true);
        for mode in harness.describe().startable_modes() {
            let mode = Some(mode.id.as_ref());
            check(
                &format!("start in {mode:?}"),
                harness.launch(&ctx(mode, &vars), SESSION),
                false,
            );
            check(
                &format!("resume in {mode:?}"),
                harness.resume(&ctx(mode, &vars), SESSION),
                false,
            );
        }
        let nowhere = HashMap::from([(
            "PATH".to_string(),
            dir.join("empty").to_string_lossy().to_string(),
        )]);
        if harness.launch(&ctx(None, &nowhere), SESSION).is_ok() {
            complaints.push(format!("{id}: starts with its program nowhere on the PATH"));
        }
    }
    complaints
}

/// What writes a stand-in for a harness's conversation into a folder under
/// the program's name, and gives the environment that finds it.
#[cfg(unix)]
type StandIn = fn(&Path, &str) -> HashMap<String, String>;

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

/// Where a conversation of `registry`'s harnesses does not open and end a
/// turn against its stand-in.
#[cfg(unix)]
fn conversations(registry: &Registry) -> Vec<String> {
    use std::sync::Arc;
    use std::time::Duration;

    use crate::events::testing::{Recorder, Waits};
    use crate::integrated::{send, start, stop, Deadlines, Launch, Sessions, INTEGRATED_EVENT};

    let mut complaints = Vec::new();
    for harness in registry.adapters() {
        let id = harness.id();
        let Some(protocol) = harness.integrated() else {
            continue;
        };
        let Some(stand_in) = stand_in(harness) else {
            complaints.push(format!(
                "{id}: has a conversation and no stand-in to play it; give this suite one"
            ));
            continue;
        };
        let dir = crate::scratch::Scratch::new(&format!("conformance-conversation-{id}"));
        let vars = stand_in(&dir, &harness.describe().binary);
        let own = harness
            .start(&crate::adapter::StartCtx {
                home: None,
                project: &dir,
                config_dir: None,
                vars: &vars,
                model: None,
                cache_ttl: None,
                compact_at: None,
                profile: None,
                afresh: false,
                wrap_up_at: None,
            })
            .unwrap();
        let launch = Launch {
            registry,
            project: &dir,
            env: &vars,
            session: harness.takes_id().then_some(SESSION),
            token: Some(TOKEN),
            resume: false,
            model: None,
            mode: None,
            effort: None,
            config_dir: None,
            tool_server: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            resume_at: None,
            reads_only: false,
            home: None,
            start: &own,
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
                complaints.push(format!("{id}: its conversation does not start: {e}"));
                continue;
            }
        };
        if harness.takes_id() && started.session_id.as_deref() != Some(SESSION) {
            complaints.push(format!(
                "{id}: its conversation is not under the id it was given"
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
        let ready = waits.until(events, |event| event["type"] == "ready");
        if harness.takes_id() && ready.last().unwrap()["sessionId"] != SESSION {
            complaints.push(format!("{id}: its conversation is ready under another id"));
        }
        send(
            &sessions,
            &started.id,
            "0199aaaa-0000-7000-8000-0000000c0de1",
            "Say hello",
            &[],
        )
        .unwrap();
        let turn = waits.until(events, |event| event["type"] == "turnEnded");
        if turn.last().unwrap()["outcome"] != "done" {
            complaints.push(format!(
                "{id}: its turn did not end done: {:?}",
                turn.last()
            ));
        }
        if !turn.iter().any(|event| event["type"] == "turnStarted") {
            complaints.push(format!("{id}: its turn ended with no start"));
        }
        stop(&sessions, &started.id).unwrap();
        let ended = waits.until(events, |event| event["type"] == "ended");
        if ended.last().unwrap()["clean"] != true {
            complaints.push(format!(
                "{id}: its conversation did not end cleanly: {:?}",
                ended.last()
            ));
        }
        if sessions.holds(&started.id) {
            complaints.push(format!(
                "{id}: its conversation is still held once it ended"
            ));
        }
        if events().iter().any(|event| event["type"] == "error") {
            complaints.push(format!(
                "{id}: its conversation told of an error: {:#?}",
                events()
            ));
        }
    }
    complaints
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
fn every_harness_s_conversation_opens_and_ends_a_turn() {
    report(&conversations(&Registry::default()));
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

#[test]
fn a_harness_added_later_is_held_to_the_contract_with_no_test_of_its_own() {
    use std::borrow::Cow;

    let mut broken = crate::adapter::MADE_UP_HARNESS;
    broken.name = Cow::Borrowed(" ");
    broken.caps.acp = false;
    broken.caps.heard = true;
    broken.caps.files_back = true;
    broken.caps.lists_models = true;
    let mut registry = Registry::default();
    registry
        .register(std::sync::Arc::new(Broken {
            description: broken,
            conversation: true,
        }))
        .unwrap();
    assert_eq!(
        descriptions(&registry),
        [
            "gemini: name is empty",
            "gemini under a home: name is empty"
        ]
    );
    assert_eq!(
        parts(&registry),
        [
            "gemini: integrated is not whether it has a conversation",
            "gemini: lists_models is not whether it has models",
            "gemini: is heard with no installer to hear it by",
            "gemini: puts files back with no going back",
        ]
    );
    #[cfg(unix)]
    {
        let commands = commands(&registry);
        assert!(
            commands.iter().all(|line| line.starts_with("gemini: ")),
            "{commands:#?}"
        );
        for complaint in [
            "gemini: its start does not run its program: [\"/bin/sh\"]",
            "gemini: its start does not name the session to its tools",
            "gemini: its resume does not name the session: [\"/bin/sh\"]",
            "gemini: starts with its program nowhere on the PATH",
        ] {
            assert!(
                commands.iter().any(|line| line == complaint),
                "{commands:#?}"
            );
        }
        assert_eq!(
            conversations(&registry),
            ["gemini: has a conversation and no stand-in to play it; give this suite one"]
        );
    }
}
