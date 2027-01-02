//! History cursor stability, bounded pages and transcript read costs.
use crate::history_part::{read, Read, COMPRESSED_BYTES};
use crate::integrated::{
    ChangeKind, Event, FileChange, History, Hunk, MessageState, Outcome, Said, ToolKind,
};
use serde_json::{json, Value};
use std::time::Instant;

fn said(at: u64, event: Event) -> Said {
    Said {
        at,
        model: None,
        event,
    }
}
fn ended() -> Event {
    Event::TurnEnded {
        outcome: Outcome::Done,
        error: None,
        duration_ms: None,
        usage: None,
        total_cost_usd: None,
        activity: None,
    }
}
fn text(block: &str, text: String) -> Event {
    Event::Text {
        complete_reply: false,
        may_offer_command: false,
        block: block.into(),
        text,
        done: true,
        parent: None,
    }
}
fn message(id: &str, words: &str) -> Event {
    Event::Message {
        author: None,
        sender: None,
        message: id.into(),
        state: MessageState::Sent,
        error: None,
        text: Some(words.into()),
        images: vec![],
        goal: false,
        by: None,
        written: None,
        waits: None,
    }
}
struct Noise(u64);
impl Noise {
    fn words(&mut self, size: usize) -> String {
        (0..size)
            .map(|_| {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                (b' ' + (self.0 % 95) as u8) as char
            })
            .collect()
    }
    fn id(&mut self) -> String {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        format!("toolu_{:016x}", self.0)
    }
}
fn ids(answer: &Value) -> Vec<String> {
    answer["part"]["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}
fn after(id: &str) -> Read {
    Read {
        before: None,
        after: Some(id.into()),
    }
}
fn before(id: &str) -> Read {
    Read {
        before: Some(id.into()),
        after: None,
    }
}

/// An inferred end keeps the last entry's time when another message arrives.
#[test]
fn the_cursor_of_an_idle_claude_conversation_survives_the_next_message() {
    let home = crate::scratch::Scratch::new("review909b-claude-cursor");
    let path = home.path().join("s.jsonl");
    let line = |uuid: &str, parent: Option<&str>, at: &str, kind: &str, body: Value| {
        json!({"type":kind,"uuid":uuid,"parentUuid":parent,"timestamp":at,"message":body})
            .to_string()
    };
    let mut lines = vec![
        line(
            "11111111-1111-4111-8111-111111111111",
            None,
            "2026-03-04T10:00:00.000Z",
            "user",
            json!({"role":"user","content":"One"}),
        ),
        line(
            "a-1",
            Some("11111111-1111-4111-8111-111111111111"),
            "2026-03-04T10:00:05.000Z",
            "assistant",
            json!({"id":"m-1","content":[{"type":"text","text":"First"}],"stop_reason":"end_turn"}),
        ),
    ];
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    let first = read(
        crate::claude_history::read_from(&path, None, true),
        Read::default(),
    )
    .unwrap();
    lines.push(line(
        "22222222-2222-4222-8222-222222222222",
        Some("a-1"),
        "2026-03-04T10:07:00.000Z",
        "user",
        json!({"role":"user","content":"Two"}),
    ));
    lines.push(line(
        "a-2",
        Some("22222222-2222-4222-8222-222222222222"),
        "2026-03-04T10:07:05.000Z",
        "assistant",
        json!({"id":"m-2","content":[{"type":"text","text":"Second"}],"stop_reason":"end_turn"}),
    ));
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    let delta = read(
        crate::claude_history::read_from(&path, None, true),
        after(ids(&first).last().unwrap()),
    )
    .unwrap();
    eprintln!(
        "last before: {}\nsame item now: {}",
        first["items"][3],
        serde_json::to_value(&crate::claude_history::read_from(&path, None, true).items[3])
            .unwrap()
    );
    assert_eq!(delta["part"]["missing"], false);
}

/// A turn with many file edits remains readable within bounded pages.
#[test]
fn a_turn_with_large_diffs_can_be_read() {
    let mut noise = Noise(7);
    let mut history = History::default();
    history.items.push(said(1, message("m", "Build it")));
    history.items.push(said(
        1,
        Event::TurnStarted {
            messages: vec!["m".into()],
        },
    ));
    for at in 0..12 {
        let call = noise.id();
        history.items.push(said(
            2,
            Event::ToolFinished {
                call,
                parent: None,
                output: "ok".into(),
                error: false,
                truncated: false,
                changes: vec![FileChange {
                    path: format!("src/{at}.rs"),
                    kind: ChangeKind::Update,
                    to: None,
                    content: None,
                    truncated: false,
                    hunks: vec![Hunk {
                        old_start: 1,
                        old_lines: 1,
                        new_start: 1,
                        new_lines: 120,
                        lines: (0..120).map(|_| format!("+{}", noise.words(60))).collect(),
                    }],
                }],
            },
        ));
    }
    history.items.push(said(3, text("b", "Done.".into())));
    history.items.push(said(3, ended()));
    let answer = read(history, Read::default());
    assert!(answer.is_ok(), "{:?}", answer.err());
}

fn long_turn(calls: usize, output: usize) -> History {
    let mut noise = Noise(11);
    let mut history = History::default();
    history.items.push(said(
        1,
        message(
            "m",
            "Please work through the whole backlog and report back.",
        ),
    ));
    history.items.push(said(
        1,
        Event::TurnStarted {
            messages: vec!["m".into()],
        },
    ));
    for at in 0..calls {
        let call = noise.id();
        history.items.push(said(
            at as u64 * 997,
            Event::ToolStarted {
                call: call.clone(),
                parent: None,
                name: "Bash".into(),
                kind: ToolKind::Command,
            },
        ));
        history.items.push(said(
            at as u64 * 997,
            Event::ToolInput {
                call: call.clone(),
                parent: None,
                delta: None,
                input: Some(json!({"command": format!("cargo test {at}")})),
                truncated: false,
            },
        ));
        history.items.push(said(
            at as u64 * 997 + 400,
            Event::ToolFinished {
                call,
                parent: None,
                output: noise.words(output),
                error: false,
                truncated: false,
                changes: vec![],
            },
        ));
    }
    history.items.push(said(
        9_999_999,
        text(
            "b",
            format!(
                "Everything is done. {}",
                "The report says what was built and what is left. ".repeat(20)
            ),
        ),
    ));
    history.items.push(said(9_999_999, ended()));
    history
}

#[test]
fn a_turn_of_many_calls_can_be_read() {
    for calls in [100, 200, 300, 400, 500, 700] {
        let answer = read(long_turn(calls, 200), Read::default());
        eprintln!(
            "{calls} calls, {} items: {:?}",
            calls * 3 + 4,
            answer.as_ref().map(|_| "read").map_err(|e| e.clone())
        );
    }
    assert!(read(long_turn(700, 200), Read::default()).is_ok());
}

/// Tool details give way before the words of the user or agent.
#[test]
fn the_answer_of_a_long_turn_stays_readable() {
    let answer = read(long_turn(200, 2_000), Read::default()).unwrap();
    let items = answer["items"].as_array().unwrap();
    let last = items[items.len() - 2]["event"]["text"].as_str().unwrap();
    eprintln!("message: {:?}\nanswer: {last:?}", items[0]["event"]["text"]);
    assert!(
        last.len() > 500,
        "{} bytes of the answer are left",
        last.len()
    );
}

/// A cursor inside a unit still names the exact boundary of earlier items.
#[test]
fn nothing_is_skipped_before_a_cursor_inside_a_unit() {
    let mut history = History::default();
    for at in 0..3u64 {
        let id = format!("m{at}");
        history
            .items
            .push(said(at * 10, message(&id, &format!("Question {at}"))));
        history
            .items
            .push(said(at * 10 + 1, Event::TurnStarted { messages: vec![id] }));
        history.items.push(said(
            at * 10 + 2,
            text(&format!("b{at}"), format!("Answer {at}")),
        ));
        history.items.push(said(at * 10 + 3, ended()));
        history.items.push(said(
            at * 10 + 4,
            Event::Compacted {
                reason: None,
                tokens_before: None,
                tokens_after: None,
            },
        ));
    }
    let whole = read(history.clone(), Read::default()).unwrap();
    // The cache drops through the end of the second turn: item 9 is first.
    let cursor = ids(&whole)[9].clone();
    let earlier = read(history, before(&cursor)).unwrap();
    assert_eq!(
        earlier["items"].as_array().unwrap().len(),
        9,
        "of the 9 items before the cursor"
    );
}

#[test]
fn many_small_turns_cost() {
    let mut noise = Noise(3);
    let mut history = History::default();
    for at in 0..4000u64 {
        let id = noise.id();
        history.items.push(said(at, message(&id, "yes")));
        history
            .items
            .push(said(at, Event::TurnStarted { messages: vec![id] }));
        history
            .items
            .push(said(at, text(&noise.id(), "ok".repeat(8))));
        history.items.push(said(at, ended()));
    }
    let time = Instant::now();
    let answer = read(history, Read::default()).unwrap();
    eprintln!(
        "16,000 items in small turns: {:?}, {} items in the part (bound {COMPRESSED_BYTES})",
        time.elapsed(),
        answer["items"].as_array().unwrap().len()
    );
}

/// A transcript of about 35 MB: what one part costs the host.
#[test]
fn one_part_of_a_35_mb_transcript_cost() {
    let home = crate::scratch::Scratch::new("review909b-35mb");
    let path = home.path().join("s.jsonl");
    let mut noise = Noise(5);
    let mut out = String::new();
    let mut parent: Option<String> = None;
    let mut turn = 0;
    while out.len() < 35_000_000 {
        turn += 1;
        let (u, a, t, b) = (
            format!("u-{turn}"),
            format!("a-{turn}"),
            format!("t-{turn}"),
            format!("b-{turn}"),
        );
        let call = noise.id();
        let at = format!(
            "2026-03-{:02}T{:02}:{:02}:{:02}.000Z",
            1 + turn / 86400,
            turn / 3600 % 24,
            turn / 60 % 60,
            turn % 60
        );
        for (kind, uuid, up, body) in [
            (
                "user",
                &u,
                parent.clone(),
                json!({"role":"user","content":format!("Question {turn}")}),
            ),
            (
                "assistant",
                &a,
                Some(u.clone()),
                json!({"id":a,"content":[{"type":"tool_use","id":call,"name":"Bash","input":{"command":"ls"}}],"stop_reason":"tool_use"}),
            ),
            (
                "user",
                &t,
                Some(a.clone()),
                json!({"role":"user","content":[{"type":"tool_result","tool_use_id":call,"content":noise.words(8000)}]}),
            ),
            (
                "assistant",
                &b,
                Some(t.clone()),
                json!({"id":b,"content":[{"type":"text","text":noise.words(1500)}],"stop_reason":"end_turn"}),
            ),
        ] {
            out.push_str(
                &json!({"type":kind,"uuid":uuid,"parentUuid":up,"timestamp":at,"message":body})
                    .to_string(),
            );
            out.push('\n');
        }
        parent = Some(b);
    }
    std::fs::write(&path, &out).unwrap();
    let time = Instant::now();
    let history = crate::claude_history::read_from(&path, None, true);
    let parsed = time.elapsed();
    let items = history.items.len();
    let part = read(history, Read::default()).unwrap();
    eprintln!(
        "{} MB, {items} items: transcript {parsed:?}, selection {:?}, {} items in the part",
        out.len() / 1_000_000,
        time.elapsed() - parsed,
        part["items"].as_array().unwrap().len()
    );
}

#[test]
fn oversized_turn_pages_advance_without_gaps_or_duplicates() {
    let history = long_turn(700, 200);
    let mut page = read(history.clone(), Read::default()).unwrap();
    let mut seen = std::collections::HashSet::new();
    loop {
        let bytes = serde_json::to_vec(&page).unwrap();
        assert!(bytes.len() <= 512 * 1024);
        assert!(zstd::bulk::compress(&bytes, 3).unwrap().len() <= COMPRESSED_BYTES);
        let cursors = ids(&page);
        assert!(!cursors.is_empty());
        for cursor in &cursors {
            assert!(seen.insert(cursor.clone()));
        }
        if page["part"]["before"] != true {
            break;
        }
        page = read(history.clone(), before(&cursors[0])).unwrap();
    }
    assert_eq!(seen.len(), history.items.len());
    let mut count = page["items"].as_array().unwrap().len();
    while page["part"]["after"] == true {
        let cursor = ids(&page).last().unwrap().clone();
        page = read(history.clone(), after(&cursor)).unwrap();
        assert!(!ids(&page).contains(&cursor));
        count += page["items"].as_array().unwrap().len();
    }
    assert_eq!(count, history.items.len());
}

#[test]
fn cursors_ignore_model_and_duration_filled_in_later() {
    let mut history = long_turn(1, 10);
    let original = read(history.clone(), Read::default()).unwrap();
    history.items[1].model = Some("known later".into());
    if let Event::TurnEnded { duration_ms, .. } = &mut history.items.last_mut().unwrap().event {
        *duration_ms = Some(999);
    }
    for cursor in ids(&original) {
        assert_eq!(
            read(history.clone(), after(&cursor)).unwrap()["part"]["missing"],
            false
        );
    }
}

#[test]
fn a_single_structural_item_stays_within_the_byte_bound() {
    let mut noise = Noise(83);
    let history = History {
        cut: false,
        items: vec![said(
            1,
            Event::TurnStarted {
                messages: (0..10000).map(|_| noise.id()).collect(),
            },
        )],
    };
    let answer = read(history, Read::default()).unwrap();
    let bytes = serde_json::to_vec(&answer).unwrap();
    assert!(bytes.len() <= 512 * 1024);
    assert!(zstd::bulk::compress(&bytes, 3).unwrap().len() <= COMPRESSED_BYTES);
    assert_eq!(ids(&answer).len(), 1);
}

#[test]
fn a_split_turn_keeps_its_first_cursor_through_compaction_and_reconnect() {
    let mut history = long_turn(400, 200);
    let mut taken = message("extra", "Check the other path too");
    if let Event::Message { state, .. } = &mut taken {
        *state = MessageState::Taken;
    }
    history.items.insert(
        602,
        said(
            199000,
            Event::Compacted {
                reason: None,
                tokens_before: None,
                tokens_after: None,
            },
        ),
    );
    history.items.insert(603, said(199001, taken));
    let tail = read(history.clone(), Read::default()).unwrap();
    assert_eq!(tail["part"]["before"], true);
    let quiet = read(history.clone(), after(ids(&tail).last().unwrap())).unwrap();
    assert_eq!(quiet["items"], json!([]));
    let mut page = tail;
    let mut events = Vec::new();
    loop {
        let first = ids(&page)[0].clone();
        let mut items = page["items"].as_array().unwrap().clone();
        items.append(&mut events);
        events = items;
        if page["part"]["before"] != true {
            assert_eq!(quiet["part"]["first"], first);
            break;
        }
        page = read(history.clone(), before(&first)).unwrap();
    }
    assert_eq!(
        events,
        serde_json::to_value(history.items)
            .unwrap()
            .as_array()
            .unwrap()
            .clone()
    );
}
