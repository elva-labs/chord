use super::*;
use crate::codex_app_server::{OFFERED_INPUT, REFUSED_INPUT};
use crate::scratch::Scratch;
use serde_json::{json, Value};

/// 2026-11-19T08:00:00Z in milliseconds.
const AT: u64 = 1_795_075_200_000;

/// A line as Codex writes it, its time and kind ahead of what it holds,
/// `seconds` after [`AT`].
fn line(seconds: u64, kind: &str, payload: Value) -> String {
    format!(
        "{{\"timestamp\":\"2026-11-19T{:02}:{:02}:{:02}.000Z\",\"ordinal\":1,\"type\":\"{kind}\",\"payload\":{payload}}}",
        8 + seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn turn(seconds: u64, kind: &str) -> String {
    line(
        seconds,
        "event_msg",
        json!({ "type": kind, "turn_id": "t" }),
    )
}

/// What Codex's own apps write as they open a thread, with no request.
fn settings(seconds: u64) -> String {
    line(
        seconds,
        "event_msg",
        json!({ "type": "thread_settings_applied", "thread_id": "th", "thread_settings": { "model": "gpt", "approval_policy": "never" } }),
    )
}

fn event(seconds: u64, kind: &str, message: &str) -> String {
    line(
        seconds,
        "event_msg",
        json!({ "type": kind, "message": message }),
    )
}

fn count(seconds: u64, usage: Value) -> String {
    line(
        seconds,
        "event_msg",
        json!({ "type": "token_count", "info": { "last_token_usage": usage, "model_context_window": 258_400 } }),
    )
}

fn total(seconds: u64, tokens: u64) -> String {
    count(
        seconds,
        json!({ "input_tokens": tokens - 500, "cached_input_tokens": tokens - 900, "output_tokens": 500, "reasoning_output_tokens": 80, "total_tokens": tokens }),
    )
}

fn user(seconds: u64, text: &str) -> String {
    line(
        seconds,
        "event_msg",
        json!({ "type": "item_completed", "item": { "type": "UserMessage", "id": "u", "content": [
            { "type": "local_image", "path": "/tmp/shot.png" },
            { "type": "text", "text": text, "text_elements": [] }
        ] } }),
    )
}

fn agent(seconds: u64, text: &str) -> String {
    line(
        seconds,
        "event_msg",
        json!({ "type": "item_completed", "item": { "type": "AgentMessage", "id": "a", "content": [{ "type": "Text", "text": text }], "phase": "final_answer" } }),
    )
}

fn rollout(home: &Scratch, lines: &[String]) -> std::path::PathBuf {
    let path = home.path().join("rollout.jsonl");
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    path
}

#[test]
fn the_standing_is_the_last_count_and_the_end_of_the_last_turn() {
    let home = Scratch::new("rollout-standing");
    let path = rollout(
        &home,
        &[
            user(0, "hello"),
            total(5, 150_000),
            agent(6, "first"),
            total(9, 212_000),
            line(
                30,
                "event_msg",
                json!({ "type": "task_complete", "last_agent_message": "done" }),
            ),
        ],
    );
    assert_eq!(
        standing(&path),
        Some(Standing {
            context: 212_000,
            at: AT + 30_000,
            hour: true
        })
    );
}

#[test]
fn opening_the_thread_again_or_a_late_item_leaves_its_rest_where_its_last_request_ended() {
    let home = Scratch::new("rollout-reopened");
    let path = rollout(
        &home,
        &[
            total(5, 212_000),
            turn(6, "task_complete"),
            line(
                138,
                "event_msg",
                json!({ "type": "item_completed", "item": { "type": "CommandExecution", "id": "x" } }),
            ),
            settings(6 + 3 * 3600),
        ],
    );
    assert_eq!(
        standing(&path),
        Some(Standing {
            context: 212_000,
            at: AT + 6_000,
            hour: true
        })
    );
}

#[test]
fn a_turn_begun_or_cut_off_after_the_last_count_rests_from_then() {
    let home = Scratch::new("rollout-turns");
    let path = rollout(
        &home,
        &[
            total(5, 212_000),
            turn(6, "task_complete"),
            turn(600, "task_started"),
        ],
    );
    assert_eq!(
        standing(&path).map(|standing| standing.at),
        Some(AT + 600_000)
    );

    let path = rollout(
        &home,
        &[
            total(5, 212_000),
            turn(600, "task_started"),
            turn(700, "turn_aborted"),
            settings(900),
        ],
    );
    assert_eq!(
        standing(&path),
        Some(Standing {
            context: 212_000,
            at: AT + 700_000,
            hour: true
        })
    );
}

#[test]
fn a_last_line_cut_off_as_it_was_written_says_nothing() {
    let home = Scratch::new("rollout-cut-off");
    let path = home.path().join("rollout.jsonl");
    let whole = [total(5, 212_000), turn(6, "task_complete")].join("\n");
    for cut in [
        "{\"timestamp\":\"2026-11-19T10:00:00.000Z\",\"ordinal\":1,\"type\":\"compacted\",\"payload\":{\"message\":\"",
        "{\"timestamp\":\"2026-11-19T10:00:00.000Z\",\"ordinal\":1,\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\",\"tu",
    ] {
        std::fs::write(&path, format!("{whole}\n{cut}")).unwrap();
        assert_eq!(
            standing(&path),
            Some(Standing {
                context: 212_000,
                at: AT + 6_000,
                hour: true
            })
        );
    }
}

#[test]
fn a_count_without_usage_leaves_the_last_one_and_a_count_without_a_whole_adds_up() {
    let home = Scratch::new("rollout-counts");
    let path = rollout(
        &home,
        &[
            count(
                1,
                json!({ "input_tokens": 120_000, "output_tokens": 3_000 }),
            ),
            line(
                2,
                "event_msg",
                json!({ "type": "token_count", "info": null }),
            ),
        ],
    );
    assert_eq!(
        standing(&path).map(|standing| standing.context),
        Some(123_000)
    );
}

#[test]
fn a_compaction_after_the_last_count_leaves_no_standing_until_the_next_count() {
    let home = Scratch::new("rollout-compacted");
    let compacted = line(
        10,
        "compacted",
        json!({ "message": "", "replacement_history": [{ "type": "message", "role": "user", "content": [] }] }),
    );
    let path = rollout(&home, &[total(5, 208_511), compacted.clone()]);
    assert_eq!(standing(&path), None);

    let path = rollout(&home, &[total(5, 208_511), compacted, total(11, 15_501)]);
    assert_eq!(
        standing(&path).map(|standing| standing.context),
        Some(15_501)
    );

    let path = rollout(
        &home,
        &[
            total(5, 208_511),
            line(
                10,
                "event_msg",
                json!({ "type": "item_completed", "item": { "type": "ContextCompaction", "id": "c" } }),
            ),
        ],
    );
    assert_eq!(standing(&path), None);
}

#[test]
fn a_rollout_without_a_count_or_a_file_has_no_standing() {
    let home = Scratch::new("rollout-none");
    let path = rollout(&home, &[user(0, "hello"), agent(3, "hi")]);
    assert_eq!(standing(&path), None);
    assert_eq!(standing(&home.path().join("gone.jsonl")), None);
}

#[test]
fn the_messages_are_read_from_the_items_with_the_agents_words_as_one() {
    let home = Scratch::new("rollout-said");
    let path = rollout(
        &home,
        &[
            user(0, "first ask"),
            agent(1, "first answer"),
            user(2, "second ask"),
            agent(3, "looking"),
            line(
                4,
                "event_msg",
                json!({ "type": "item_completed", "item": { "type": "CommandExecution", "id": "x" } }),
            ),
            agent(5, "found it"),
            user(6, "third ask"),
            agent(7, "third answer"),
            line(
                7,
                "event_msg",
                json!({ "type": "agent_message", "message": "third answer" }),
            ),
        ],
    );
    let said = last_said(&path, 2);
    assert_eq!(
        said,
        vec![
            Quoted {
                user: true,
                text: "second ask".into()
            },
            Quoted {
                user: false,
                text: "looking\n\nfound it".into()
            },
            Quoted {
                user: true,
                text: "third ask".into()
            },
            Quoted {
                user: false,
                text: "third answer".into()
            },
        ]
    );
    assert_eq!(first_said(&path).as_deref(), Some("first ask"));
}

#[test]
fn the_workbench_s_input_for_an_offered_command_is_not_something_the_user_said() {
    let home = Scratch::new("rollout-offered");
    let offered = |seconds: u64, id: &str, text: &str| {
        line(
            seconds,
            "event_msg",
            json!({ "type": "item_completed", "item": { "type": "UserMessage", "id": "u", "client_id": id,
                "content": [{ "type": "text", "text": text, "text_elements": [] }] } }),
        )
    };
    let input = format!("{OFFERED_INPUT}44444444-4444-4444-8444-444444444444");
    let path = rollout(
        &home,
        &[
            offered(0, &input, "From Chord, not the user: go on"),
            agent(1, "went on first"),
            user(2, "first ask"),
            agent(3, "first answer"),
            // A message of the user's own keeps its place whatever it says,
            // under an id of the window's.
            offered(
                4,
                "55555555-5555-4555-8555-555555555555",
                "chord-offered: second ask",
            ),
            agent(5, "second answer"),
            offered(6, &format!("{REFUSED_INPUT}r-1"), "Chord refused this"),
            offered(6, &input, "From Chord, not the user: go on"),
            agent(7, "went on"),
        ],
    );
    assert_eq!(first_said(&path).as_deref(), Some("first ask"));
    assert_eq!(
        last_said(&path, 2),
        vec![
            Quoted {
                user: true,
                text: "first ask".into()
            },
            Quoted {
                user: false,
                text: "first answer".into()
            },
            Quoted {
                user: true,
                text: "chord-offered: second ask".into()
            },
            Quoted {
                user: false,
                text: "second answer\n\nwent on".into()
            },
        ]
    );
}

#[test]
fn a_rollout_written_before_items_is_read_from_its_events() {
    let home = Scratch::new("rollout-events");
    let path = rollout(
        &home,
        &[
            line(
                0,
                "event_msg",
                json!({ "type": "user_message", "message": "old ask", "images": [] }),
            ),
            line(
                1,
                "event_msg",
                json!({ "type": "agent_message", "message": "old answer" }),
            ),
            line(
                2,
                "response_item",
                json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "<environment_context>" }] }),
            ),
        ],
    );
    assert_eq!(
        last_said(&path, 3),
        vec![
            Quoted {
                user: true,
                text: "old ask".into()
            },
            Quoted {
                user: false,
                text: "old answer".into()
            },
        ]
    );
    assert_eq!(first_said(&path).as_deref(), Some("old ask"));
}

#[test]
fn a_thread_begun_with_events_and_resumed_with_items_is_read_from_both() {
    let home = Scratch::new("rollout-events-then-items");
    let path = rollout(
        &home,
        &[
            event(0, "user_message", "old ask"),
            event(1, "agent_message", "old answer"),
            user(600, "new ask"),
            agent(601, "new answer"),
            event(601, "agent_message", "new answer"),
        ],
    );
    assert_eq!(
        last_said(&path, 3),
        vec![
            Quoted {
                user: true,
                text: "old ask".into()
            },
            Quoted {
                user: false,
                text: "old answer".into()
            },
            Quoted {
                user: true,
                text: "new ask".into()
            },
            Quoted {
                user: false,
                text: "new answer".into()
            },
        ]
    );
    assert_eq!(first_said(&path).as_deref(), Some("old ask"));
}

fn request(seconds: u64, running: u64, input: u64, cached: u64, output: u64) -> String {
    line(
        seconds,
        "event_msg",
        json!({ "type": "token_count", "info": {
            "total_token_usage": { "total_tokens": running },
            "last_token_usage": { "input_tokens": input, "cached_input_tokens": cached, "cache_write_input_tokens": 0, "output_tokens": output, "total_tokens": input + output },
        } }),
    )
}

#[test]
fn the_last_turn_sums_its_requests_with_the_cache_reads_taken_out_of_the_input() {
    let home = Scratch::new("rollout-last-turn");
    let path = rollout(
        &home,
        &[
            turn(0, "task_started"),
            request(1, 1_100, 1_000, 800, 100),
            turn(5, "task_complete"),
            turn(10, "task_started"),
            line(
                11,
                "event_msg",
                json!({ "type": "token_count", "info": null }),
            ),
            request(12, 3_000, 1_500, 1_000, 200),
            request(12, 3_000, 1_500, 1_000, 200),
            request(14, 5_000, 2_000, 1_500, 300),
            turn(20, "task_complete"),
        ],
    );
    assert_eq!(
        last_turn(&path),
        Some(json!({
            "tokens": { "input": 1_000, "cacheRead": 2_500, "cacheWrite1h": 0, "cacheWrite5m": 0, "output": 500 },
            "requests": 2,
            "context": 2_300,
        }))
    );
}

#[test]
fn a_rollout_with_no_request_in_its_last_turn_gives_no_usage() {
    let home = Scratch::new("rollout-last-turn-none");
    let path = rollout(&home, &[turn(0, "task_started")]);
    assert_eq!(last_turn(&path), None);
}

#[test]
fn cache_writes_are_counted_on_top_of_the_input() {
    let home = Scratch::new("rollout-last-turn-writes");
    let path = rollout(
        &home,
        &[
            turn(0, "task_started"),
            line(
                1,
                "event_msg",
                json!({ "type": "token_count", "info": {
                    "total_token_usage": { "total_tokens": 1_150 },
                    "last_token_usage": { "input_tokens": 1_000, "cached_input_tokens": 600, "cache_write_input_tokens": 50, "output_tokens": 100, "total_tokens": 1_100 },
                } }),
            ),
        ],
    );
    assert_eq!(
        last_turn(&path),
        Some(json!({
            "tokens": { "input": 400, "cacheRead": 600, "cacheWrite1h": 0, "cacheWrite5m": 50, "output": 100 },
            "requests": 1,
            "context": 1_100,
        }))
    );
}
