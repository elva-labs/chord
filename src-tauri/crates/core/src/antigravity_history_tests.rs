use serde_json::json;

use super::*;
use crate::scratch::Scratch;

/// A conversation's readable record as `agy` writes it: a turn that reads
/// the schema of Chord's `show`, calls it through `call_mcp_tool` beside a
/// command and answers, and a turn the service fails.
const RECORD: &str = include_str!("../fixtures/antigravity/transcript.jsonl");

fn user(index: u64, at: &str, said: &str) -> Value {
    json!({
        "step_index": index, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
        "created_at": at,
        "content": format!("<USER_REQUEST>\n{said}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is a made-up time.\n</ADDITIONAL_METADATA>\n<USER_SETTINGS_CHANGE>\nmade up\n</USER_SETTINGS_CHANGE>"),
    })
}

fn model(index: u64, at: &str, fields: Value) -> Value {
    let mut step = json!({
        "step_index": index, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
        "created_at": at, "model": "gemini-4-neon-high",
        "input_tokens": 1200, "cache_read_tokens": 800, "output_tokens": 40,
    });
    for (key, value) in fields.as_object().unwrap() {
        step[key] = value.clone();
    }
    step
}

fn result(index: u64, at: &str, status: &str, output: &str) -> Value {
    let mut step = json!({
        "step_index": index, "source": "MODEL", "type": "GENERIC", "status": status,
        "created_at": at,
        "content": format!("Created At: 2026-12-01T09:58:09+01:00\nCompleted At: 2026-12-01T09:58:09+01:00\n{output}"),
    });
    if status == "ERROR" {
        step["error"] = json!("the step failed");
    }
    step
}

fn record(name: &str, lines: &[String], tail: &str) -> (Scratch, std::path::PathBuf) {
    let dir = Scratch::new(name);
    let path = dir.join("transcript.jsonl");
    let mut text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    text.push_str(tail);
    std::fs::write(&path, text).unwrap();
    (dir, path)
}

fn lines(steps: &[Value]) -> Vec<String> {
    steps.iter().map(Value::to_string).collect()
}

/// Each item as a short line saying what it is, for comparing.
fn told(history: &History) -> Vec<String> {
    history
        .items
        .iter()
        .map(|said| match &said.event {
            Event::Message { message, text, .. } => {
                format!("message {message} {}", text.as_deref().unwrap_or_default())
            }
            Event::TurnStarted { messages } => format!(
                "turn {} {}",
                messages.join(","),
                said.model.as_deref().unwrap_or("-")
            ),
            Event::Thinking { text, .. } => format!("thinking {text}"),
            Event::Text { text, .. } => format!("text {text}"),
            Event::ToolStarted {
                call, name, kind, ..
            } => format!("call {call} {name} {kind:?}"),
            Event::ToolInput { call, input, .. } => {
                format!("input {call} {}", input.as_ref().unwrap())
            }
            Event::ToolFinished {
                call,
                output,
                error,
                ..
            } => format!("result {call} {error} {output}"),
            Event::TurnEnded { outcome, error, .. } => {
                format!("end {outcome:?} {}", error.as_deref().unwrap_or("-"))
            }
            Event::Notice { message, .. } => format!("notice {message}"),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_conversation_reads_as_the_events_of_a_session() {
    let (_dir, path) = record(
        "agy-history-turns",
        &lines(&[
            json!({"step_index": 0, "source": "SYSTEM_SDK", "type": "SYSTEM_MESSAGE", "status": "DONE",
                   "created_at": "2026-12-01T09:00:00Z", "content": "made-up system text"}),
            user(1, "2026-12-01T09:00:01Z", "List the files."),
            model(
                2,
                "2026-12-01T09:00:02Z",
                json!({"thinking": "Look first.", "tool_calls": [
                    {"name": "run_command", "args": {"CommandLine": "ls", "toolSummary": "list"}},
                    {"name": "call_mcp_tool", "args": {"ServerName": "chord", "ToolName": "show", "Arguments": {}}},
                ]}),
            ),
            result(3, "2026-12-01T09:00:03Z", "DONE", "a.txt\nb.txt"),
            result(
                4,
                "2026-12-01T09:00:04Z",
                "ERROR",
                "Encountered error in step execution",
            ),
            model(5, "2026-12-01T09:00:05Z", json!({"content": "Two files."})),
            user(6, "2026-12-01T09:01:00Z", "Read one."),
            model(
                7,
                "2026-12-01T09:01:01Z",
                json!({"model": "claude-sonnet-5-5-high", "tool_calls": [{"name": "read_file", "args": {"Path": "a.txt"}}]}),
            ),
        ]),
        "",
    );
    let history = test_read(&path);
    assert!(!history.cut);
    assert_eq!(
        told(&history),
        [
            "message step-1 List the files.",
            "turn step-1 gemini-4-neon-high",
            "thinking Look first.",
            "call step-2#0 run_command Command",
            r#"input step-2#0 {"CommandLine":"ls","toolSummary":"list"}"#,
            "call step-2#1 mcp__chord__show Mcp",
            "input step-2#1 {}",
            "result step-2#0 false a.txt\nb.txt",
            "result step-2#1 true Encountered error in step execution",
            "text Two files.",
            "end Done -",
            "message step-6 Read one.",
            "turn step-6 claude-sonnet-5-5-high",
            "call step-7#0 read_file Read",
            r#"input step-7#0 {"Path":"a.txt"}"#,
        ]
    );
    // The last turn waits on its call, so it is left open.
    assert_eq!(history.items[0].at, 1_796_115_601_000);
    assert_eq!(history.items.last().unwrap().at, 1_796_115_661_000);
}

#[test]
fn a_failed_step_ends_its_turn_as_failed() {
    let (_dir, path) = record(
        "agy-history-failed",
        &lines(&[
            user(0, "2026-12-01T09:00:00Z", "One."),
            json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "ERROR",
                   "created_at": "2026-12-01T09:00:01Z", "model": "gemini-4-neon-high",
                   "content": "", "error": "the model was not reached"}),
            user(2, "2026-12-01T09:00:02Z", "Two."),
            model(
                3,
                "2026-12-01T09:00:03Z",
                json!({"tool_calls": [{"name": "write_file", "args": {"Path": "x"}}]}),
            ),
            json!({"step_index": 4, "source": "SYSTEM", "type": "ERROR_MESSAGE", "status": "DONE",
                   "created_at": "2026-12-01T09:00:04Z", "content": "shown", "error": "quota reached"}),
        ]),
        "",
    );
    let told = told(&test_read(&path));
    assert_eq!(
        told,
        [
            "message step-0 One.",
            "turn step-0 gemini-4-neon-high",
            "end Failed the model was not reached",
            "message step-2 Two.",
            "turn step-2 gemini-4-neon-high",
            "call step-3#0 write_file Edit",
            r#"input step-3#0 {"Path":"x"}"#,
            "result step-3#0 true ",
            "end Failed quota reached",
        ]
    );
}

#[test]
fn a_line_that_does_not_read_is_skipped_and_counted_but_not_one_still_being_written() {
    let mut steps = lines(&[user(0, "2026-12-01T09:00:00Z", "Hi.")]);
    steps.push("{not json".into());
    steps.push(model(1, "2026-12-01T09:00:01Z", json!({"content": "Hello."})).to_string());
    steps.push("also broken".into());
    let (_dir, path) = record("agy-history-broken", &steps, r#"{"step_index": 2, "sou"#);
    let told = told(&test_read(&path));
    assert_eq!(
        told,
        [
            "notice 2 lines of Antigravity CLI's record of this conversation could not be read and are left out.",
            "message step-0 Hi.",
            "turn step-0 gemini-4-neon-high",
            "text Hello.",
            "end Done -",
        ]
    );

    // A last line with no end that reads is read; one with an end that does
    // not is counted.
    let (_dir, path) = record(
        "agy-history-ended",
        &lines(&[user(0, "2026-12-01T09:00:00Z", "Hi.")]),
        "broken\n",
    );
    assert!(told_first(&path).starts_with("notice 1 line of"));
}

fn told_first(path: &Path) -> String {
    told(&test_read(path)).remove(0)
}

#[test]
fn a_step_of_an_unknown_kind_or_shape_is_passed_over() {
    let (_dir, path) = record(
        "agy-history-unknown",
        &lines(&[
            json!({"step_index": 0, "type": "SOMETHING_NEW", "content": "x"}),
            json!(["not", "a", "step"]),
            json!({"type": "USER_INPUT", "content": "no wrapper here"}),
            json!({"type": "GENERIC", "content": "a result with no call"}),
            json!({"type": "PLANNER_RESPONSE", "tool_calls": [{"args": {}}, "odd"], "content": "ok"}),
        ]),
        "",
    );
    let told = told(&test_read(&path));
    assert_eq!(
        told,
        [
            "message step-at-0 no wrapper here",
            "turn step-at-0 -",
            "text ok",
            "end Done -",
        ]
    );
}

#[test]
fn of_a_long_record_only_the_end_is_read_and_the_history_says_it_is_cut() {
    let mut steps = Vec::new();
    let filler = "word ".repeat(2000);
    for turn in 0..40u64 {
        steps.push(user(
            turn * 2,
            "2026-12-01T09:00:00Z",
            &format!("Turn {turn}. {filler}"),
        ));
        steps.push(model(
            turn * 2 + 1,
            "2026-12-01T09:00:01Z",
            json!({"content": "ok"}),
        ));
    }
    let (_dir, path) = record("agy-history-long", &lines(&steps), "");
    let history = test_read(&path);
    assert!(history.cut);
    assert!(!told(&history)[0].starts_with("notice"));
    assert!(told(&history).last().unwrap().starts_with("end Done"));
}

#[test]
fn a_record_that_is_not_there_or_not_a_file_is_empty() {
    let dir = Scratch::new("agy-history-none");
    assert!(test_read(&dir.join("transcript.jsonl")).items.is_empty());
    assert!(test_read(&dir).items.is_empty());
}

#[test]
fn tools_are_sorted_by_the_names_antigravity_gives_them() {
    assert_eq!(tool_kind("run_command"), ToolKind::Command);
    assert_eq!(tool_kind("write_file"), ToolKind::Edit);
    assert_eq!(tool_kind("read_file"), ToolKind::Read);
    assert_eq!(tool_kind("grep_search"), ToolKind::Search);
    assert_eq!(tool_kind("read_url_content"), ToolKind::Web);
    assert_eq!(tool_kind("invoke_subagent"), ToolKind::Agent);
    assert_eq!(tool_kind("call_mcp_tool"), ToolKind::Mcp);
    assert_eq!(tool_kind("mcp_chord_show"), ToolKind::Mcp);
    assert_eq!(tool_kind("ask_question"), ToolKind::Other);
}

#[test]
fn a_call_whose_result_is_still_running_stays_open() {
    let (_dir, path) = record(
        "agy-history-running",
        &lines(&[
            user(0, "2026-12-01T09:00:00Z", "Wait."),
            model(
                1,
                "2026-12-01T09:00:01Z",
                json!({"tool_calls": [{"name": "run_command", "args": {"CommandLine": "sleep 60"}}]}),
            ),
            result(2, "2026-12-01T09:00:02Z", "RUNNING", "partial"),
        ]),
        "",
    );
    let told = told(&test_read(&path));
    assert_eq!(
        told,
        [
            "message step-0 Wait.",
            "turn step-0 gemini-4-neon-high",
            "call step-1#0 run_command Command",
            r#"input step-1#0 {"CommandLine":"sleep 60"}"#,
        ]
    );
}

/// The steps of a turn whose prompt, answer and result were each cut
/// short in the readable record.
fn cut_steps(cut: &str) -> Vec<Value> {
    let mut steps = vec![
        user(0, "2026-12-01T09:00:00Z", &format!("Ask {cut}")),
        model(
            1,
            "2026-12-01T09:00:01Z",
            json!({"tool_calls": [{"name": "read_file", "args": {"Path": "a"}}]}),
        ),
        result(2, "2026-12-01T09:00:02Z", "DONE", &format!("Read {cut}")),
        model(
            3,
            "2026-12-01T09:00:03Z",
            json!({"content": format!("Answer {cut}")}),
        ),
    ];
    if cut == "head" {
        for step in &mut steps {
            if step.get("content").is_some() {
                step["truncated_fields"] = json!(["content"]);
            }
        }
    }
    steps
}

#[test]
fn content_cut_short_is_read_whole_from_the_full_record() {
    let (dir, path) = record("agy-history-cut", &lines(&cut_steps("head")), "");
    let full = dir.join(FULL);
    std::fs::write(
        &full,
        lines(&cut_steps("whole"))
            .into_iter()
            .map(|line| line + "\n")
            .collect::<String>(),
    )
    .unwrap();
    let history = test_read(&path);
    let whole = told(&history);
    assert_eq!(whole[0], "message step-0 Ask whole");
    assert_eq!(whole[4], "result step-1#0 false Read whole");
    assert_eq!(whole[5], "text Answer whole");
    assert!(matches!(
        history.items[4].event,
        Event::ToolFinished {
            truncated: false,
            ..
        }
    ));

    // Without the full record, the head stays and a result says it was cut.
    std::fs::remove_file(&full).unwrap();
    let history = test_read(&path);
    let head = told(&history);
    assert_eq!(head[0], "message step-0 Ask head");
    assert_eq!(head[4], "result step-1#0 false Read head");
    assert_eq!(head[5], "text Answer head");
    assert!(matches!(
        history.items[4].event,
        Event::ToolFinished {
            truncated: true,
            ..
        }
    ));
}

#[test]
fn a_record_that_grows_during_the_read_is_read_as_it_was_when_opened() {
    let (_dir, path) = record(
        "agy-history-grows",
        &lines(&[
            user(0, "2026-12-01T09:00:00Z", "One."),
            model(1, "2026-12-01T09:00:01Z", json!({"content": "First."})),
        ]),
        "",
    );
    let later = user(2, "2026-12-01T09:00:02Z", "Two.").to_string() + "\n";
    let mut reader = Reader::new(crate::adapter::test_registry());
    let mut grown = false;
    lines_of(&path, |line| {
        reader.line(line);
        if !grown {
            grown = true;
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap();
            std::io::Write::write_all(&mut file, later.as_bytes()).unwrap();
        }
    });
    let told_then = told(&reader.finish(0, false));
    assert_eq!(told_then.last().unwrap(), "end Done -");
    assert!(!told_then.iter().any(|line| line.contains("Two.")));
    assert_eq!(told(&test_read(&path)).last().unwrap(), "turn step-2 -");
}

fn lines_of(path: &Path, each: impl FnMut(&[u8])) {
    crate::claude_history::lines(path, None, each).unwrap();
}

#[test]
fn a_line_too_long_to_hold_is_passed_over() {
    let long = user(
        1,
        "2026-12-01T09:00:01Z",
        &"x".repeat(crate::claude_history::LINE_KEEP + 1),
    );
    let (_dir, path) = record(
        "agy-history-long-line",
        &lines(&[
            user(0, "2026-12-01T09:00:00Z", "Short."),
            long,
            model(2, "2026-12-01T09:00:02Z", json!({"content": "Answered."})),
        ]),
        "",
    );
    let told = told(&test_read(&path));
    assert_eq!(
        told,
        [
            "message step-0 Short.",
            "turn step-0 gemini-4-neon-high",
            "text Answered.",
            "end Done -",
        ]
    );
}

#[test]
fn a_call_of_chord_s_tool_reads_as_its_own_and_the_schema_read_does_not() {
    let (_dir, path) = record("agy-history-fixture", &[], RECORD);
    let told = told(&test_read(&path));
    assert_eq!(
        told,
        [
            "message step-1 Show me the readme.",
            "turn step-1 gemini-4-neon-high",
            "thinking Read the tool's schema first.",
            "call step-2#0 read_file Read",
            r#"input step-2#0 {"Path":"/home/ada/.gemini/antigravity-cli/mcp/chord/show.json"}"#,
            r#"result step-2#0 false {"name":"show"}"#,
            "call step-4#0 mcp__chord__show Mcp",
            r#"input step-4#0 {"line":3,"path":"README.md"}"#,
            "call step-4#1 run_command Command",
            r#"input step-4#1 {"CommandLine":"ls","WaitMsBeforeAsync":5000,"toolSummary":"List the files"}"#,
            "result step-4#0 false Shown.",
            "result step-4#1 false README.md",
            "text It is open beside you.",
            "end Done -",
            "message step-8 Describe the image.",
            "turn step-8 gemini-4-neon-high",
            "end Failed generating and executing: transport error (InvalidArgument, HTTP 400): Unable to process input image.",
        ]
    );
}

#[test]
fn only_a_call_of_a_server_s_tool_is_named_as_one() {
    let call = |server: &str, tool: &str| json!({"ServerName": server, "ToolName": tool, "Arguments": {"path": "a.txt"}});
    assert_eq!(
        test_mcp_call("call_mcp_tool", &call("chord", "diff")),
        Some(("mcp__chord__diff".into(), json!({"path": "a.txt"})))
    );
    assert_eq!(
        test_mcp_call("call_mcp_tool", &call("github", "create_issue")),
        Some(("mcp__github__create_issue".into(), json!({"path": "a.txt"})))
    );
    assert_eq!(
        test_mcp_call(
            "call_mcp_tool",
            &json!({"ServerName": "chord", "ToolName": "notes"})
        ),
        Some(("mcp__chord__notes".into(), json!({})))
    );
    // Arguments a model writes as text are read where they hold an object,
    // and any other value is the tool's input under `input`.
    let with = |arguments: Value| {
        test_mcp_call(
            "call_mcp_tool",
            &json!({"ServerName": "chord", "ToolName": "show", "Arguments": arguments}),
        )
        .map(|(_, arguments)| arguments)
    };
    assert_eq!(
        with(json!(r#"{"path": "a.txt"}"#)),
        Some(json!({"path": "a.txt"}))
    );
    assert_eq!(with(json!("a.txt")), Some(json!({"input": "a.txt"})));
    assert_eq!(with(json!("[1]")), Some(json!({"input": "[1]"})));
    assert_eq!(with(json!([1])), Some(json!({"input": [1]})));
    // A call that names no server or no tool says nothing of whose it is.
    assert_eq!(test_mcp_call("call_mcp_tool", &call("", "show")), None);
    assert_eq!(
        test_mcp_call("call_mcp_tool", &json!({"ToolName": "show"})),
        None
    );
    // A server given to a conversation: its tool by its own name, read as
    // Chord's only where Chord's server has that tool.
    let given = json!({"path": "a.txt"});
    assert_eq!(
        test_mcp_call("mcp_chord_present", &given),
        Some(("mcp__chord__present".into(), given.clone()))
    );
    assert_eq!(
        test_mcp_call("mcp_chord_browser_open", &given),
        Some(("mcp__chord__browser_open".into(), given.clone()))
    );
    assert_eq!(test_mcp_call("mcp_chord_plugin_tool", &given), None);
    assert_eq!(test_mcp_call("mcp_acpspike_spike_sleep", &given), None);
    // Reading a tool's schema, or any other built-in, is no call of it.
    for name in ["read_file", "run_command", "show"] {
        assert_eq!(test_mcp_call(name, &call("chord", "show")), None, "{name}");
    }
}

/// Sets when a record last changed, in seconds since the epoch.
fn changed_at(path: &Path, seconds: u64) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
        .unwrap();
}

/// 2026-12-01T09:00:00Z, in seconds since the epoch.
const NINE: u64 = 1_796_115_600;

#[test]
fn the_context_is_what_the_last_counted_step_read_and_wrote() {
    let (_dir, path) = record(
        "agy-standing",
        &lines(&[
            user(0, "2026-12-01T09:00:00Z", "Go."),
            model(
                1,
                "2026-12-01T09:00:01Z",
                json!({"tool_calls": [{"name": "list_dir", "args": {}}]}),
            ),
            result(2, "2026-12-01T09:00:02Z", "DONE", "a b"),
            model(
                3,
                "2026-12-01T09:00:03Z",
                json!({"content": "Done.", "input_tokens": 5000, "cache_read_tokens": 120000, "output_tokens": 300}),
            ),
            json!({"step_index": 4, "type": "SYSTEM_MESSAGE", "created_at": "2026-12-01T09:00:09Z", "content": "a note"}),
        ]),
        "{\"step_index\":5,",
    );
    changed_at(&path, NINE);
    let standing = standing(&path).unwrap();
    assert_eq!(standing.context, 125_300);
    assert_eq!(standing.at, (NINE + 9) * 1000, "the last step's time");
    assert!(standing.hour);
    changed_at(&path, NINE + 60);
    assert_eq!(
        standing_at(&path),
        (NINE + 60) * 1000,
        "the record's last change where it is later"
    );
}

fn standing_at(path: &Path) -> u64 {
    standing(path).unwrap().at
}

#[test]
fn a_record_with_no_counts_says_nothing_of_how_it_stands() {
    let (_dir, path) = record(
        "agy-standing-none",
        &lines(&[
            user(0, "2026-12-01T09:00:00Z", "Go."),
            json!({"step_index": 1, "type": "PLANNER_RESPONSE", "created_at": "2026-12-01T09:00:01Z", "content": "Hm."}),
        ]),
        "not json\n",
    );
    assert_eq!(standing(&path), None);
    assert_eq!(standing(&path.with_file_name("absent.jsonl")), None);
}

#[test]
fn the_user_s_words_and_the_model_s_are_quoted_and_nothing_else() {
    let (_dir, path) = record(
        "agy-said",
        &lines(&[
            user(0, "2026-12-01T09:00:00Z", "First."),
            model(
                1,
                "2026-12-01T09:00:01Z",
                json!({"content": "One.", "thinking": "hidden"}),
            ),
            user(2, "2026-12-01T09:00:02Z", "Second."),
            model(
                3,
                "2026-12-01T09:00:03Z",
                json!({"content": "Looking.", "tool_calls": [{"name": "list_dir", "args": {}}]}),
            ),
            result(4, "2026-12-01T09:00:04Z", "DONE", "tool output"),
            model(5, "2026-12-01T09:00:05Z", json!({"content": "Two."})),
            user(6, "2026-12-01T09:00:06Z", "Third."),
            model(7, "2026-12-01T09:00:07Z", json!({"content": "   "})),
        ]),
        "",
    );
    assert_eq!(first_said(&path).as_deref(), Some("First."));
    let said: Vec<(bool, String)> = last_said(&path, 2)
        .into_iter()
        .map(|said| (said.user, said.text))
        .collect();
    assert_eq!(
        said,
        [
            (true, "Second.".to_string()),
            (false, "Looking.\n\nTwo.".to_string()),
            (true, "Third.".to_string()),
        ]
    );
}

#[test]
fn a_failed_model_step_is_never_quoted_as_the_model_s_words() {
    let blocked = json!({"status": "ERROR", "content": "one\ntwo\nthr"});
    let (_dir, path) = record(
        "agy-said-failed",
        &lines(&[
            user(0, "2026-12-01T09:00:00Z", "Count."),
            model(1, "2026-12-01T09:00:01Z", blocked.clone()),
            model(2, "2026-12-01T09:00:02Z", json!({"content": "One\nTwo"})),
            user(3, "2026-12-01T09:00:03Z", "Again."),
            model(4, "2026-12-01T09:00:04Z", blocked),
        ]),
        "",
    );
    let said: Vec<(bool, String)> = last_said(&path, 2)
        .into_iter()
        .map(|said| (said.user, said.text))
        .collect();
    assert_eq!(
        said,
        [
            (true, "Count.".to_string()),
            (false, "One\nTwo".to_string()),
            (true, "Again.".to_string()),
        ]
    );
}

#[test]
fn a_briefing_names_the_whole_record_where_it_is_there() {
    let (_dir, path) = record("agy-searched", &[], "");
    assert_eq!(searched(&path), path);
    let full = path.with_file_name(FULL);
    std::fs::write(&full, "").unwrap();
    assert_eq!(searched(&path), full);
}

#[test]
fn a_rewritten_or_vanished_transcript_reads_fresh_and_never_splices_mismatched_steps() {
    let (dir, path) = record(
        "agy-history-rewritten",
        &lines(&[
            user(0, "2026-12-01T09:00:00Z", "Original question."),
            model(
                1,
                "2026-12-01T09:00:01Z",
                json!({"content": "Original answer.", "input_tokens": 150_000, "cache_read_tokens": 0, "output_tokens": 50}),
            ),
        ]),
        "",
    );
    let full = dir.join(FULL);
    // Write a full record whose step 0 is a USER_INPUT and step 1 is a
    // PLANNER_RESPONSE with old text and timestamps.
    std::fs::write(
        &full,
        lines(&[
            user(0, "2026-12-01T09:00:00Z", "Stale full text"),
            model(
                1,
                "2026-12-01T09:00:01Z",
                json!({"content": "Stale full answer"}),
            ),
        ])
        .join("\n")
            + "\n",
    )
    .unwrap();
    assert_eq!(standing(&path).unwrap().context, 150_050);

    // Compact/rewrite transcript.jsonl in place with fewer/different steps and
    // a lower token count: step 0 changed type, and step 1 kept the same index
    // and type (PLANNER_RESPONSE) with a newer timestamp. Neither may pull
    // stale content from the older full record.
    let rewritten = lines(&[
        json!({
            "step_index": 0,
            "source": "MODEL",
            "type": "PLANNER_RESPONSE",
            "status": "DONE",
            "created_at": "2026-12-01T09:05:00Z",
            "model": "gemini-4-neon-high",
            "content": "Compacted summary.",
            "truncated_fields": ["content"],
            "input_tokens": 12_000,
            "cache_read_tokens": 0,
            "output_tokens": 100,
        }),
        json!({
            "step_index": 1,
            "source": "MODEL",
            "type": "PLANNER_RESPONSE",
            "status": "DONE",
            "created_at": "2026-12-01T09:05:01Z",
            "model": "gemini-4-neon-high",
            "content": "Compacted answer.",
            "truncated_fields": ["content"],
            "input_tokens": 12_500,
            "cache_read_tokens": 0,
            "output_tokens": 50,
        }),
        user(2, "2026-12-01T09:06:00Z", "Follow-up after compact."),
        model(
            3,
            "2026-12-01T09:06:01Z",
            json!({"content": "Handled.", "input_tokens": 14_000, "cache_read_tokens": 0, "output_tokens": 20}),
        ),
    ]);
    std::fs::write(&path, rewritten.join("\n") + "\n").unwrap();

    let history = test_read(&path);
    let items = told(&history);
    assert!(
        items.iter().any(|item| item == "text Compacted summary."),
        "{items:?}"
    );
    assert!(
        items.iter().any(|item| item == "text Compacted answer."),
        "{items:?}"
    );
    assert!(
        !items
            .iter()
            .any(|item| item.contains("Stale full") || item.contains("Original")),
        "{items:?}"
    );
    assert_eq!(standing(&path).unwrap().context, 14_020);
    assert_eq!(
        first_said(&path).as_deref(),
        Some("Follow-up after compact.")
    );

    // If the transcript then vanishes, reads return empty/None cleanly.
    std::fs::remove_file(&path).unwrap();
    assert!(test_read(&path).items.is_empty());
    assert_eq!(standing(&path), None);
    assert_eq!(first_said(&path), None);
    assert!(last_said(&path, 3).is_empty());
}

#[test]
fn only_a_whole_completed_model_step_can_offer_a_command() {
    for (fields, expected) in [
        (json!({}), true),
        (json!({"source":"SYSTEM"}), false),
        (json!({"status":"RUNNING"}), false),
        (json!({"status":"ERROR"}), false),
        (json!({"truncated_fields":["content"]}), false),
    ] {
        let mut reply = model(1, "2026-12-01T09:00:01Z", fields);
        reply["content"] = json!("`! touch file`");
        let (_home, path) = record("agy-offer", &lines(&[reply]), "");
        let history = test_read(&path);
        assert_eq!(
            history.items.iter().any(|i| matches!(
                i.event,
                Event::Text {
                    may_offer_command: true,
                    ..
                }
            )),
            expected
        );
    }
}
