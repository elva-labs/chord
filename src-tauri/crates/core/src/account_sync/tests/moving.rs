//! A session moving to another machine: what it carries for continuing it,
//! and claiming its home only on the version whose home is the machine it
//! was continued from.

use serde_json::json;

use super::world::{value_of, Machine, World, T0};
use crate::account_sync::kinds;
use crate::account_sync::moving::Claim;
use crate::account_sync::sessions::SessionHere;
use crate::carry::{Conversation, Origin, Platform, Version};
use crate::project::ProjectIdentity;

const TOKEN: &str = "6f1c2a9e-1b7d-4f0e-9a51-0c3d2e4f5a6b";

fn chord() -> ProjectIdentity {
    ProjectIdentity::new("github.com/elva-labs/chord", None).unwrap()
}

fn session(project: &str) -> SessionHere {
    SessionHere {
        token: TOKEN.into(),
        project: project.into(),
        title: Some("Storage meter".into()),
        harness: "claude".into(),
        conversation: Some("c0ffee".into()),
        harness_account: None,
        started: Some(T0),
        last_turn: Some(T0 + 10),
        running: false,
        work: None,
        starter: None,
        detached: None,
    }
}

/// Machine `a` holds the session; `b` and `c` have read it.
fn three(world: &World) -> (Machine, Machine, Machine) {
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    let c = world.machine(4).started(T0 + 2);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    a.engine
        .sessions_here(&[session(&project)], &[], &[], T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();
    c.engine.pull(T0 + 6_000).unwrap();
    (a, b, c)
}

#[test]
fn carrying_reads_the_published_conversation_and_stream() {
    let world = World::new();
    let (a, b, _) = three(&world);
    assert!(a.engine.carrying(TOKEN).unwrap().is_none());
    let held = b.engine.carrying(TOKEN).unwrap().unwrap();
    assert_eq!(held.home, a.engine.this_device().unwrap());
    assert_eq!(held.harness.as_deref(), Some("claude"));
    assert!(held.conversation.is_none());
    assert!(held.stream.is_none());

    let checkpoint = crate::account_sync::conversations::Checkpoint {
        stream: Some("AAAAAAAAAAAAAAAAAAAAAA".parse().unwrap()),
        parts: vec![(1, [7; 32])],
        ..Default::default()
    };
    let project = a.engine.project_id(&chord()).unwrap();
    let origin = Origin {
        project_root: "/Users/sam/code/chord".into(),
        folder: "/Users/sam/code/chord".into(),
        home: "/Users/sam".into(),
        platform: Platform::Macos,
    };
    let asks = vec![json!({
        "asked": { "type": "questionAsked", "request": "q1", "questions": [] },
        "at": T0 + 150,
    })];
    a.engine
        .publish_conversation(
            TOKEN,
            &project,
            &checkpoint,
            &Conversation::new(1, json!({"session": "c0ffee"})),
            &Version::new("2.1.0"),
            &origin,
            &asks,
            T0 + 200,
        )
        .unwrap()
        .unwrap();
    a.engine.flush(T0 + 10_000, false).unwrap();
    b.engine.pull(T0 + 11_000).unwrap();
    assert_eq!(b.engine.carried_asks(TOKEN).unwrap(), asks);
    let held = b.engine.carrying(TOKEN).unwrap().unwrap();
    assert_eq!(
        held.conversation,
        Some(Conversation::new(1, json!({"session": "c0ffee"})))
    );
    assert_eq!(held.version, Some(Version::new("2.1.0")));
    assert_eq!(held.origin, Some(origin.clone()));
    let stream = held.stream.unwrap();
    assert_eq!(stream.seq, 1);
    assert_eq!(stream.head.len(), 64);

    // Answered there, the next head carries none.
    a.engine
        .publish_conversation(
            TOKEN,
            &project,
            &checkpoint,
            &Conversation::new(1, json!({"session": "c0ffee"})),
            &Version::new("2.1.0"),
            &origin,
            &[],
            T0 + 20_000,
        )
        .unwrap()
        .unwrap();
    a.engine.flush(T0 + 30_000, false).unwrap();
    b.engine.pull(T0 + 31_000).unwrap();
    assert!(b.engine.carried_asks(TOKEN).unwrap().is_empty());
}

#[test]
fn claiming_makes_this_machine_the_home_and_names_the_move() {
    let world = World::new();
    let (a, b, _) = three(&world);
    let from = a.engine.this_device().unwrap();
    let here = b.engine.this_device().unwrap();
    assert_eq!(
        b.engine.claim_home(TOKEN, from, T0 + 20_000).unwrap(),
        Claim::Claimed
    );
    let id = b.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    let held = world.held_named("session", &id).unwrap();
    assert_eq!(value_of(&held, "home"), json!(here.to_string()));
    assert_eq!(value_of(&held, "state")["state"], json!("idle"));
    assert_eq!(value_of(&held, "state")["device"], json!(here.to_string()));
    assert_eq!(value_of(&held, "moved")["from"], json!(from.to_string()));
    assert_eq!(value_of(&held, "title"), json!("Storage meter"));
    // It no longer reads as another machine's session here, and does on
    // the machine it left.
    assert!(b.engine.elsewhere().unwrap().is_empty());
    assert!(b.engine.carrying(TOKEN).unwrap().is_none());
    a.engine.pull(T0 + 21_000).unwrap();
    let there = a.engine.elsewhere().unwrap();
    assert_eq!(there.len(), 1);
    assert_eq!(there[0].home, here);
    // Claiming again is a claim already made.
    assert_eq!(
        b.engine.claim_home(TOKEN, from, T0 + 22_000).unwrap(),
        Claim::Claimed
    );
}

#[test]
fn claiming_a_session_another_started_leaves_its_starter_behind() {
    let world = World::new();
    let (a, b, _) = three(&world);
    let project = a.engine.project_id(&chord()).unwrap();
    let started = SessionHere {
        starter: Some("9a7b3c1d-2e4f-4a5b-8c6d-7e8f9a0b1c2d".into()),
        ..session(&project)
    };
    a.engine
        .sessions_here(&[started], &[], &[], T0 + 7_000)
        .unwrap();
    a.engine.flush(T0 + 12_000, false).unwrap();
    b.engine.pull(T0 + 13_000).unwrap();
    let from = a.engine.this_device().unwrap();
    assert_eq!(
        b.engine.claim_home(TOKEN, from, T0 + 20_000).unwrap(),
        Claim::Claimed
    );
    let id = b.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    let held = world.held_named("session", &id).unwrap();
    assert_eq!(value_of(&held, "starter"), json!(null));
    // The machine it left lists it on its own.
    a.engine.pull(T0 + 21_000).unwrap();
    let there = a.engine.elsewhere().unwrap();
    assert_eq!(there.len(), 1);
    assert!(there[0].starter.is_none());
}

#[test]
fn a_machine_that_claimed_first_wins_over_a_stale_read() {
    let world = World::new();
    let (a, b, c) = three(&world);
    let from = a.engine.this_device().unwrap();
    assert_eq!(
        c.engine.claim_home(TOKEN, from, T0 + 20_000).unwrap(),
        Claim::Claimed
    );
    // `b` has not pulled since: its mirror still says `a`.
    assert_eq!(
        b.engine.claim_home(TOKEN, from, T0 + 20_500).unwrap(),
        Claim::Moved(c.engine.this_device().unwrap())
    );
    let id = b.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    let held = world.held_named("session", &id).unwrap();
    assert_eq!(
        value_of(&held, "home"),
        json!(c.engine.this_device().unwrap().to_string())
    );
}

#[test]
fn a_change_meanwhile_on_the_old_home_is_merged_and_the_claim_goes_on() {
    let world = World::new();
    let (a, b, _) = three(&world);
    let from = a.engine.this_device().unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let mut renamed = session(&project);
    renamed.title = Some("Storage meter, renamed".into());
    a.engine
        .sessions_here(&[renamed], &[], &[], T0 + 15_000)
        .unwrap();
    a.engine.flush(T0 + 19_000, false).unwrap();
    assert_eq!(
        b.engine.claim_home(TOKEN, from, T0 + 20_000).unwrap(),
        Claim::Claimed
    );
    let id = b.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    let held = world.held_named("session", &id).unwrap();
    assert_eq!(value_of(&held, "title"), json!("Storage meter, renamed"));
    assert_eq!(
        value_of(&held, "home"),
        json!(b.engine.this_device().unwrap().to_string())
    );
}

#[test]
fn a_session_gone_from_the_account_cannot_be_claimed() {
    let world = World::new();
    let (a, b, _) = three(&world);
    let from = a.engine.this_device().unwrap();
    a.engine
        .forget_sessions_here(&[TOKEN.to_string()], T0 + 15_000)
        .unwrap();
    a.engine.flush(T0 + 19_000, false).unwrap();
    assert_eq!(
        b.engine.claim_home(TOKEN, from, T0 + 20_000).unwrap(),
        Claim::Gone
    );
}

#[test]
fn a_late_deletion_leaves_the_record_to_the_machine_that_claimed_it() {
    // The machine that deletes reads of the claim from the refused write, or
    // from the feed before it writes.
    for from_the_feed in [false, true] {
        let world = World::new();
        let (a, b, _) = three(&world);
        let from = a.engine.this_device().unwrap();
        a.engine
            .forget_sessions_here(&[TOKEN.to_string()], T0 + 15_000)
            .unwrap();
        assert_eq!(
            b.engine.claim_home(TOKEN, from, T0 + 16_000).unwrap(),
            Claim::Claimed
        );
        if from_the_feed {
            a.engine.pull(T0 + 17_000).unwrap();
        }
        a.engine.flush(T0 + 19_000, true).unwrap();
        a.engine.flush(T0 + 29_000, true).unwrap();
        let id = b.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
        assert!(!world.named("session", &id).unwrap().deleted);
        assert_eq!(
            a.engine.moved_away().unwrap()[0].to,
            b.engine.this_device().unwrap()
        );
        b.engine.pull(T0 + 30_000).unwrap();
        assert_eq!(b.engine.homed_here().unwrap(), [TOKEN]);
    }
}

#[test]
fn the_requests_carried_leave_out_the_oldest_where_the_record_would_be_too_large() {
    let world = World::new();
    let (a, b, _) = three(&world);
    let project = a.engine.project_id(&chord()).unwrap();
    let origin = Origin {
        project_root: "/Users/sam/code/chord".into(),
        folder: "/Users/sam/code/chord".into(),
        home: "/Users/sam".into(),
        platform: Platform::Macos,
    };
    // Each near 100 KiB: the three together are over the record's limit.
    let asked = |request: &str| {
        json!({
            "asked": {
                "type": "questionAsked",
                "request": request,
                "questions": [{ "question": "x".repeat(100 * 1024) }],
            },
            "at": T0 + 150,
        })
    };
    let asks = vec![asked("q1"), asked("q2"), asked("q3")];
    a.engine
        .publish_conversation(
            TOKEN,
            &project,
            &Default::default(),
            &Conversation::new(1, json!({"session": "c0ffee"})),
            &Version::new("2.1.0"),
            &origin,
            &asks,
            T0 + 200,
        )
        .unwrap()
        .unwrap();
    a.engine.flush(T0 + 10_000, false).unwrap();
    b.engine.pull(T0 + 11_000).unwrap();
    let carried = b.engine.carried_asks(TOKEN).unwrap();
    assert_eq!(carried, asks[1..], "the newest that fit");
    let held = b.engine.carrying(TOKEN).unwrap().unwrap();
    assert_eq!(held.version, Some(Version::new("2.1.0")));
}

/// An offer made for the machine that takes it.
fn made(offer: &crate::account_sync::moving::Transfer) -> crate::account_sync::moving::Taking<'_> {
    crate::account_sync::moving::Taking {
        offer,
        found: false,
    }
}

fn offer(a: &Machine, b: &Machine) -> crate::account_sync::moving::Transfer {
    use crate::account_sync::moving::{Change, Transfer};
    let project = a.engine.project_id(&chord()).unwrap();
    let checkpoint = crate::account_sync::conversations::Checkpoint {
        stream: Some("AAAAAAAAAAAAAAAAAAAAAA".parse().unwrap()),
        parts: vec![(1, [7; 32])],
        ..Default::default()
    };
    a.engine
        .publish_conversation(
            TOKEN,
            &project,
            &checkpoint,
            &Conversation::new(1, json!({"session":"c0ffee"})),
            &Version::new("2.1.0"),
            &Origin {
                project_root: "/work".into(),
                folder: "/work".into(),
                home: "/home".into(),
                platform: Platform::current(),
            },
            &[],
            T0 + 7000,
        )
        .unwrap()
        .unwrap();
    a.engine.flush(T0 + 8000, true).unwrap();
    b.engine.pull(T0 + 9000).unwrap();
    let stream = b.engine.carrying(TOKEN).unwrap().unwrap().stream.unwrap();
    let ticket = Transfer {
        details: None,
        id: uuid::Uuid::new_v4().to_string(),
        from: a.engine.this_device().unwrap().to_string(),
        target: b.engine.this_device().unwrap().to_string(),
        stream: json!({"id":stream.id,"head":stream.head,"seq":stream.seq}),
        work: None,
        snapshot: None,
        queue: vec![json!({"text":"still waiting"})],
        asks: vec![],
    };
    assert_eq!(
        a.engine
            .change_home(
                TOKEN,
                a.engine.this_device().unwrap(),
                Change::Offer(&ticket),
                T0 + 10000
            )
            .unwrap(),
        Claim::Claimed
    );
    ticket
}

#[test]
fn two_movers_cannot_take_one_offer_or_substitute_their_own_heads() {
    use crate::account_sync::moving::Change;
    let world = World::new();
    let (a, b, c) = three(&world);
    let from = a.engine.this_device().unwrap();
    let ticket = offer(&a, &b);
    let mut wrong = ticket.clone();
    wrong.queue.clear();
    assert_eq!(
        b.engine
            .change_home(
                TOKEN,
                from,
                Change::Take(Some(made(&wrong)), None),
                T0 + 11000
            )
            .unwrap(),
        Claim::Changed
    );
    wrong = ticket.clone();
    wrong.stream["head"] = json!("0".repeat(64));
    assert_eq!(
        b.engine
            .change_home(
                TOKEN,
                from,
                Change::Take(Some(made(&wrong)), None),
                T0 + 11000
            )
            .unwrap(),
        Claim::Changed
    );
    assert_eq!(
        c.engine.claim_home(TOKEN, from, T0 + 11000).unwrap(),
        Claim::Changed
    );
    std::thread::scope(|scope| {
        let take = |machine: &Machine| {
            machine
                .engine
                .change_home(
                    TOKEN,
                    from,
                    Change::Take(Some(made(&ticket)), None),
                    T0 + 12000,
                )
                .unwrap()
        };
        let other = scope.spawn(move || take(&c));
        assert_eq!(take(&b), Claim::Claimed);
        assert_ne!(other.join().unwrap(), Claim::Claimed);
    });
    let home = b.engine.this_device().unwrap();
    assert_eq!(
        a.engine
            .change_home(TOKEN, from, Change::Release, T0 + 13000)
            .unwrap(),
        Claim::Moved(home)
    );
    assert_eq!(
        b.engine
            .change_home(
                TOKEN,
                from,
                Change::Take(Some(made(&ticket)), None),
                T0 + 14000
            )
            .unwrap(),
        Claim::Claimed
    );
    let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    assert_eq!(
        value_of(&world.held_named("session", &id).unwrap(), "carried"),
        json!([ticket.id])
    );
}

#[test]
fn cancelling_and_claiming_the_same_move_choose_one_home_even_after_retry() {
    use crate::account_sync::moving::Change;
    for race in [false, true] {
        let world = World::new();
        let (a, b, _) = three(&world);
        let from = a.engine.this_device().unwrap();
        let ticket = offer(&a, &b);
        let cancel = || {
            a.engine
                .change_home(TOKEN, from, Change::Release, T0 + 11000)
                .unwrap()
        };
        let take = || {
            b.engine
                .change_home(
                    TOKEN,
                    from,
                    Change::Take(Some(made(&ticket)), None),
                    T0 + 11000,
                )
                .unwrap()
        };
        let (released, claimed) = if race {
            std::thread::scope(|scope| {
                let other = scope.spawn(cancel);
                let claimed = take();
                (other.join().unwrap(), claimed)
            })
        } else {
            (cancel(), take())
        };
        assert_ne!(released == Claim::Claimed, claimed == Claim::Claimed);
        assert_eq!(take(), claimed);
        assert_eq!(cancel(), released);
        let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
        let home = if released == Claim::Claimed {
            from
        } else {
            b.engine.this_device().unwrap()
        };
        assert_eq!(
            value_of(&world.held_named("session", &id).unwrap(), "home"),
            json!(home.to_string())
        );
    }
}

#[test]
fn a_plain_claim_takes_a_standing_offer_along_and_passes_over_a_stale_one() {
    use crate::account_sync::moving::{Change, Taking};
    let world = World::new();
    let (a, b, c) = three(&world);
    let from = a.engine.this_device().unwrap();
    let ticket = offer(&a, &b);
    c.engine.pull(T0 + 11000).unwrap();
    let found = c.engine.carrying(TOKEN).unwrap().unwrap().offer.unwrap();
    assert_eq!(found, ticket);
    let taking = Taking {
        offer: &found,
        found: true,
    };
    assert_eq!(
        c.engine
            .change_home(TOKEN, from, Change::Take(Some(taking), None), T0 + 12000)
            .unwrap(),
        Claim::Claimed
    );
    assert_eq!(
        b.engine
            .change_home(
                TOKEN,
                from,
                Change::Take(Some(made(&ticket)), None),
                T0 + 13000
            )
            .unwrap(),
        Claim::Moved(c.engine.this_device().unwrap())
    );
    a.engine.pull(T0 + 14000).unwrap();
    assert!(a.engine.queue_carried(TOKEN, &ticket.id).unwrap());

    // An earlier version leaves the offer in the record it claims.
    let world = World::new();
    let (a, b, c) = three(&world);
    let ticket = offer(&a, &b);
    b.engine.claim_leaving_the_offer(TOKEN, T0 + 12000).unwrap();
    b.engine.flush(T0 + 20000, true).unwrap();
    c.engine.pull(T0 + 21000).unwrap();
    assert!(c.engine.carrying(TOKEN).unwrap().unwrap().offer.is_none());
    let home = b.engine.this_device().unwrap();
    assert_eq!(
        c.engine.claim_home(TOKEN, home, T0 + 22000).unwrap(),
        Claim::Claimed
    );
    a.engine.pull(T0 + 23000).unwrap();
    assert!(!a.engine.queue_carried(TOKEN, &ticket.id).unwrap());
    let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    let held = world.held_named("session", &id).unwrap();
    assert_eq!(value_of(&held, "transfer"), json!(null));
}
