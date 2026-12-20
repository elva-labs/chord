//! Cost of one part where one turn is long: `calls` calls of 4 KB of output.
//! Run from the workspace:
//!   cargo run --release -p chord-core --example history_long_turn_cost
use chord_core::history_part::{read, Read};
use chord_core::integrated::{Event, History, Said, ToolKind};
use std::time::Instant;
fn main() {
    for calls in [500usize, 1000, 2000, 4000] {
        let mut s = 5u64;
        let mut h = History::default();
        let mut push = |event| {
            h.items.push(Said {
                at: 1,
                model: None,
                event,
            })
        };
        push(Event::TurnStarted { messages: vec![] });
        for n in 0..calls {
            let call = format!("toolu_{n:020}");
            push(Event::ToolStarted {
                call: call.clone(),
                parent: None,
                name: "Bash".into(),
                kind: ToolKind::Command,
            });
            push(Event::ToolInput {
                call: call.clone(),
                parent: None,
                delta: None,
                input: Some(serde_json::json!({"command": format!("cargo test {n}")})),
                truncated: false,
            });
            let output = (0..4000)
                .map(|_| {
                    s ^= s << 13;
                    s ^= s >> 7;
                    s ^= s << 17;
                    (b'a' + (s % 26) as u8) as char
                })
                .collect();
            push(Event::ToolFinished {
                call,
                parent: None,
                output,
                error: false,
                truncated: false,
                changes: vec![],
            });
        }
        let bytes = serde_json::to_vec(&h).unwrap().len();
        let time = Instant::now();
        let part = read(h.clone(), Read::default()).unwrap();
        println!(
            "{calls} calls, {} MB: one part {:?}, {} items, shortened {}",
            bytes / 1_000_000,
            time.elapsed(),
            part["items"].as_array().unwrap().len(),
            part["part"]["shortened"]
        );
    }
}
