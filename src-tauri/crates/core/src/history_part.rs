//! Turn-aligned history windows shared by all transcript readers.
use crate::integrated::{Event, History};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// About one second at 512 kbit/s, including room for record framing.
pub const COMPRESSED_BYTES: usize = 60 * 1024;
const PLAIN_BYTES: usize = 512 * 1024;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Read {
    pub before: Option<String>,
    pub after: Option<String>,
}

/// Cursors identify content, rather than a position that a rewind can reuse.
/// A changed or absent cursor returns the tail with `missing` set.
pub fn read(history: History, request: Read) -> Result<Value, String> {
    if request.before.is_some() && request.after.is_some() {
        return Err("Ask for history before or after an item, not both.".into());
    }
    let mut ids = Vec::with_capacity(history.items.len());
    let mut occurrences = std::collections::HashMap::new();
    for item in &history.items {
        let bytes = serde_json::to_vec(item).map_err(|e| e.to_string())?;
        let hash = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let count = occurrences.entry(hash.clone()).or_insert(0usize);
        ids.push(format!("{hash}:{count}"));
        *count += 1;
    }
    // A turn starts with the earliest message it answers. A message
    // queued inside the previous turn joins the two into one window unit.
    let mut messages = std::collections::HashMap::new();
    for (at, item) in history.items.iter().enumerate() {
        if let Event::Message {
            message,
            text: Some(_),
            ..
        } = &item.event
        {
            messages.entry(message.as_str()).or_insert(at);
        }
    }
    let mut edges = vec![0];
    let mut ended = None;
    for (at, item) in history.items.iter().enumerate() {
        match &item.event {
            Event::TurnStarted { messages: taken } => {
                let start = taken
                    .iter()
                    .filter_map(|id| messages.get(id.as_str()))
                    .copied()
                    .min()
                    .unwrap_or(at);
                if ended.is_some_and(|end| start > end) && edges.last() != Some(&start) {
                    edges.push(start);
                }
            }
            Event::TurnEnded { .. } => ended = Some(at),
            _ => {}
        }
    }
    let len = history.items.len();
    if edges.last() != Some(&len) {
        edges.push(len);
    }
    let named = request.before.as_ref().or(request.after.as_ref());
    let found = named.and_then(|id| ids.iter().position(|known| known == id));
    let missing = named.is_some() && found.is_none();
    let forward = request.after.is_some() && !missing;
    let mut start = 0;
    let mut end = len;
    if let Some(at) = found {
        if forward {
            start = *edges.iter().rev().find(|edge| **edge <= at).unwrap_or(&0);
            // A completed turn need not be sent again.
            if edges.contains(&(at + 1)) {
                start = at + 1;
            }
        } else {
            end = *edges.iter().rev().find(|edge| **edge <= at).unwrap_or(&0);
        }
    }
    let mut selected = if forward { start..start } else { end..end };
    let window = |range: std::ops::Range<usize>, shortened: bool| {
        json!({"items": &history.items[range.clone()], "cut": history.cut || range.start > 0 || shortened,
            "part": {"ids": &ids[range.clone()], "before": range.start > 0,
                "after": range.end < len, "missing": missing, "shortened": shortened}})
    };
    let fits = |value: &Value| -> Result<bool, String> {
        let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
        Ok(bytes.len() <= PLAIN_BYTES
            && zstd::bulk::compress(&bytes, 3)
                .map_err(|e| e.to_string())?
                .len()
                <= COMPRESSED_BYTES)
    };
    let candidates: Vec<_> = if forward {
        edges
            .iter()
            .copied()
            .filter(|edge| *edge > start && *edge <= end)
            .map(|edge| start..edge)
            .collect()
    } else {
        edges
            .iter()
            .rev()
            .copied()
            .filter(|edge| *edge < end && *edge >= start)
            .map(|edge| edge..end)
            .collect()
    };
    for range in candidates {
        if !fits(&window(range.clone(), false))? {
            break;
        }
        selected = range;
    }
    // An unusually large single turn is still represented as a whole turn.
    // Its verbose payloads are shortened, keeping the original cursor ids.
    if selected.is_empty() && start < end {
        selected = if forward {
            start..*edges.iter().find(|edge| **edge > start).unwrap_or(&end)
        } else {
            *edges
                .iter()
                .rev()
                .find(|edge| **edge < end)
                .unwrap_or(&start)..end
        };
        let mut answer = window(selected, true);
        let mut keep = 8192;
        while !fits(&answer)? {
            shorten(&mut answer["items"], keep);
            if keep == 0 {
                return Err("The turn has too many events to read in one part.".into());
            }
            keep /= 2;
        }
        return Ok(answer);
    }
    Ok(window(selected, false))
}

fn shorten(value: &mut Value, keep: usize) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(|v| shorten(v, keep)),
        Value::Object(values) => {
            for (key, value) in values {
                // Structural identifiers and event types remain intact.
                if matches!(
                    key.as_str(),
                    "text" | "output" | "delta" | "content" | "input" | "thinking"
                ) {
                    cut(value, keep);
                } else {
                    shorten(value, keep);
                }
            }
        }
        _ => {}
    }
}
fn cut(value: &mut Value, keep: usize) {
    match value {
        Value::String(text) if text.len() > keep => {
            let mut end = keep;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push('…');
        }
        Value::Object(values) => values.values_mut().for_each(|v| cut(v, keep)),
        Value::Array(values) => values.iter_mut().for_each(|v| cut(v, keep)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrated::{Outcome, Said};
    use std::time::Instant;

    fn transcript(turns: usize, size: usize) -> History {
        let mut state = 42u64;
        let mut history = History::default();
        for at in 0..turns {
            let text: String = (0..size)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    (b' ' + (state % 95) as u8) as char
                })
                .collect();
            for event in [
                Event::TurnStarted { messages: vec![] },
                Event::Text {
                    block: format!("b{at}"),
                    text,
                    done: true,
                    parent: None,
                },
                Event::TurnEnded {
                    outcome: Outcome::Done,
                    error: None,
                    duration_ms: None,
                    usage: None,
                    total_cost_usd: None,
                    activity: None,
                },
            ] {
                history.items.push(Said {
                    at: at as u64,
                    model: None,
                    event,
                });
            }
        }
        history
    }

    #[test]
    fn several_mb_opens_within_the_compressed_bound_and_walks_whole_turns() {
        let history = transcript(400, 10_000);
        let before = serde_json::to_vec(&history).unwrap();
        let time = Instant::now();
        let answer = read(history.clone(), Read::default()).unwrap();
        let elapsed = time.elapsed();
        let after = serde_json::to_vec(&answer).unwrap();
        let old = zstd::bulk::compress(&before, 3).unwrap().len();
        let new = zstd::bulk::compress(&after, 3).unwrap().len();
        eprintln!("909 first open: whole {} JSON / {old} zstd bytes; part {} JSON / {new} zstd bytes; host {:?}; transfer at 512kbit/s {:.3}s -> {:.3}s", before.len(), after.len(), elapsed, old as f64 / 64000., new as f64 / 64000.);
        assert!(before.len() > 4_000_000);
        assert!(new <= COMPRESSED_BYTES);
        assert_eq!(answer["items"][0]["event"]["type"], "turnStarted");
        let cursor = answer["part"]["ids"][0].as_str().unwrap().to_string();
        let earlier = read(
            history.clone(),
            Read {
                before: Some(cursor),
                after: None,
            },
        )
        .unwrap();
        assert_eq!(earlier["items"][0]["event"]["type"], "turnStarted");
        assert!(
            earlier["items"].as_array().unwrap().last().unwrap()["at"]
                .as_u64()
                .unwrap()
                < answer["items"][0]["at"].as_u64().unwrap()
        );
        let id = answer["part"]["ids"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        let delta = read(
            history.clone(),
            Read {
                after: Some(id.clone()),
                before: None,
            },
        )
        .unwrap();
        assert!(delta["items"].as_array().unwrap().is_empty());
        let mut rewound = history;
        rewound.items.truncate(300);
        let reset = read(
            rewound,
            Read {
                after: Some(id),
                before: None,
            },
        )
        .unwrap();
        assert_eq!(reset["part"]["missing"], true);
        assert!(!reset["items"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_queued_message_stays_with_the_turn_that_answers_it() {
        use crate::integrated::MessageState;
        let mut history = transcript(3, 10_000);
        history.items.insert(
            2,
            Said {
                at: 1,
                model: None,
                event: Event::Message {
                    sender: None,
                    message: "queued".into(),
                    state: MessageState::Queued,
                    error: None,
                    text: Some("Next question".into()),
                    images: vec![],
                    goal: false,
                    by: None,
                },
            },
        );
        history.items[4].event = Event::TurnStarted {
            messages: vec!["queued".into()],
        };
        let all = read(history.clone(), Read::default()).unwrap();
        let before_last = all["part"]["ids"][7].as_str().unwrap().to_string();
        let earlier = read(
            history,
            Read {
                before: Some(before_last),
                after: None,
            },
        )
        .unwrap();
        assert_eq!(earlier["items"].as_array().unwrap().len(), 7);
        assert!(earlier["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["event"]["message"] == "queued"));
    }

    #[test]
    fn compaction_unknown_cursor_and_a_single_large_turn() {
        let history = transcript(1, 2_000_000);
        let answer = read(
            history,
            Read {
                before: Some("forgotten".into()),
                after: None,
            },
        )
        .unwrap();
        assert_eq!(answer["part"]["missing"], true);
        assert_eq!(answer["part"]["shortened"], true);
        assert!(
            zstd::bulk::compress(&serde_json::to_vec(&answer).unwrap(), 3)
                .unwrap()
                .len()
                <= COMPRESSED_BYTES
        );
        assert_eq!(answer["items"].as_array().unwrap().len(), 3);
    }
}
