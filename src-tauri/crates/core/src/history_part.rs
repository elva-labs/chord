//! Turn-aligned history windows shared by all transcript readers.
use crate::integrated::{CurrentPlan, Event, History, MessageState, Said};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub(crate) fn hex(bytes: impl IntoIterator<Item = u8>) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(64);
    for byte in bytes {
        let _ = write!(result, "{byte:02x}");
    }
    result
}

/// About one second at 512 kbit/s, including room for record framing.
pub const COMPRESSED_BYTES: usize = 60 * 1024;
const PLAIN_BYTES: usize = 512 * 1024;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Read {
    pub before: Option<String>,
    pub after: Option<String>,
}

/// The agent's list of steps where a window of `items` starts after it was
/// made, in the work that answers the user's latest messages. None where
/// the window holds a list itself.
fn plan_before(items: &[Said], window: std::ops::Range<usize>) -> Option<CurrentPlan> {
    let list = |item: &Said| {
        matches!(
            &item.event,
            Event::Plan {
                parent: None,
                text: None,
                ..
            }
        )
    };
    let began = items.iter().rposition(
        |item| matches!(&item.event, Event::TurnStarted { messages } if !messages.is_empty()),
    );
    if began.is_some_and(|at| at >= window.start) || items[window.clone()].iter().any(list) {
        return None;
    }
    let work = began.unwrap_or(0);
    let made = work + items[work..window.start].iter().rposition(list)?;
    let Event::Plan { steps, .. } = &items[made].event else {
        return None;
    };
    let mut messages: Vec<String> = Vec::new();
    for item in &items[work..] {
        let named = match &item.event {
            Event::TurnStarted { messages } => messages.as_slice(),
            Event::Message {
                message,
                state: MessageState::Sent | MessageState::Taken,
                ..
            } => std::slice::from_ref(message),
            _ => &[],
        };
        for id in named {
            if !messages.contains(id) {
                messages.push(id.clone());
            }
        }
    }
    CurrentPlan::told(&messages, items[made].at, steps)
}

/// Cursors identify content, rather than a position that a rewind can reuse.
/// A changed or absent cursor returns the tail with `missing` set.
pub fn read(history: History, request: Read) -> Result<Value, String> {
    with_presentations(history, request, None)
}

pub(crate) fn with_presentations(
    history: History,
    request: Read,
    presentations: Option<Value>,
) -> Result<Value, String> {
    page(history, request, presentations, None)
}

/// One conversation in a held row, newest first. A forward read crossing
/// a boundary starts at the beginning of the next conversation.
pub(crate) struct Segment<'a> {
    pub scope: &'a str,
    pub chain: &'a [&'a str],
    pub head: &'a str,
    pub older: bool,
    pub first: bool,
    pub reset: bool,
    pub unlinked: bool,
    /// A gap in a forward read cannot prove that a message was never taken.
    pub gap: bool,
}

pub(crate) fn page(
    mut history: History,
    request: Read,
    presentations: Option<Value>,
    segment: Option<Segment<'_>>,
) -> Result<Value, String> {
    if request.before.is_some() && request.after.is_some() {
        return Err("Ask for history before or after an item, not both.".into());
    }
    // A phone can also read the complete retained call list separately.
    // Leave room for the transcript even for a session full of media.
    let mut presentations = presentations;
    let mut earlier = false;
    if let Some(Value::Array(rows)) = &mut presentations {
        let mut budget = 32 * 1024usize;
        let mut keep = 0;
        for row in rows.iter().rev() {
            let size = serde_json::to_vec(row).map_err(|e| e.to_string())?.len();
            if size > budget {
                break;
            }
            budget -= size;
            keep += 1;
        }
        earlier = keep < rows.len();
        rows.drain(..rows.len() - keep);
    }
    let mut ids = Vec::with_capacity(history.items.len());
    let mut occurrences = std::collections::HashMap::new();
    for item in &history.items {
        let mut identity = serde_json::to_value(item).map_err(|e| e.to_string())?;
        identity.as_object_mut().unwrap().remove("model");
        if matches!(item.event, Event::TurnEnded { .. }) {
            identity["event"]
                .as_object_mut()
                .unwrap()
                .remove("durationMs");
        }
        let bytes = serde_json::to_vec(&identity).map_err(|e| e.to_string())?;
        let hash = hex(Sha256::digest(&bytes));
        let count = occurrences.entry(hash.clone()).or_insert(0usize);
        let id = format!("{hash}:{count}");
        ids.push(match &segment {
            Some(part) => format!("{}:{id}", part.scope),
            None => id,
        });
        *count += 1;
    }
    let stable = ids.clone();
    let mut prefix = Sha256::new();
    for id in &mut ids {
        prefix.update(id.as_bytes());
        let proof = hex(prefix.clone().finalize());
        *id = format!("{id}@{proof}");
    }
    let original_ids = ids.clone();
    let original_stable = std::sync::Arc::new(stable.clone());
    let mut additions = None;
    let mut anchors = std::collections::HashMap::<String, String>::new();
    let mut addition_floor = 0;
    if let Some(cursor) = &request.after {
        if !ids.contains(cursor) {
            if let Some(old) = previous(cursor) {
                if let Some(at) = stable
                    .iter()
                    .position(|id| Some(id.as_str()) == cursor.split('@').next())
                {
                    let mut known = old.iter().peekable();
                    let mut added = Vec::new();
                    let mut valid = true;
                    for (n, id) in stable[..=at].iter().enumerate() {
                        if known.peek().is_some_and(|next| *next == id) {
                            known.next();
                        } else if serde_json::to_value(&history.items[n])
                            .ok()
                            .is_some_and(|v| v["event"]["parent"].is_string())
                        {
                            added.push(n);
                        } else {
                            valid = false;
                            break;
                        }
                    }
                    if valid && known.next().is_none() {
                        let known: std::collections::HashSet<_> = old.iter().collect();
                        let mut anchor = None;
                        for n in (0..=at).rev() {
                            if known.contains(&stable[n]) {
                                anchor = Some(stable[n].clone());
                            } else if let Some(anchor) = &anchor {
                                anchors.insert(ids[n].clone(), anchor.clone());
                            }
                        }
                        added.extend(at + 1..ids.len());
                        addition_floor = at;
                        additions = Some(added);
                    }
                }
            }
        }
    }
    let addition_read = additions.is_some();
    if let Some(order) = additions {
        ids = order.iter().map(|at| ids[*at].clone()).collect();
        history.items = order
            .into_iter()
            .map(|at| history.items[at].clone())
            .collect();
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
    let missing = named.is_some() && found.is_none() && !addition_read;
    let forward =
        (request.after.is_some() && !missing) || segment.as_ref().is_some_and(|s| s.first);
    let mut start = 0;
    let mut end = len;
    if let Some(at) = found {
        if forward {
            start = at + 1;
        } else {
            end = at;
        }
    }
    let mut selected = if forward { start..start } else { end..end };
    let window = |range: std::ops::Range<usize>, shortened: bool| {
        let mut cursor_at = ids
            .get(range.end.wrapping_sub(1))
            .and_then(|last| original_ids.iter().position(|id| id == last));
        if addition_read && range.end == len {
            cursor_at = Some(cursor_at.unwrap_or(0).max(addition_floor));
        }
        let cursor = cursor_at.map(|at| original_ids[at].clone());
        let mut answer = json!({"items": &history.items[range.clone()], "cut": history.cut || range.start > 0 || shortened,
            "part": {"ids": &ids[range.clone()], "keys": ids[range.clone()].iter().map(|id| id.split('@').next().unwrap()).collect::<Vec<_>>(), "before": range.start > 0,
                "after": range.end < len, "missing": missing, "shortened": shortened,
                "cursor": cursor, "anchors": ids[range.clone()].iter().map(|id| anchors.get(id)).collect::<Vec<_>>(),
                "edges": range.clone().map(|at| at == range.start || edges.binary_search(&at).is_ok()).collect::<Vec<_>>()}});
        // A catch-up cursor proves the suffix's contents but says nothing
        // about how far back the phone kept it. Linked records name their
        // first item in start, which also signals a predecessor.
        if request.after.is_some() && segment.as_ref().is_none_or(|s| !s.older) {
            if let Some(first) = original_ids.first() {
                answer["part"]["first"] = json!(first);
            }
        }
        if let Some(s) = &segment {
            let part = &mut answer["part"];
            part["head"] = json!(s.head);
            if s.chain.len() > 1 {
                part["chain"] = json!(s.chain);
            }
            if s.unlinked {
                part["unlinked"] = json!(true);
            }
            if s.older {
                if let Some(first) = original_ids.first() {
                    part["start"] = json!(first);
                    part["startCut"] = json!(history.cut);
                }
            }
            part["missing"] = json!(missing || s.reset);
            part["shortened"] = json!(shortened || s.gap);
            part["before"] = json!(range.start > 0 || s.older);
            part["after"] = json!(range.end < len || (forward && s.scope != s.head));
            if s.older || s.gap {
                answer["cut"] = json!(true);
            }
            for (at, item) in range.clone().zip(answer["items"].as_array_mut().unwrap()) {
                item["scope"] = json!(s.scope);
                if s.older && at == 0 && !addition_read {
                    item["wentOn"] = json!(true);
                    if history.cut {
                        item["startCut"] = json!(true);
                    }
                }
                if let Some(images) = item["event"]
                    .get_mut("images")
                    .and_then(Value::as_array_mut)
                {
                    for image in images {
                        if let Some(reference) = image["ref"].as_str() {
                            image["ref"] = json!(format!("chord:{}:{reference}", s.scope));
                        }
                    }
                }
            }
        }
        if let Some(rows) = &presentations {
            answer["presentations"] = rows.clone();
            answer["earlierPresentations"] = json!(earlier);
        }
        if let Some(plan) = plan_before(&history.items, range)
            .filter(|_| segment.as_ref().is_none_or(|s| s.scope == s.head))
        {
            answer["plan"] = json!(plan);
        }
        answer
    };
    let finish = |answer: Value| {
        if let Some(cursor) = answer["part"]["cursor"].as_str() {
            if let Some(at) = original_ids.iter().position(|id| id == cursor) {
                remember(cursor.to_string(), original_stable.clone(), at + 1);
            }
        }
        Ok(answer)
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
    let mut low = 0;
    let mut high = candidates.len();
    while low < high {
        let middle = low + (high - low) / 2;
        if fits(&window(candidates[middle].clone(), false))? {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    if low > 0 {
        selected = candidates[low - 1].clone();
    }
    // Tool details give way oldest first, before any spoken words.
    if selected.is_empty() && start < end {
        let unit = if forward {
            start..*edges.iter().find(|edge| **edge > start).unwrap_or(&end)
        } else {
            *edges
                .iter()
                .rev()
                .find(|edge| **edge < end)
                .unwrap_or(&start)..end
        };
        let mut answer = window(unit.clone(), false);
        let mut plain_size = serde_json::to_vec(&answer)
            .map_err(|e| e.to_string())?
            .len();
        for at in 0..unit.len() {
            let event = &mut answer["items"][at]["event"];
            if matches!(event["type"].as_str(), Some("toolFinished" | "toolInput")) {
                let original = serde_json::to_vec(event).map_err(|e| e.to_string())?;
                for key in ["output", "input", "delta", "changes"] {
                    if let Some(value) = event.get_mut(key) {
                        cut(value, 256);
                    }
                }
                if serde_json::to_vec(event).map_err(|e| e.to_string())? == original {
                    continue;
                }
                event["truncated"] = json!(true);
                plain_size = plain_size - original.len()
                    + serde_json::to_vec(event).map_err(|e| e.to_string())?.len();
                answer["part"]["shortened"] = json!(true);
                if plain_size <= PLAIN_BYTES && fits(&answer)? {
                    return finish(answer);
                }
            }
        }
        // A structural turn can span many pages. Each page contains at
        // least one original item and its original cursor.
        let mut range = if forward {
            start..start + 1
        } else {
            end - 1..end
        };
        let mut single = window(range.clone(), false);
        if !fits(&single)? {
            let mut keep = 8192;
            while !fits(&single)? {
                shorten_payload(&mut single["items"], keep);
                single["part"]["shortened"] = json!(true);
                single["cut"] = json!(true);
                if keep == 0 {
                    single["items"][0].as_object_mut().unwrap().remove("model");
                    for (name, value) in single["items"][0]["event"].as_object_mut().unwrap() {
                        if name == "type" {
                            continue;
                        }
                        match value {
                            Value::Array(values)
                                if serde_json::to_vec(&*values)
                                    .is_ok_and(|bytes| bytes.len() > 1024) =>
                            {
                                values.clear()
                            }
                            Value::Object(values)
                                if serde_json::to_vec(&*values)
                                    .is_ok_and(|bytes| bytes.len() > 1024) =>
                            {
                                values.clear()
                            }
                            Value::String(_) => cut(value, 128),
                            _ => {}
                        }
                    }
                    break;
                }
                keep /= 2;
            }
            return finish(single);
        }
        let mut low = 1;
        let mut high = end - start;
        while low < high {
            let count = low + (high - low).div_ceil(2);
            let next = if forward {
                start..start + count
            } else {
                end - count..end
            };
            if fits(&window(next, false))? {
                low = count;
            } else {
                high = count - 1;
            }
        }
        range = if forward {
            start..start + low
        } else {
            end - low..end
        };
        return finish(window(range, false));
    }

    finish(window(selected, false))
}

struct CursorRead {
    cursor: String,
    ids: std::sync::Arc<Vec<String>>,
    end: usize,
    at: std::time::Instant,
}
fn cursors() -> &'static std::sync::Mutex<Vec<CursorRead>> {
    static READS: std::sync::OnceLock<std::sync::Mutex<Vec<CursorRead>>> =
        std::sync::OnceLock::new();
    READS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}
fn remember(cursor: String, ids: std::sync::Arc<Vec<String>>, end: usize) {
    let mut reads = cursors()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reads.retain(|r| r.cursor != cursor && r.at.elapsed().as_secs() < 600);
    let bytes = ids.iter().map(String::len).sum::<usize>();
    if bytes > 16 * 1024 * 1024 {
        return;
    }
    while !reads.is_empty()
        && (reads.len() >= 128
            || reads
                .iter()
                .map(|r| r.ids.iter().map(String::len).sum::<usize>())
                .sum::<usize>()
                + bytes
                > 16 * 1024 * 1024)
    {
        reads.remove(0);
    }
    reads.push(CursorRead {
        cursor,
        ids,
        end,
        at: std::time::Instant::now(),
    });
}
fn previous(cursor: &str) -> Option<Vec<String>> {
    let reads = cursors()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reads
        .iter()
        .find(|r| r.cursor == cursor && r.at.elapsed().as_secs() < 600)
        .map(|r| r.ids[..r.end].to_vec())
}

fn shorten_payload(value: &mut Value, keep: usize) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(|v| shorten_payload(v, keep)),
        Value::Object(values) => {
            for (key, value) in values {
                if matches!(
                    key.as_str(),
                    "text" | "output" | "input" | "delta" | "changes" | "content" | "lines"
                ) {
                    cut(value, keep);
                } else {
                    shorten_payload(value, keep);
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
                    complete_reply: false,
                    may_offer_command: false,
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
    fn linked_start_is_reported_even_on_an_empty_delta_and_a_cut_transcript() {
        let mut history = transcript(1, 16);
        history.cut = true;
        let segment = || {
            Some(Segment {
                chain: &[],
                scope: "new",
                head: "new",
                older: true,
                first: false,
                reset: false,
                unlinked: false,
                gap: false,
            })
        };
        let tail = page(history.clone(), Read::default(), None, segment()).unwrap();
        assert_eq!(tail["items"][0]["wentOn"], true);
        assert_eq!(tail["items"][0]["startCut"], true);
        let after = tail["part"]["cursor"].as_str().map(str::to_owned);
        let delta = page(
            history,
            Read {
                after,
                before: None,
            },
            None,
            segment(),
        )
        .unwrap();
        assert_eq!(delta["items"], json!([]));
        assert_eq!(delta["part"]["start"], tail["part"]["ids"][0]);
    }

    #[test]
    fn entering_a_long_conversation_reads_its_first_part_within_both_bounds() {
        let history = transcript(15, 12000);
        let scope = "a".repeat(64);
        let head = "b".repeat(64);
        let segment = |first| {
            Some(Segment {
                chain: &[],
                scope: &scope,
                head: &head,
                older: true,
                first,
                reset: false,
                unlinked: false,
                gap: false,
            })
        };
        let mut request = Read::default();
        let mut count = 0;
        while count < history.items.len() {
            let answer = page(history.clone(), request, None, segment(count == 0)).unwrap();
            let bytes = serde_json::to_vec(&answer).unwrap();
            assert!(bytes.len() <= PLAIN_BYTES);
            assert!(zstd::bulk::compress(&bytes, 3).unwrap().len() <= COMPRESSED_BYTES);
            assert_eq!(answer["part"]["after"], true);
            assert_eq!(answer["items"][0].get("wentOn").is_some(), count == 0);
            let items = answer["items"].as_array().unwrap();
            assert!(!items.is_empty());
            for item in items {
                assert_eq!(item["at"], history.items[count].at);
                count += 1;
            }
            request = Read {
                before: None,
                after: Some(answer["part"]["cursor"].as_str().unwrap().into()),
            };
        }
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
                    author: None,
                    sender: None,
                    message: "queued".into(),
                    state: MessageState::Queued,
                    error: None,
                    text: Some("Next question".into()),
                    images: vec![],
                    goal: false,
                    by: None,
                    written: None,
                    waits: None,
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
    fn paged_history_carries_compaction_between_the_turns_it_separates() {
        let mut history = transcript(4, 80_000);
        history.items.insert(
            6,
            Said {
                at: 6,
                model: None,
                event: Event::Compacted {
                    reason: Some(crate::integrated::CompactReason::Asked),
                    tokens_before: Some(9000),
                    tokens_after: Some(1200),
                },
            },
        );
        let mut page = read(history.clone(), Read::default()).unwrap();
        let mut all = page["items"].as_array().unwrap().clone();
        while page["part"]["before"] == true {
            let before = page["part"]["ids"][0].as_str().unwrap().to_string();
            page = read(
                history.clone(),
                Read {
                    before: Some(before),
                    after: None,
                },
            )
            .unwrap();
            let mut earlier = page["items"].as_array().unwrap().clone();
            assert_eq!(earlier.len(), page["part"]["ids"].as_array().unwrap().len());
            earlier.extend(all);
            all = earlier;
        }
        let boundary = all
            .iter()
            .position(|item| item["event"]["type"] == "compacted")
            .unwrap();
        assert_eq!(boundary, 6);
        assert_eq!(
            all.iter()
                .filter(|item| item["event"]["type"] == "compacted")
                .count(),
            1
        );
        assert_eq!(all[boundary]["event"]["tokensBefore"], 9000);
        assert_eq!(all[boundary - 1]["event"]["type"], "turnEnded");
        assert_eq!(all[boundary + 1]["event"]["type"], "turnStarted");
    }

    fn list(history: &mut History, at: usize, n: usize, parent: Option<&str>) {
        let event = crate::integrated::tests::listed(1, n, parent);
        history.items.insert(
            at,
            Said {
                at: 7,
                model: None,
                event,
            },
        );
    }

    #[test]
    fn a_window_from_the_middle_of_the_latest_work_tells_the_list_before_it() {
        let mut history = transcript(60, 4_000);
        history.items[0].event = Event::TurnStarted {
            messages: vec!["m1".into()],
        };
        list(&mut history, 1, 3, None);
        list(&mut history, 2, 4, None);
        list(&mut history, 3, 9, Some("sub"));
        let tail = read(history.clone(), Read::default()).unwrap();
        assert_eq!(tail["part"]["before"], true);
        assert_eq!(tail["plan"]["steps"].as_array().unwrap().len(), 4);
        assert_eq!(tail["plan"]["messages"], json!(["m1"]));
        assert_eq!(tail["plan"]["at"], 7);

        let mut in_window = history.clone();
        let end = in_window.items.len();
        list(&mut in_window, end, 5, None);
        let tail = read(in_window, Read::default()).unwrap();
        assert!(tail.get("plan").is_none(), "the window holds one itself");

        let mut answered = history;
        let last = answered.items.len() - 3;
        answered.items[last].event = Event::TurnStarted {
            messages: vec!["m2".into()],
        };
        let tail = read(answered, Read::default()).unwrap();
        assert!(tail.get("plan").is_none(), "the user wrote since");

        let mut only_subagents = transcript(60, 4_000);
        list(&mut only_subagents, 1, 4, Some("sub"));
        let tail = read(only_subagents, Read::default()).unwrap();
        assert!(tail.get("plan").is_none());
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
        assert!(answer["part"]["before"] == true || answer["part"]["shortened"] == true);
        assert!(
            zstd::bulk::compress(&serde_json::to_vec(&answer).unwrap(), 3)
                .unwrap()
                .len()
                <= COMPRESSED_BYTES
        );
        assert!(!answer["items"].as_array().unwrap().is_empty());
    }
}
