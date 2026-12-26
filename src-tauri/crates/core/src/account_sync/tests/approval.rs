//! Approval: agents, teams, workflows and hooks from another machine wait
//! for the user, and no way in applies one unapproved.

use serde_json::json;

use super::named::{agent, approve_all, titles};
use super::world::{Machine, World, T0};
use crate::account_api::fake::machine::id;
use crate::account_sync::engine::Error;
use crate::account_sync::kinds::Part;
use crate::account_sync::{Choice, Names, Started};

fn description(machine: &Machine) -> Option<String> {
    machine
        .settings()
        .agents
        .first()
        .map(|agent| agent.description.clone())
}

fn two(world: &World) -> (Machine, Machine) {
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    (a, b)
}

#[test]
fn an_agent_from_elsewhere_waits_and_is_applied_once_approved() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({ "agents": [agent("Scout", "Looks around.")] }),
        T0 + 100,
    );
    let pulled = b.engine.pull(T0 + 6_000).unwrap();
    assert!(!pulled.applied.contains(&"agent"));
    assert!(titles(&b).is_empty());
    let waiting = b.engine.waiting().unwrap();
    assert_eq!(waiting.len(), 1);
    let scout = &waiting[0];
    assert_eq!(scout.kind, "agent");
    assert_eq!(scout.name.as_deref(), Some("Scout"));
    assert_eq!(scout.from, Some(id(2)));
    assert_eq!(scout.at, Some(T0 + 100));
    assert!(scout.here.is_none());
    assert_eq!(
        scout.incoming.as_ref().unwrap()["description"],
        json!("Looks around.")
    );
    assert!(scout.changed.contains(&"description".to_string()));
    b.engine
        .approve("agent", &scout.id, &scout.digest, T0 + 6_100)
        .unwrap();
    assert_eq!(titles(&b), ["Scout"]);
    assert!(b.engine.waiting().unwrap().is_empty());
    assert!(
        !b.engine.note_local(T0 + 6_200).unwrap(),
        "nothing to send back"
    );
    assert_eq!(
        b.engine
            .approve("agent", &scout.id, &scout.digest, T0 + 6_300),
        Err(Error::NotWaiting)
    );
}

#[test]
fn approving_one_version_does_not_approve_the_next() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    a.send(json!({ "agents": [agent("Scout", "Two.")] }), T0 + 7_000);
    b.engine.pull(T0 + 13_000).unwrap();
    assert_eq!(description(&b).as_deref(), Some("One."));
    let waiting = b.engine.waiting().unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].changed, ["description"]);
    assert_eq!(
        waiting[0].here.as_ref().unwrap()["description"],
        json!("One.")
    );
}

#[test]
fn a_newer_version_takes_the_place_of_the_one_that_waits() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    let first = b.engine.waiting().unwrap().remove(0);
    a.send(json!({ "agents": [agent("Scout", "Two.")] }), T0 + 7_000);
    b.engine.pull(T0 + 13_000).unwrap();
    let waiting = b.engine.waiting().unwrap();
    assert_eq!(waiting.len(), 1, "one record waits once");
    assert_eq!(
        waiting[0].incoming.as_ref().unwrap()["description"],
        json!("Two.")
    );
    assert_ne!(waiting[0].digest, first.digest);
    assert_eq!(
        b.engine
            .approve("agent", &first.id, &first.digest, T0 + 13_100),
        Err(Error::NotWaiting),
        "what the user was shown is not what waits now"
    );
    assert!(titles(&b).is_empty());
    approve_all(&b, T0 + 13_200);
    assert_eq!(description(&b).as_deref(), Some("Two."));
}

#[test]
fn what_waits_survives_a_restart() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    let before = b.engine.waiting().unwrap();
    let b = b.restarted(&world);
    assert_eq!(b.engine.waiting().unwrap(), before);
    b.engine.catch_up(T0 + 7_000).unwrap();
    assert!(
        titles(&b).is_empty(),
        "catching up applies nothing unapproved"
    );
    assert_eq!(b.engine.waiting().unwrap(), before);
    approve_all(&b, T0 + 7_100);
    assert_eq!(titles(&b), ["Scout"]);
}

#[test]
fn declining_keeps_this_machines_own_until_it_changes_here() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    a.send(json!({ "agents": [agent("Scout", "Two.")] }), T0 + 7_000);
    b.engine.pull(T0 + 13_000).unwrap();
    let two = b.engine.waiting().unwrap().remove(0);
    let puts = world.puts();
    b.engine.decline("agent", &two.id, &two.digest).unwrap();
    assert_eq!(description(&b).as_deref(), Some("One."));
    assert!(b.engine.waiting().unwrap().is_empty());
    assert!(!b.engine.note_local(T0 + 13_200).unwrap());
    b.engine.flush(T0 + 20_000, true).unwrap();
    assert_eq!(world.puts(), puts, "nothing written back");
    b.engine.pull(T0 + 20_100).unwrap();
    assert!(b.engine.waiting().unwrap().is_empty(), "not asked again");

    b.send(json!({ "agents": [agent("Scout", "Three.")] }), T0 + 21_000);
    a.engine.pull(T0 + 27_000).unwrap();
    assert_eq!(description(&a).as_deref(), Some("Two."), "A approves too");
    let waiting = a.engine.waiting().unwrap();
    assert_eq!(
        waiting[0].incoming.as_ref().unwrap()["description"],
        json!("Three.")
    );
    approve_all(&a, T0 + 27_100);
    assert_eq!(description(&a).as_deref(), Some("Three."));
}

#[test]
fn a_change_made_here_needs_no_approval_here() {
    let world = World::new();
    let (a, _b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "Mine.")] }), T0 + 100);
    a.engine.pull(T0 + 6_000).unwrap();
    assert!(a.engine.waiting().unwrap().is_empty());
    assert_eq!(titles(&a), ["Scout"]);
}

#[test]
fn hooks_on_everywhere_wait_for_approval() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({ "hooks": { "everywhere": false, "overrides": {} } }),
        T0 + 100,
    );
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(b.settings().hooks.everywhere);
    let waiting = b.engine.waiting().unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].kind, "hooks");
    approve_all(&b, T0 + 6_100);
    assert!(!b.settings().hooks.everywhere);
}

#[test]
fn no_way_in_applies_an_agent_unapproved() {
    // The feed.
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(titles(&b).is_empty(), "the feed");

    // A listing after the feed expired.
    {
        let mut locked = b.engine.folder().lock().unwrap();
        locked.state.feed = world.server.state().feed.len() as u64 + 100;
        locked.save().unwrap();
    }
    b.engine.pull(T0 + 7_000).unwrap();
    assert!(titles(&b).is_empty(), "a listing after the feed expired");

    // A switch turned off and on again.
    b.engine
        .switch(Part::AgentsAndPreferences, false, T0 + 8_000)
        .unwrap();
    assert!(
        b.engine.waiting().unwrap().is_empty(),
        "nothing waits while off"
    );
    a.send(json!({ "agents": [agent("Scout", "Two.")] }), T0 + 8_100);
    b.engine.pull(T0 + 14_000).unwrap();
    b.engine
        .switch(Part::AgentsAndPreferences, true, T0 + 15_000)
        .unwrap();
    assert!(titles(&b).is_empty(), "a switch turned back on");
    assert!(b
        .engine
        .approve("agent", &b.id_of("agent", "Scout"), "0", T0 + 15_100)
        .is_err());

    // Catching up after an update.
    b.engine.catch_up(T0 + 16_000).unwrap();
    assert!(titles(&b).is_empty(), "catching up");

    // Joining an account that holds one.
    let c = world.machine(4);
    assert_eq!(c.engine.start(T0 + 23_000).unwrap(), Started::Ready);
    assert!(titles(&c).is_empty(), "joining");
    assert_eq!(c.engine.waiting().unwrap().len(), 1);
}

#[test]
fn a_conflict_takes_no_agent_unapproved() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    a.send(json!({ "agents": [agent("Scout", "Two.")] }), T0 + 7_000);
    let mut mine = agent("Scout", "One.");
    mine["readsOnly"] = json!(true);
    // B writes from the version before A's, and the account refuses it.
    b.send(json!({ "agents": [mine] }), T0 + 13_000);
    assert_eq!(description(&b).as_deref(), Some("One."), "a conflict");
    assert!(b.settings().agents[0].reads_only);
    let waiting = b.engine.waiting().unwrap();
    assert_eq!(waiting.len(), 1);
    let incoming = waiting[0].incoming.as_ref().unwrap();
    assert_eq!(incoming["description"], json!("Two."));
    assert_eq!(
        incoming["readsOnly"],
        json!(true),
        "the merge keeps this machine's change"
    );
    approve_all(&b, T0 + 19_000);
    assert_eq!(description(&b).as_deref(), Some("Two."));
}

#[test]
fn joining_with_a_differing_single_record_takes_no_agent_unapproved() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({ "palette": "amber" }));
    let a = a.started(T0);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    let b = world.machine(3);
    b.set(json!({ "palette": "rose" }));
    assert!(matches!(
        b.engine.start(T0 + 6_000).unwrap(),
        Started::Choose(_)
    ));
    b.engine
        .choose(Choice::Account, &Names::new("Laptop"), T0 + 6_100)
        .unwrap();
    assert_eq!(b.settings().palette, "amber");
    assert!(titles(&b).is_empty());
    assert_eq!(b.engine.waiting().unwrap().len(), 1);
}

#[test]
fn an_approval_taken_back_puts_back_what_was_here_and_waits_again() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    a.send(json!({ "agents": [agent("Scout", "Two.")] }), T0 + 7_000);
    b.engine.pull(T0 + 13_000).unwrap();
    let two = b.engine.waiting().unwrap().remove(0);
    let answered = b
        .engine
        .approve("agent", &two.id, &two.digest, T0 + 13_100)
        .unwrap();
    assert!(answered.approved());
    assert_eq!(description(&b).as_deref(), Some("Two."));
    let puts = world.puts();

    b.engine.reopen(&answered, T0 + 13_200).unwrap();
    assert_eq!(description(&b).as_deref(), Some("One."));
    assert_eq!(b.engine.waiting().unwrap(), vec![two.clone()]);
    assert!(
        !b.engine.note_local(T0 + 13_300).unwrap(),
        "what was put back is not a change here"
    );
    b.engine.flush(T0 + 20_000, true).unwrap();
    assert_eq!(world.puts(), puts, "nothing written back");
    b.engine.pull(T0 + 20_100).unwrap();
    assert_eq!(b.engine.waiting().unwrap(), vec![two.clone()]);
    assert_eq!(
        b.engine.reopen(&answered, T0 + 20_200),
        Err(Error::NotAnswered),
        "taken back once"
    );

    b.engine
        .approve("agent", &two.id, &two.digest, T0 + 20_300)
        .unwrap();
    assert_eq!(description(&b).as_deref(), Some("Two."));
}

#[test]
fn a_new_thing_approved_and_taken_back_is_gone_again() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    let scout = b.engine.waiting().unwrap().remove(0);
    let answered = b
        .engine
        .approve("agent", &scout.id, &scout.digest, T0 + 6_100)
        .unwrap();
    assert_eq!(titles(&b), ["Scout"]);
    b.engine.reopen(&answered, T0 + 6_200).unwrap();
    assert!(titles(&b).is_empty());
    assert_eq!(b.engine.waiting().unwrap(), vec![scout]);
    assert!(!b.engine.note_local(T0 + 6_300).unwrap());
}

#[test]
fn a_decline_taken_back_waits_again() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({ "hooks": { "everywhere": false, "overrides": {} } }),
        T0 + 100,
    );
    b.engine.pull(T0 + 6_000).unwrap();
    let off = b.engine.waiting().unwrap().remove(0);
    let answered = b.engine.decline("hooks", &off.id, &off.digest).unwrap();
    assert!(!answered.approved());
    assert!(b.engine.waiting().unwrap().is_empty());
    b.engine.reopen(&answered, T0 + 6_100).unwrap();
    assert!(b.settings().hooks.everywhere, "nothing was laid");
    assert_eq!(b.engine.waiting().unwrap(), vec![off.clone()]);
    approve_all(&b, T0 + 6_200);
    assert!(!b.settings().hooks.everywhere);
}

#[test]
fn an_answer_is_not_taken_back_once_anything_moved() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    let one = b.engine.waiting().unwrap().remove(0);
    let answered = b
        .engine
        .approve("agent", &one.id, &one.digest, T0 + 6_100)
        .unwrap();
    b.set(json!({ "agents": [agent("Scout", "Mine.")] }));
    assert_eq!(
        b.engine.reopen(&answered, T0 + 6_200),
        Err(Error::NotAnswered),
        "changed here since"
    );
    assert_eq!(description(&b).as_deref(), Some("Mine."));
}

#[test]
fn an_answer_is_not_taken_back_once_a_newer_version_arrived() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    let one = b.engine.waiting().unwrap().remove(0);
    let declined = b.engine.decline("agent", &one.id, &one.digest).unwrap();
    a.send(json!({ "agents": [agent("Scout", "Two.")] }), T0 + 7_000);
    b.engine.pull(T0 + 13_000).unwrap();
    let two = b.engine.waiting().unwrap().remove(0);
    assert_ne!(two.digest, one.digest);
    assert_eq!(
        b.engine.reopen(&declined, T0 + 13_100),
        Err(Error::NotAnswered)
    );
    assert_eq!(b.engine.waiting().unwrap(), vec![two], "what waits stays");
}

#[test]
fn with_four_machines_a_second_pull_sees_an_agent_pushed_just_before() {
    let world = World::new();
    let machines: Vec<_> = (2..=5)
        .map(|device| world.machine(device).started(T0 + u64::from(device)))
        .collect();
    let (a, b, c, d) = (&machines[0], &machines[1], &machines[2], &machines[3]);
    a.send(json!({ "agents": [agent("Scout", "One.")] }), T0 + 100);
    c.send(json!({ "agents": [agent("Ranger", "One.")] }), T0 + 200);
    d.send(json!({ "agents": [agent("Pilot", "One.")] }), T0 + 300);
    b.engine.pull(T0 + 6_000).unwrap();
    a.engine.pull(T0 + 6_100).unwrap();
    a.send(json!({ "agents": [agent("Scout", "Two.")] }), T0 + 7_000);
    b.engine.pull(T0 + 13_000).unwrap();
    let waiting = b.engine.waiting().unwrap();
    let names: Vec<_> = waiting.iter().map(|one| one.name.as_deref()).collect();
    assert_eq!(
        names,
        [Some("Ranger"), Some("Pilot"), Some("Scout")],
        "in the order the changes were made"
    );
    let scout = &waiting[2];
    assert_eq!(scout.at, Some(T0 + 7_000));
    assert_eq!(
        scout.incoming.as_ref().unwrap()["description"],
        json!("Two.")
    );
    assert_eq!(
        b.state().mirror("agent", &scout.id).unwrap().version,
        world.named("agent", &scout.id).unwrap().version
    );
}

#[test]
fn start_answers_and_their_login_ids_stay_on_the_conductor() {
    let world = World::new();
    let (a, b) = two(&world);
    let id = uuid::Uuid::new_v4().to_string();
    a.set(json!({"accounts":{"list":{"Work":{"directories":{"codex":"~/.work"}}}}}));
    a.send(
        json!({"startEdit":{"allow":{"name":"Work","answer":{
            "from":"/one","to":"chord://host/two","account":id,"bare":null
        }}}}),
        T0 + 100,
    );
    assert_eq!(a.settings().start_answers.len(), 1);
    b.engine.pull(T0 + 6000).unwrap();
    let waiting = b.engine.waiting().unwrap();
    let item = waiting
        .iter()
        .find(|item| item.kind == "harness-accounts")
        .unwrap();
    b.engine
        .approve(item.kind, &item.id, &item.digest, T0 + 6001)
        .unwrap();
    let remote = b.settings();
    assert!(!remote.accounts.list["Work"].extra.contains_key("startId"));
    assert!(remote.start_answers.is_empty());
}

#[test]
fn shared_harness_logins_keep_equal_directories_and_wait_for_approval() {
    let world = World::new();
    let (a, b) = two(&world);
    a.send(
        json!({"accounts":{"list":{
            "Work":{"directories":{"claude-code":"~/.claude-shared"},"own":["codex"]},
            "Personal":{"directories":{"claude-code":"~/.claude-shared"},"own":["codex"]}
        }}}),
        T0 + 100,
    );
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(b.settings().accounts.list.is_empty());
    let waiting = b.engine.waiting().unwrap();
    let item = waiting
        .iter()
        .find(|item| item.kind == "harness-accounts")
        .unwrap();
    b.engine
        .approve(item.kind, &item.id, &item.digest, T0 + 6_001)
        .unwrap();
    let accounts = b.settings().accounts;
    assert_eq!(
        accounts.list["Work"].directories.of("claude-code"),
        Some("~/.claude-shared")
    );
    assert_eq!(
        accounts.list["Work"].directories,
        accounts.list["Personal"].directories
    );
    assert_eq!(
        accounts.list["Work"]
            .directories
            .0
            .get("codex")
            .map(String::as_str),
        Some("")
    );
    a.send(
        json!({"accounts":{"list":{
            "Work":{"directories":{"claude-code":"~/.claude-shared"},"own":["codex"]},
            "Personal":{"directories":{"claude-code":"~/.claude-other"},"own":["codex"]}
        }}}),
        T0 + 7_000,
    );
    b.engine.pull(T0 + 13_000).unwrap();
    assert_eq!(
        b.settings().accounts.list["Personal"]
            .directories
            .of("claude-code"),
        Some("~/.claude-shared")
    );
    let waiting = b.engine.waiting().unwrap();
    let item = waiting
        .iter()
        .find(|item| item.kind == "harness-accounts")
        .unwrap();
    b.engine
        .approve(item.kind, &item.id, &item.digest, T0 + 13_001)
        .unwrap();
    assert_eq!(
        b.settings().accounts.list["Work"]
            .directories
            .of("claude-code"),
        Some("~/.claude-shared")
    );
    assert_eq!(
        b.settings().accounts.list["Personal"]
            .directories
            .of("claude-code"),
        Some("~/.claude-other")
    );
}

#[test]
fn a_fallback_list_change_waits_for_local_approval() {
    let world = World::new();
    let (a, b) = two(&world);
    let mut role = agent("Audit", "Reads.");
    a.send(json!({"agents":[role.clone()]}), T0 + 100);
    b.engine.pull(T0 + 6_000).unwrap();
    approve_all(&b, T0 + 6_100);
    role["fallbacks"] =
        json!([{"harness":"codex", "model":"gpt-5.4", "effort":"high", "account":"Review"}]);
    a.send(json!({"agents":[role.clone()]}), T0 + 7_000);
    b.engine.pull(T0 + 13_000).unwrap();
    assert!(b.settings().agents[0].fallbacks().unwrap().is_empty());
    let pending = b.engine.waiting().unwrap().remove(0);
    assert_eq!(pending.changed, ["fallbacks"]);
    b.engine
        .approve("agent", &pending.id, &pending.digest, T0 + 13_100)
        .unwrap();
    assert_eq!(b.settings().agents[0].later["fallbacks"], role["fallbacks"]);
}
