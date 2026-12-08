//! Real Claude Code sessions with goals, as `fixtures/claude-goals` keeps
//! them for each version checked, read back through the stream as a
//! session reads them: its stdout a line at a time, and its transcript as
//! far as the agent had written it by each turn's end.

use serde_json::Value;

use super::*;
use crate::goals::{GoalSaid, Held};

/// The versions captured, oldest first.
const VERSIONS: &[&str] = &["2.1.336", "2.1.337"];

/// The tries in a row the `failed` scenario ends with: after the user's
/// second message, nine checks, the agent working after all but the last.
const TRIES_AFTER_THE_USER_WROTE: u32 = 8;

fn fixture(version: &str, scenario: &str, kind: &str) -> Vec<Value> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/claude-goals")
        .join(format!("{version}-{scenario}.{kind}.jsonl"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The messages each scenario sent, in order.
fn sent(scenario: &str) -> &'static [&'static str] {
    match scenario {
        "met" => &[
            "/goal The file done.txt exists containing the word done",
            "Create done.txt containing the word done.",
        ],
        "notmet-met" => &[
            "/goal The files a.txt, b.txt and c.txt all exist",
            "Create a.txt only, then stop and wait.",
        ],
        "failed" => &[
            "/goal The user has typed the word banana into this chat themselves",
            "Say hello and stop.",
        ],
        "clear" => &[
            "/goal ship the feature",
            "/goal clear",
            "/goal clear",
            "/goal",
        ],
        "clear-midturn" => &[
            "/goal The file x.txt exists",
            "Count slowly from 1 to 5 using five separate bash commands sleep 1 && echo N.",
            "/goal clear",
        ],
        "hooks-off" => &["/goal ship"],
        _ => unreachable!(),
    }
}

/// What the stream says of the goal in a scenario, each with the message
/// it answers and the setting it is about.
fn replayed(version: &str, scenario: &str) -> Vec<(GoalSaid, Option<String>, Option<u64>)> {
    let lines = fixture(version, scenario, "stdout");
    let transcript = fixture(version, scenario, "transcript");
    let messages: Vec<String> = lines
        .iter()
        .filter(|line| line["type"] == "command_lifecycle" && line["state"] == "queued")
        .map(|line| line["command_uuid"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(messages.len(), sent(scenario).len(), "{version} {scenario}");
    let session = lines
        .iter()
        .find_map(|line| line["session_id"].as_str())
        .unwrap()
        .to_string();

    let home = crate::scratch::Scratch::new("claude-goal-fixtures");
    let project = home.join("project");
    let folder = home
        .join("projects")
        .join(crate::claude_records::mangle(&project));
    std::fs::create_dir_all(&folder).unwrap();
    // The transcript as the agent had written it by the end of the turn
    // of the message at `next`: up to that message's entries, which begin
    // with the goal records its command wrote just before it.
    let written = |next: usize| {
        // A message queued while a turn ran has no entry of its own
        // there: the next that has one ends it.
        let own = |message: &String| {
            transcript.iter().position(|entry| {
                matches!(entry["type"].as_str(), Some("user" | "system"))
                    && entry.to_string().contains(message.as_str())
            })
        };
        let end = messages
            .iter()
            .skip(next)
            .find_map(own)
            .map_or(transcript.len(), |mut end| {
                while end > 0 && transcript[end - 1]["attachment"]["sentinel"] == true {
                    end -= 1;
                }
                end
            });
        let text: String = transcript[..end]
            .iter()
            .map(|entry| format!("{entry}\n"))
            .collect();
        for name in [session.as_str(), "s-1"] {
            std::fs::write(folder.join(format!("{name}.jsonl")), &text).unwrap();
        }
    };
    let mut stream = tests::stream_for_fixtures();
    stream.records_at = Some((home.to_path_buf(), project));
    for (message, text) in messages.iter().zip(sent(scenario)) {
        stream.message(message, text, &[]).unwrap();
    }
    let mut said = Vec::new();
    let mut turn = 0;
    for line in &lines {
        if line["type"] == "result" {
            turn += 1;
            written(turn);
        }
        let reading = stream.read(&line.to_string());
        // A goal's check is its goal line alone, never a Stop hook's say
        // for the turn's end.
        if line["isSynthetic"] == true && line.to_string().contains("Stop hook feedback") {
            assert_eq!(stream.stop_said.hook, None, "{version} {scenario}");
        }
        for event in reading.events {
            if let Event::Goal {
                said: goal,
                command,
                setting,
            } = event
            {
                said.push((goal, command, setting));
            }
        }
    }
    said
}

fn kinds(said: &[(GoalSaid, Option<String>, Option<u64>)]) -> Vec<String> {
    said.iter()
        .map(|(said, _, _)| {
            serde_json::to_value(said).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}

#[test]
fn a_goal_met_is_set_by_its_command_and_ends_with_what_it_took() {
    for version in VERSIONS {
        for scenario in ["met", "notmet-met"] {
            let said = replayed(version, scenario);
            assert_eq!(kinds(&said), ["set", "met"], "{version} {scenario}");
            let (_, command, setting) = &said[0];
            assert!(command.is_some() && *setting == Some(1));
            let (met, command, setting) = &said[1];
            assert_eq!((command, *setting), (&None, Some(1)));
            let GoalSaid::Met {
                iterations,
                tokens,
                seconds,
                ..
            } = met
            else {
                unreachable!()
            };
            assert_eq!(*iterations, Some(1), "{version} {scenario}");
            assert!(tokens.unwrap() > 0 && seconds.unwrap() > 0);
        }
    }
}

#[test]
fn a_goal_not_met_is_checked_in_the_turn_until_the_agent_s_own_cap() {
    for version in VERSIONS {
        // The goal's turns end at the agent's own cap, nine checks in a
        // row; each check the agent was fed back is one not met.
        for scenario in ["failed", "clear"] {
            let said = replayed(version, scenario);
            let fed = fixture(version, scenario, "stdout")
                .iter()
                .filter(|line| {
                    line["isSynthetic"] == true && line.to_string().contains("Stop hook feedback")
                })
                .count();
            let checks = said
                .iter()
                .filter(|(said, _, setting)| {
                    matches!(said, GoalSaid::NotMet { .. }) && *setting == Some(1)
                })
                .count();
            assert!(fed >= 9, "{version} {scenario}");
            assert_eq!(checks, fed, "{version} {scenario}");
            assert!(
                !kinds(&said)
                    .iter()
                    .any(|kind| kind == "met" || kind == "failed"),
                "{version} {scenario}"
            );
        }
    }
}

#[test]
fn a_goal_cleared_and_shown_answers_each_command() {
    for version in VERSIONS {
        let said = replayed(version, "clear");
        let answers: Vec<_> = said
            .iter()
            .filter(|(said, _, _)| !matches!(said, GoalSaid::NotMet { .. }))
            .collect();
        assert_eq!(
            answers
                .iter()
                .map(|(said, _, _)| said.clone())
                .collect::<Vec<_>>(),
            [
                GoalSaid::Set {
                    objective: "ship the feature".into()
                },
                GoalSaid::Cleared {
                    objective: Some("ship the feature".into())
                },
                GoalSaid::Cleared { objective: None },
                GoalSaid::Shown {
                    text: "No goal set. Usage: `/goal <condition>`".into()
                },
            ],
            "{version}"
        );
        // Each answer names its own command.
        let commands: std::collections::HashSet<_> = answers
            .iter()
            .map(|(_, command, _)| command.clone().unwrap())
            .collect();
        assert_eq!(commands.len(), 4);
        // A clear sent while the goal's turn runs waits for it.
        let said = replayed(version, "clear-midturn");
        assert_eq!(kinds(&said).first().map(String::as_str), Some("set"));
        assert!(
            matches!(said.last().unwrap().0, GoalSaid::Cleared { .. }),
            "{version}: {said:?}"
        );
    }
}

#[test]
fn a_session_whose_hooks_are_off_refuses_the_goal() {
    for version in VERSIONS {
        let said = replayed(version, "hooks-off");
        assert!(
            matches!(
                said.as_slice(),
                [(GoalSaid::Refused { objective, reason }, Some(_), _)]
                    if objective == "ship" && reason.starts_with("/goal can't run while hooks are restricted")
            ),
            "{version}: {said:?}"
        );
    }
}

/// The id of the message that carried the first command of a scenario,
/// as its stdout reports the command's lifecycle.
fn first_command(version: &str, scenario: &str) -> String {
    fixture(version, scenario, "stdout")
        .iter()
        .find(|line| line["type"] == "command_lifecycle")
        .and_then(|line| line["command_uuid"].as_str())
        .unwrap_or_else(|| panic!("{version}-{scenario}: no command_lifecycle"))
        .to_string()
}

#[test]
fn the_transcript_holds_each_scenario_s_last_setting_and_its_end() {
    let held = |version: &str, scenario: &str| -> Option<Held> {
        let records: Vec<_> = fixture(version, scenario, "transcript")
            .iter()
            .filter_map(crate::claude_goals::entry)
            .collect();
        crate::claude_goals::held(&records)
    };
    for version in VERSIONS {
        let met = held(version, "met").unwrap();
        assert!(matches!(
            met.ended.as_deref(),
            Some(GoalSaid::Met {
                iterations: Some(1),
                ..
            })
        ));
        assert!(met.at.is_some() && met.ended_at >= met.at);
        let failed = held(version, "failed").unwrap();
        let not_met = fixture(version, "failed", "transcript")
            .iter()
            .filter(|entry| {
                entry["attachment"]["type"] == "goal_status"
                    && entry["attachment"]["met"] == false
                    && entry["attachment"]["sentinel"] != true
            })
            .count();
        assert!(not_met >= 9);
        assert_eq!(
            (failed.checks as usize, failed.ended.is_none()),
            (not_met, true)
        );
        assert!(failed.check.is_some() && failed.check_at.is_some());
        // The user wrote once between the checks: the tries count from
        // there, each a check the agent worked after, the last one not.
        assert_eq!(failed.tries, TRIES_AFTER_THE_USER_WROTE, "{version}");
        let cleared = held(version, "clear").unwrap();
        assert!(matches!(
            cleared.ended.as_deref(),
            Some(GoalSaid::Cleared { .. })
        ));
        assert_eq!(held(version, "hooks-off"), None);
        // Each setting is known by the message that carried its command.
        for scenario in ["met", "notmet-met", "clear"] {
            let by = held(version, scenario).and_then(|held| held.by);
            assert_eq!(
                by,
                Some(first_command(version, scenario)),
                "{version}-{scenario}"
            );
        }
    }
}
