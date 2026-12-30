//! Subagent additions and prefix changes across bounded history reads.
use crate::history_part::{read, Read};
use serde_json::{json, Value};

/// Subagent transcript changes invalidate a kept read of an unchanged session file.
#[test]
fn what_a_subagent_wrote_since_is_read() {
    let home = crate::scratch::Scratch::new("review909c-subagent");
    let path = home.path().join("s.jsonl");
    let line = |uuid: &str, parent: Option<&str>, kind: &str, body: Value| {
        json!({"type":kind,"uuid":uuid,"parentUuid":parent,"timestamp":"2026-03-04T10:00:00.000Z","message":body}).to_string() + "\n"
    };
    std::fs::write(&path, [
        line("u-1", None, "user", json!({"role":"user","content":"Go"})),
        line("a-1", Some("u-1"), "assistant", json!({"id":"m-1","content":[{"type":"tool_use","id":"call-1","name":"Task","input":{"prompt":"Look"}}],"stop_reason":"tool_use"})),
    ].concat()).unwrap();
    let folder = home.path().join("s").join("subagents");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("agent-1.meta.json"),
        json!({"toolUseId":"call-1"}).to_string(),
    )
    .unwrap();
    let said = |words: &str| {
        line(
            "x",
            None,
            "assistant",
            json!({"id":words,"content":[{"type":"text","text":words}]}),
        )
    };
    std::fs::write(folder.join("agent-1.jsonl"), said("Looking")).unwrap();
    let text =
        || serde_json::to_string(&crate::claude_history::read_from(&path, None, true)).unwrap();
    assert!(text().contains("Looking"));
    std::fs::write(
        folder.join("agent-1.jsonl"),
        said("Looking") + &said("Found it"),
    )
    .unwrap();
    assert!(
        text().contains("Found it"),
        "the read before the subagent went on was given again"
    );
}

/// Pages of one long turn, both ways, hold every item once and in order.
#[test]
fn pages_of_a_split_turn_hold_every_item_once() {
    use crate::integrated::{Event, History, Outcome, Said};
    let mut s = 9u64;
    let mut history = History::default();
    let mut push = |event| {
        history.items.push(Said {
            at: 1,
            model: None,
            event,
        })
    };
    for turn in 0..3 {
        push(Event::TurnStarted { messages: vec![] });
        for at in 0..40 {
            let text = (0..9000)
                .map(|_| {
                    s ^= s << 13;
                    s ^= s >> 7;
                    s ^= s << 17;
                    (b' ' + (s % 95) as u8) as char
                })
                .collect();
            push(Event::Text {
                complete_reply: false,
                may_offer_command: false,
                block: format!("{turn}-{at}"),
                text,
                done: true,
                parent: None,
            });
        }
        push(Event::TurnEnded {
            outcome: Outcome::Done,
            error: None,
            duration_ms: None,
            usage: None,
            total_cost_usd: None,
            activity: None,
        });
    }
    let ids = |v: &Value| {
        v["part"]["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let mut part = read(history.clone(), Read::default()).unwrap();
    let (mut all, mut pages) = (ids(&part), 1);
    while part["part"]["before"] == true {
        part = read(
            history.clone(),
            Read {
                before: Some(all[0].clone()),
                after: None,
            },
        )
        .unwrap();
        all = [ids(&part), all].concat();
        pages += 1;
        assert!(pages < 200);
    }
    assert_eq!(all.len(), history.items.len());
    let mut forward = vec![all[0].clone()];
    loop {
        let part = read(
            history.clone(),
            Read {
                before: None,
                after: forward.last().cloned(),
            },
        )
        .unwrap();
        forward.extend(ids(&part));
        if part["part"]["after"] == false {
            break;
        }
    }
    eprintln!("{pages} pages back");
    assert_eq!(forward, all);
}

/// New subagent lines preceding a cursor arrive with subsequent deltas.
#[test]
fn what_joins_after_a_cursor_is_what_a_whole_read_gives() {
    let home = crate::scratch::Scratch::new("review909c-parallel");
    let path = home.path().join("s.jsonl");
    let line = |uuid: &str, parent: Option<&str>, kind: &str, body: Value| {
        json!({"type":kind,"uuid":uuid,"parentUuid":parent,"timestamp":"2026-03-04T10:00:00.000Z","message":body}).to_string() + "\n"
    };
    let task = |id: &str| json!({"type":"tool_use","id":id,"name":"Task","input":{"prompt":id}});
    let result = |id: &str| json!({"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":"ok"}]});
    let mut main = line("u-1", None, "user", json!({"role":"user","content":"Go"}))
        + &line(
            "a-1",
            Some("u-1"),
            "assistant",
            json!({"id":"m-1","content":[task("call-1"), task("call-2")],"stop_reason":"tool_use"}),
        );
    std::fs::write(&path, &main).unwrap();
    let folder = home.path().join("s").join("subagents");
    std::fs::create_dir_all(&folder).unwrap();
    let said = |words: &str| {
        line(
            "x",
            None,
            "assistant",
            json!({"id":words,"content":[{"type":"text","text":words}]}),
        )
    };
    for n in ["1", "2"] {
        std::fs::write(
            folder.join(format!("agent-{n}.meta.json")),
            json!({"toolUseId":format!("call-{n}")}).to_string(),
        )
        .unwrap();
        std::fs::write(
            folder.join(format!("agent-{n}.jsonl")),
            said(&format!("{n} begins")),
        )
        .unwrap();
    }
    let whole = || {
        read(
            crate::claude_history::read_from(&path, None, true),
            Read::default(),
        )
        .unwrap()
    };
    let first = whole();
    std::fs::write(
        folder.join("agent-1.jsonl"),
        said("1 begins") + &said("1 found the fault"),
    )
    .unwrap();
    // The main file grows as well, so the kept read is not what answers here.
    main += &(line("r-1", Some("a-1"), "user", result("call-1"))
        + &line("r-2", Some("r-1"), "user", result("call-2")));
    std::fs::write(&path, &main).unwrap();
    let cursor = first["part"]["ids"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let next = read(
        crate::claude_history::read_from(&path, None, true),
        Read {
            before: None,
            after: Some(cursor),
        },
    )
    .unwrap();
    assert_eq!(next["part"]["missing"], false);
    let joined = [
        first["items"].as_array().unwrap().clone(),
        next["items"].as_array().unwrap().clone(),
    ]
    .concat();
    assert!(serde_json::to_string(&whole())
        .unwrap()
        .contains("1 found the fault"));
    assert!(
        serde_json::to_string(&joined)
            .unwrap()
            .contains("1 found the fault"),
        "the joined parts lack what the first subagent said"
    );
}
/// New subagent lines preceding a cursor arrive with subsequent deltas.
#[test]
fn running_subagents_deliver_additions_without_resetting() {
    let home = crate::scratch::Scratch::new("review909c-parallel");
    let path = home.path().join("s.jsonl");
    let line = |uuid: &str, parent: Option<&str>, kind: &str, body: Value| {
        json!({"type":kind,"uuid":uuid,"parentUuid":parent,"timestamp":"2026-03-04T10:00:00.000Z","message":body}).to_string() + "\n"
    };
    let task = |id: &str| json!({"type":"tool_use","id":id,"name":"Task","input":{"prompt":id}});
    let main = line("u-1", None, "user", json!({"role":"user","content":"Go"}))
        + &line(
            "a-1",
            Some("u-1"),
            "assistant",
            json!({"id":"m-1","content":[task("call-1"), task("call-2")],"stop_reason":"tool_use"}),
        );
    std::fs::write(&path, &main).unwrap();
    let folder = home.path().join("s").join("subagents");
    std::fs::create_dir_all(&folder).unwrap();
    let said = |words: &str| {
        line(
            "x",
            None,
            "assistant",
            json!({"id":words,"content":[{"type":"text","text":words}]}),
        )
    };
    for n in ["1", "2"] {
        std::fs::write(
            folder.join(format!("agent-{n}.meta.json")),
            json!({"toolUseId":format!("call-{n}")}).to_string(),
        )
        .unwrap();
        std::fs::write(
            folder.join(format!("agent-{n}.jsonl")),
            said(&format!("{n} begins")),
        )
        .unwrap();
    }
    let whole = || {
        read(
            crate::claude_history::read_from(&path, None, true),
            Read::default(),
        )
        .unwrap()
    };
    let first = whole();
    std::fs::write(
        folder.join("agent-1.jsonl"),
        said("1 begins") + &said("1 found the fault"),
    )
    .unwrap();
    let cursor = first["part"]["ids"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let next = read(
        crate::claude_history::read_from(&path, None, true),
        Read {
            before: None,
            after: Some(cursor),
        },
    )
    .unwrap();
    assert_eq!(next["part"]["missing"], false);
    let joined = [
        first["items"].as_array().unwrap().clone(),
        next["items"].as_array().unwrap().clone(),
    ]
    .concat();
    assert!(serde_json::to_string(&whole())
        .unwrap()
        .contains("1 found the fault"));
    assert!(
        serde_json::to_string(&joined)
            .unwrap()
            .contains("1 found the fault"),
        "the joined parts lack what the first subagent said"
    );
    let cursor = next["part"]["cursor"].as_str().unwrap().to_string();
    std::fs::write(
        folder.join("agent-1.jsonl"),
        said("1 begins") + &said("1 found the fault") + &said("1 fixed it"),
    )
    .unwrap();
    let again = read(
        crate::claude_history::read_from(&path, None, true),
        Read {
            before: None,
            after: Some(cursor),
        },
    )
    .unwrap();
    assert_eq!(again["part"]["missing"], false);
    assert!(serde_json::to_string(&again)
        .unwrap()
        .contains("1 fixed it"));
    let quiet = read(
        crate::claude_history::read_from(&path, None, true),
        Read {
            before: None,
            after: Some(again["part"]["cursor"].as_str().unwrap().into()),
        },
    )
    .unwrap();
    assert_eq!(quiet["part"]["missing"], false);
    assert!(quiet["items"].as_array().unwrap().is_empty());
}

#[test]
fn a_changed_prefix_returns_missing_even_when_the_last_item_survives() {
    use crate::integrated::{Event, History, Said};
    let mut history = History::default();
    for n in 0..3 {
        history.items.push(Said {
            at: n,
            model: None,
            event: Event::Text {
                complete_reply: false,
                may_offer_command: false,
                block: n.to_string(),
                text: n.to_string(),
                done: true,
                parent: None,
            },
        });
    }
    let first = read(history.clone(), Read::default()).unwrap();
    let cursor = first["part"]["ids"][2].as_str().unwrap().to_string();
    if let Event::Text { text, .. } = &mut history.items[0].event {
        *text = "changed".into();
    }
    let next = read(
        history,
        Read {
            before: None,
            after: Some(cursor),
        },
    )
    .unwrap();
    assert_eq!(next["part"]["missing"], true);
}
