//! Cost of one part of a synthetic 35 MB Claude Code transcript, outside of
//! test builds, whose retained-history limit is 64 KiB rather than 32 MiB.
//! Run:
//!   cargo run --release -p chord-core --example history_paging_read_cost
use chord_core::history_part::{read, Read};
use serde_json::json;
use std::time::Instant;
fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("a path to write the transcript to");
    let path = std::path::PathBuf::from(path);
    let mut s = 5u64;
    let mut words = |size: usize| -> String {
        (0..size)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                (b'a' + (s % 26) as u8) as char
            })
            .collect()
    };
    let mut out = String::new();
    let mut parent: Option<String> = None;
    let mut turn = 0u32;
    while out.len() < 35_000_000 {
        turn += 1;
        let (u, b) = (format!("u-{turn}"), format!("b-{turn}"));
        let at = format!(
            "2026-03-{:02}T{:02}:{:02}:{:02}.000Z",
            1 + turn / 86400,
            turn / 3600 % 24,
            turn / 60 % 60,
            turn % 60
        );
        let mut push = |kind: &str, uuid: &str, up: Option<String>, body: serde_json::Value| {
            out.push_str(
                &json!({"type":kind,"uuid":uuid,"parentUuid":up,"timestamp":at,"message":body})
                    .to_string(),
            );
            out.push('\n');
        };
        push(
            "user",
            &u,
            parent.clone(),
            json!({"role":"user","content":format!("Question {turn}")}),
        );
        let mut last = u;
        for n in 0..4 {
            let (a, t, call) = (
                format!("a-{turn}-{n}"),
                format!("t-{turn}-{n}"),
                format!("toolu_{turn}_{n}"),
            );
            push(
                "assistant",
                &a,
                Some(last.clone()),
                json!({"id":a,"content":[{"type":"tool_use","id":call,"name":"Bash","input":{"command":"ls"}}],"stop_reason":"tool_use"}),
            );
            push(
                "user",
                &t,
                Some(a.clone()),
                json!({"role":"user","content":[{"type":"tool_result","tool_use_id":call,"content":words(2000)}]}),
            );
            last = t;
        }
        push(
            "assistant",
            &b,
            Some(last),
            json!({"id":b,"content":[{"type":"text","text":words(800)}],"stop_reason":"end_turn"}),
        );
        parent = Some(b);
    }
    std::fs::write(&path, &out).unwrap();
    let (mut cursor, mut parts, mut items) = (None::<String>, 0, 0);
    let all = Instant::now();
    loop {
        let time = Instant::now();
        let history = chord_core::claude_history::read_from(&path, None, true);
        let parsed = time.elapsed();
        let whole = history.items.len();
        let answer = read(
            history,
            Read {
                before: cursor.clone(),
                after: None,
            },
        )
        .unwrap();
        parts += 1;
        items += answer["items"].as_array().unwrap().len();
        if parts <= 3 {
            println!("{} MB, {turn} turns, {whole} items: transcript {parsed:?}, selection {:?}, {} items in the part", out.len() / 1_000_000, time.elapsed() - parsed, answer["items"].as_array().unwrap().len());
        }
        if answer["part"]["before"] != true || parts == 40 {
            break;
        }
        cursor = Some(answer["part"]["ids"][0].as_str().unwrap().into());
    }
    println!("{parts} parts, {items} items read in {:?}", all.elapsed());
}
