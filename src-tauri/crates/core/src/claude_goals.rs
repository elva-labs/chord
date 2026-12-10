//! Claude Code's own goals: how a goal is set in a session, how the
//! session says what becomes of it, and where its transcript keeps that.
//!
//! A goal is set by sending the session `/goal <objective>` as a message,
//! and cleared by `/goal clear`. The agent answers each at once with a
//! line of its own, `Goal set: <objective>` or `Goal cleared: <objective>`,
//! or with why it will not take the goal: where hooks are off for the user,
//! or the folder is not trusted. A command sent while a turn runs waits for
//! that turn to end.
//!
//! The goal is a Stop hook of its own: at every stop a small model reads
//! the transcript and judges whether the objective is met. Where it is not,
//! the agent says so on its stream as a Stop hook's feedback, `[<objective>]:
//! <reason>`, and goes on in the same turn. The transcript keeps a
//! `goal_status` record of each judgment: not met with the reason, met with
//! the reason, the tries, time and output tokens it took, or failed, where
//! the judge found it cannot be met. A record marked as a sentinel says the
//! goal was set, or with met, that it was cleared. The agent reads the last
//! of them back on a resume, so the goal survives one.
//!
//! Chord pauses a goal by clearing it in the session once the running turn
//! ends, keeping it, and resumes it by setting it again, which starts a
//! turn. It stops one that had its tries by stopping the turn and clearing
//! it there.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::PathBuf;

use serde_json::Value;

use std::sync::Mutex;

use crate::goals::{Ask, Engine, Goal, GoalEngine, GoalSaid, Held, Refusal, Sent, Target};

/// The command that sets, clears and shows a session's goal.
pub const COMMAND: &str = "/goal";

/// What the agent takes after the command as clearing the goal.
const CLEARS: &[&str] = &["clear", "stop", "off", "reset", "none", "cancel"];

/// How the agent's own answers to the command begin. A refusal begins with
/// the command's name.
const SET: &str = "Goal set: ";
const CLEARED: &str = "Goal cleared: ";
const NONE_SET: &str = "No goal set";
const ANSWERS: &[&str] = &[
    SET,
    CLEARED,
    NONE_SET,
    "Goal active: ",
    "Goal paused: ",
    "Goal condition is limited",
    "/goal ",
];

/// The kind of the transcript's records of the goal.
const GOAL_STATUS: &str = "goal_status";

/// What follows the command in `text`, trimmed, where `text` is a goal
/// command; None where it is not one.
pub(crate) fn args(text: &str) -> Option<&str> {
    let rest = text.trim().strip_prefix(COMMAND)?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim())
}

/// Whether the agent takes `args` after the command as clearing the goal.
fn clears(args: &str) -> bool {
    CLEARS.iter().any(|word| args.eq_ignore_ascii_case(word))
}

/// What the agent's answer `said` to a goal command with `args` says of
/// the goal; None where `said` is no answer to one.
pub(crate) fn answered(args: &str, said: &str) -> Option<GoalSaid> {
    let said = said.trim();
    if !ANSWERS.iter().any(|answer| said.starts_with(answer)) {
        return None;
    }
    if let Some(objective) = said.strip_prefix(SET) {
        return Some(GoalSaid::Set {
            objective: objective.trim().to_string(),
        });
    }
    if let Some(objective) = said.strip_prefix(CLEARED) {
        return Some(GoalSaid::Cleared {
            objective: Some(objective.trim().to_string()),
        });
    }
    if clears(args) && said.starts_with(NONE_SET) {
        return Some(GoalSaid::Cleared { objective: None });
    }
    if args.is_empty() || clears(args) {
        return Some(GoalSaid::Shown {
            text: said.to_string(),
        });
    }
    Some(GoalSaid::Refused {
        objective: args.to_string(),
        reason: said.to_string(),
    })
}

/// The goal's part of what the Stop hooks fed the agent, `said`, where the
/// goal is `objective`: its reason, and what the other hooks said, apart.
/// None where the goal's hook said nothing.
pub(crate) fn fed(said: &str, objective: &str) -> Option<(String, String)> {
    let label = format!("[{}]: ", objective.trim());
    let start = said.find(&label)?;
    let from = start + label.len();
    let end = said[from..]
        .find("\n\n[")
        .map_or(said.len(), |next| from + next);
    let reason = said[from..end].trim().to_string();
    let rest = format!("{}{}", &said[..start], &said[end..]);
    Some((reason, rest.trim().to_string()))
}

/// What a transcript entry says of the goal, with when, in milliseconds
/// since the epoch; None for an entry that is no record of it.
pub(crate) fn record(entry: &Value) -> Option<(GoalSaid, Option<u64>)> {
    let status = &entry["attachment"];
    if entry["type"] != "attachment" || status["type"] != GOAL_STATUS {
        return None;
    }
    let objective = status["condition"].as_str()?.trim().to_string();
    let reason = status["reason"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    let met = status["met"] == true;
    let iterations = status["iterations"]
        .as_u64()
        .map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    let tokens = status["tokens"].as_u64();
    let seconds = status["durationMs"].as_u64().map(|ms| (ms + 500) / 1000);
    let said = if status["sentinel"] == true {
        if met {
            GoalSaid::Cleared {
                objective: Some(objective),
            }
        } else {
            GoalSaid::Set { objective }
        }
    } else if met {
        GoalSaid::Met {
            objective,
            reason,
            iterations,
            tokens,
            seconds,
        }
    } else if status["failed"] == true {
        GoalSaid::Failed {
            objective,
            reason,
            iterations,
            tokens,
            seconds,
        }
    } else {
        GoalSaid::NotMet { objective, reason }
    };
    let at = entry["timestamp"]
        .as_str()
        .and_then(crate::claude_history::millis);
    Some((said, at))
}

/// What a transcript entry is to the goal: a record of it, with when in
/// milliseconds since the epoch, the goal command with the id of the
/// message that carried it, a message the user wrote, or the agent at work
/// in the main thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Entry {
    Said(GoalSaid, Option<u64>),
    Command(String),
    Wrote,
    /// The agent's message, by its id where it has one.
    Worked(Option<String>),
}

/// How the transcript writes the goal command a message carried.
const COMMAND_ENTRY: &str = "<command-name>/goal</command-name>";

/// What transcript entry `entry` is to the goal; None for one that is
/// nothing to it.
pub(crate) fn entry(entry: &Value) -> Option<Entry> {
    if let Some((said, at)) = record(entry) {
        return Some(Entry::Said(said, at));
    }
    if entry["isSidechain"] == true {
        return None;
    }
    match entry["type"].as_str()? {
        "assistant" if entry["message"]["model"] != "<synthetic>" => Some(Entry::Worked(
            entry["message"]["id"].as_str().map(str::to_string),
        )),
        "user" if entry["isMeta"] != true && entry["isSynthetic"] != true => {
            let content = &entry["message"]["content"];
            let text = match content {
                Value::String(text) => text.as_str(),
                Value::Array(blocks) => blocks
                    .iter()
                    .find(|block| block["type"] == "text")
                    .and_then(|block| block["text"].as_str())?,
                _ => return None,
            };
            let text = text.trim_start();
            if text.starts_with(COMMAND_ENTRY) {
                return entry["uuid"]
                    .as_str()
                    .map(|uuid| Entry::Command(uuid.to_string()));
            }
            let command = text.starts_with("<command-") || text.starts_with("<local-command");
            (!command).then_some(Entry::Wrote)
        }
        _ => None,
    }
}

/// The last setting of the goal `entries` hold, in the transcript's order,
/// and what became of it. The first end of a setting is its end: a clear
/// after it was met changes nothing. A check that found it not met is a
/// try once the agent works after it; a message of the user's counts the
/// tries afresh. The transcript writes a setting's record just before the
/// command that made it, which is known by the message that carried it.
pub(crate) fn held(entries: &[Entry]) -> Option<Held> {
    let mut held: Option<Held> = None;
    let mut pending = false;
    let mut unclaimed = false;
    let mut worked: Option<&String> = None;
    for entry in entries {
        if let Entry::Command(by) = entry {
            if let Some(held) = held.as_mut().filter(|_| unclaimed) {
                held.by = Some(by.clone());
            }
            unclaimed = false;
            continue;
        }
        unclaimed = false;
        let (said, at) = match entry {
            Entry::Said(said, at) => (said, at),
            Entry::Command(_) => continue,
            Entry::Wrote => {
                if let Some(held) = held.as_mut() {
                    held.tries = 0;
                }
                pending = false;
                continue;
            }
            Entry::Worked(message) => {
                if message.is_some() {
                    worked = message.as_ref();
                }
                if let Some(held) = held.as_mut().filter(|held| pending && held.ended.is_none()) {
                    held.tries = held.tries.saturating_add(1);
                }
                pending = false;
                continue;
            }
        };
        let begun = |objective: &str| Held {
            objective: objective.to_string(),
            ..Held::default()
        };
        match said {
            GoalSaid::Set { objective } => {
                pending = false;
                unclaimed = true;
                held = Some(Held {
                    at: *at,
                    ..begun(objective)
                });
            }
            GoalSaid::NotMet { objective, reason } => {
                let going = held
                    .as_mut()
                    .filter(|held| held.ended.is_none() && held.objective == *objective);
                let going = match going {
                    Some(going) => going,
                    None => held.insert(begun(objective)),
                };
                going.checks = going.checks.saturating_add(1);
                going.check = Some(reason.clone());
                going.check_at = *at;
                going.check_after = worked.cloned();
                pending = true;
            }
            GoalSaid::Met { objective, .. }
            | GoalSaid::Failed { objective, .. }
            | GoalSaid::Cleared {
                objective: Some(objective),
            } => {
                pending = false;
                let going = held.as_mut().filter(|held| held.objective == *objective);
                let going = match going {
                    Some(going) => going,
                    None => held.insert(begun(objective)),
                };
                if going.ended.is_none() {
                    going.ended = Some(Box::new(said.clone()));
                    going.ended_at = *at;
                    going.ended_after = worked.cloned();
                }
            }
            _ => {}
        }
    }
    held
}

/// Whether a transcript line may be an entry [`entry`] keeps, found
/// without reading it whole.
fn may_be_entry(line: &[u8]) -> bool {
    let has = |needle: &[u8]| line.windows(needle.len()).any(|w| w == needle);
    has(GOAL_STATUS.as_bytes()) || has(br#""type":"user""#) || has(br#""type":"assistant""#)
}

/// A session's transcript, read for the goal's entries as it grows.
pub(crate) struct Records {
    /// The account's configuration folder, the project and the session,
    /// by which the transcript is found once there is one.
    dir: PathBuf,
    project: PathBuf,
    session: String,
    path: Option<PathBuf>,
    /// Where the last read ended: past the last whole line read.
    read: u64,
}

impl Records {
    pub(crate) fn new(dir: PathBuf, project: PathBuf, session: &str) -> Self {
        Self {
            dir,
            project,
            session: session.to_string(),
            path: None,
            read: 0,
        }
    }

    /// The entries written since the last read, in order, the first read
    /// from the transcript's start: none where there is no transcript yet,
    /// and None where there is one that could not be read. A line not yet
    /// whole waits for the next read.
    pub(crate) fn since(&mut self) -> Option<Vec<Entry>> {
        if self.path.is_none() {
            self.path = crate::claude_history::find(&self.dir, &self.project, None, &self.session);
        }
        let Some(path) = &self.path else {
            return Some(Vec::new());
        };
        let Ok(mut file) = std::fs::File::open(path) else {
            return None;
        };
        let length = file.metadata().map(|m| m.len()).unwrap_or(0);
        if length < self.read {
            self.read = 0;
        }
        if file.seek(SeekFrom::Start(self.read)).is_err() {
            return None;
        }
        let mut reader = BufReader::new(file.take(length - self.read));
        let mut line = Vec::new();
        let mut entries = Vec::new();
        loop {
            line.clear();
            let Ok(read) = reader.read_until(b'\n', &mut line) else {
                return None;
            };
            if read == 0 || line.last() != Some(&b'\n') {
                break;
            }
            self.read += read as u64;
            if may_be_entry(&line) {
                if let Some(found) = serde_json::from_slice::<Value>(&line)
                    .ok()
                    .and_then(|value| entry(&value))
                {
                    entries.push(found);
                }
            }
        }
        Some(entries)
    }
}

/// Claude Code's own goals, run through its session.
pub struct Goals {
    /// The commands sent and not yet answered or dropped, by the message
    /// that carried each, the last [`Goals::KEPT`] of them.
    sent: Mutex<Vec<(String, Sent)>>,
}

/// The engine Claude Code's own goals go through.
pub static GOALS: Goals = Goals {
    sent: Mutex::new(Vec::new()),
};

impl Goals {
    /// How many unanswered commands it keeps.
    const KEPT: usize = 256;

    /// Sends the goal command with `args` to the session running the
    /// target's conversation, where one is there, for the request `sent`
    /// was, and answers with the message that carried it where it went. A conversation with none has its
    /// goal set as its session next starts. A session whose Claude Code has
    /// no goal command takes no goal; clearing one there is nothing.
    fn send(
        &self,
        target: &Target,
        args: &str,
        ask: Ask,
        goal: &Goal,
        at: Option<u64>,
        again: bool,
    ) -> Result<Option<String>, String> {
        let Some((sessions, session)) = target.live() else {
            return Ok(None);
        };
        if crate::integrated::offers(sessions, session, "goal") == Some(false) {
            if matches!(ask, Ask::Set | Ask::Resume | Ask::Restore) {
                return Err("this version of Claude Code has no /goal command".to_string());
            }
            return Ok(None);
        }
        let message = uuid::Uuid::new_v4().to_string();
        let sent = Sent {
            conversation: target.conversation.to_string(),
            generation: goal.generation.clone(),
            ask,
            at,
            again,
        };
        {
            let mut kept = self
                .sent
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if kept.len() == Self::KEPT {
                kept.remove(0);
            }
            kept.push((message.clone(), sent));
        }
        let line = format!("{COMMAND} {args}");
        let done = crate::integrated::send(sessions, session, &message, &line, &[]);
        if done.is_err() {
            self.sent(&message);
        }
        done.map(|()| Some(message))
    }
}

impl Engine for Goals {
    /// A session whose Claude Code has no goal command goes to Chord's
    /// judge. Every other is taken: one whose hooks are off, or whose
    /// folder is not trusted, refuses the goal as it is set, which then
    /// goes to the judge; one not running has it set as it starts, and
    /// handed to the judge there where it cannot take it.
    fn admit(&self, target: &Target) -> Result<GoalEngine, String> {
        let offered = target
            .live()
            .and_then(|(sessions, session)| crate::integrated::offers(sessions, session, "goal"));
        Ok(match offered {
            Some(false) => GoalEngine::Chord,
            _ => GoalEngine::Native,
        })
    }

    /// A restore sets the goal again, as a set does: what was spent on it
    /// is the goal's own, which Chord counts, not Claude Code.
    fn ask(&self, target: &Target, ask: Ask, goal: &Goal) -> Result<Goal, Refusal> {
        match ask {
            Ask::Set | Ask::Resume | Ask::Restore => {
                if clears(&goal.objective) {
                    return Err(format!(
                        "Claude Code takes \u{201c}{}\u{201d} as clearing its goal",
                        goal.objective
                    )
                    .into());
                }
                if goal.goes_on() {
                    let at = crate::goals::asked_at();
                    let sent = self.send(target, &goal.objective, ask, goal, Some(at), false)?;
                    let mut taken = goal.clone();
                    taken.asked_natively(sent, at);
                    return Ok(taken);
                }
            }
            Ask::Clear | Ask::Pause => {
                self.send(target, "clear", ask, goal, None, false)?;
            }
            Ask::Budget => {
                return Err("Claude Code keeps no budget for a goal".to_string().into());
            }
        }
        Ok(goal.clone())
    }

    fn stop(&self, target: &Target, goal: &Goal) -> Result<(), String> {
        if let Some((sessions, session)) = target.live() {
            let _ = crate::integrated::control(
                sessions,
                session,
                &crate::integrated::Control::Interrupt,
            );
        }
        self.send(target, "clear", Ask::Clear, goal, None, false)
            .map(|_| ())
    }

    fn sent(&self, message: &str) -> Option<Sent> {
        let mut kept = self
            .sent
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let at = kept.iter().position(|(m, _)| m == message)?;
        Some(kept.remove(at).1)
    }

    /// The clear goes as `/goal clear`, after anything sent before it.
    fn again(&self, target: &Target, sent: &Sent, goal: &Goal) -> Result<(), String> {
        if sent.again {
            return Ok(());
        }
        self.send(target, "clear", Ask::Clear, goal, None, true)
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_goal_command_is_the_command_and_what_follows() {
        assert_eq!(args("/goal ship it"), Some("ship it"));
        assert_eq!(args("  /goal  \n"), Some(""));
        assert_eq!(args("/goal clear"), Some("clear"));
        assert_eq!(args("/goals"), None);
        assert_eq!(args("set a /goal"), None);
    }

    #[test]
    fn the_agent_s_answers_say_what_became_of_the_goal() {
        let set = "Goal set: The file b.txt exists containing the word done";
        assert_eq!(
            answered("The file b.txt exists containing the word done", set),
            Some(GoalSaid::Set {
                objective: "The file b.txt exists containing the word done".into()
            })
        );
        assert_eq!(
            answered("clear", "Goal cleared: ship"),
            Some(GoalSaid::Cleared {
                objective: Some("ship".into())
            })
        );
        assert_eq!(
            answered("clear", "No goal set"),
            Some(GoalSaid::Cleared { objective: None })
        );
        assert_eq!(
            answered("", "No goal set. Usage: `/goal <condition>`"),
            Some(GoalSaid::Shown {
                text: "No goal set. Usage: `/goal <condition>`".into()
            })
        );
        let refused = "/goal can't run while hooks are restricted (disableAllHooks or allowManagedHooksOnly is set in settings or by policy).";
        assert_eq!(
            answered("The file e.txt exists", refused),
            Some(GoalSaid::Refused {
                objective: "The file e.txt exists".into(),
                reason: refused.into(),
            })
        );
        let untrusted = "/goal is only available in trusted workspaces. Restart, accept the trust dialog, and try again.";
        assert!(matches!(
            answered("ship", untrusted),
            Some(GoalSaid::Refused { .. })
        ));
        // Another command's answer is none of the goal's.
        assert_eq!(answered("ship", "Set effort level to high"), None);
    }

    #[test]
    fn the_goal_s_feedback_is_found_among_the_hooks() {
        let said = "[The file c.txt exists]: insufficient evidence in transcript";
        assert_eq!(
            fed(said, "The file c.txt exists"),
            Some(("insufficient evidence in transcript".into(), String::new()))
        );
        let both = "[ship]: tests fail\n\n[/tmp/hooks/lint.sh]: lint failed";
        assert_eq!(
            fed(both, "ship"),
            Some((
                "tests fail".into(),
                "[/tmp/hooks/lint.sh]: lint failed".into()
            ))
        );
        let after = "[/tmp/hooks/lint.sh]: lint failed\n\n[ship]: tests fail";
        assert_eq!(
            fed(after, "ship"),
            Some((
                "tests fail".into(),
                "[/tmp/hooks/lint.sh]: lint failed".into()
            ))
        );
        assert_eq!(fed("[/tmp/hooks/lint.sh]: lint failed", "ship"), None);
    }

    /// Records as the transcript of a real session on 2.1.337 keeps them.
    fn status(attachment: Value) -> Value {
        json!({
            "parentUuid": null,
            "type": "attachment",
            "uuid": "63fa5f66-f801-46b8-9daf-d087fa03e36d",
            "timestamp": "2026-12-08T10:39:36.913Z",
            "attachment": attachment,
        })
    }

    #[test]
    fn the_transcript_s_records_say_each_judgment() {
        let at = Some(1_796_726_376_913);
        let set =
            status(json!({"type":"goal_status","met":false,"sentinel":true,"condition":"ship"}));
        assert_eq!(
            record(&set),
            Some((
                GoalSaid::Set {
                    objective: "ship".into()
                },
                at
            ))
        );
        let not_met = status(
            json!({"type":"goal_status","met":false,"condition":"ship","reason":"insufficient evidence"}),
        );
        assert_eq!(
            record(&not_met).unwrap().0,
            GoalSaid::NotMet {
                objective: "ship".into(),
                reason: "insufficient evidence".into()
            }
        );
        let met = status(
            json!({"type":"goal_status","met":true,"condition":"ship","reason":"done","iterations":1,"durationMs":10038,"tokens":997}),
        );
        assert_eq!(
            record(&met).unwrap().0,
            GoalSaid::Met {
                objective: "ship".into(),
                reason: "done".into(),
                iterations: Some(1),
                tokens: Some(997),
                seconds: Some(10),
            }
        );
        let failed = status(
            json!({"type":"goal_status","met":false,"failed":true,"condition":"ship","reason":"only the user can","iterations":3,"durationMs":1,"tokens":5}),
        );
        assert_eq!(
            record(&failed).unwrap().0,
            GoalSaid::Failed {
                objective: "ship".into(),
                reason: "only the user can".into(),
                iterations: Some(3),
                tokens: Some(5),
                seconds: Some(0),
            }
        );
        let cleared =
            status(json!({"type":"goal_status","met":true,"sentinel":true,"condition":"ship"}));
        assert_eq!(
            record(&cleared).unwrap().0,
            GoalSaid::Cleared {
                objective: Some("ship".into())
            }
        );
        assert_eq!(
            record(&json!({"type":"attachment","attachment":{"type":"date"}})),
            None
        );
    }

    #[test]
    fn a_check_is_a_try_once_the_agent_works_after_it_and_the_user_counts_them_afresh() {
        let not_met = |reason: &str| {
            entry(&status(
                json!({"type":"goal_status","met":false,"condition":"ship","reason":reason}),
            ))
            .unwrap()
        };
        let set = entry(&status(
            json!({"type":"goal_status","met":false,"sentinel":true,"condition":"ship"}),
        ))
        .unwrap();
        let work =
            entry(&json!({"type":"assistant","message":{"model":"m","content":[]}})).unwrap();
        let wrote =
            entry(&json!({"type":"user","message":{"role":"user","content":"go on"}})).unwrap();
        // Neither a command, a hook's feedback, a tool's result, the
        // harness's own answer nor a subagent's work is the user or the
        // agent at work.
        for nothing in [
            json!({"type":"user","message":{"content":"<command-name>/goal</command-name>"}}),
            json!({"type":"user","isMeta":true,"message":{"content":"Stop hook feedback:"}}),
            json!({"type":"user","message":{"content":[{"type":"tool_result","content":"ok"}]}}),
            json!({"type":"assistant","message":{"model":"<synthetic>","content":[]}}),
            json!({"type":"assistant","isSidechain":true,"message":{"model":"m","content":[]}}),
        ] {
            assert_eq!(entry(&nothing), None, "{nothing}");
        }
        let entries = [
            set,
            not_met("one"),
            work.clone(),
            not_met("two"),
            work.clone(),
            wrote,
            not_met("three"),
            work,
            not_met("four"),
        ];
        let held = held(&entries).unwrap();
        assert_eq!(
            (held.checks, held.tries, held.check.as_deref()),
            (4, 1, Some("four"))
        );
    }

    #[test]
    fn a_check_and_an_end_follow_the_agent_s_last_message_before_them() {
        let said = |record: Value| entry(&status(record)).unwrap();
        let work = |id: &str| {
            entry(&json!({"type":"assistant","message":{"id":id,"model":"m","content":[]}}))
                .unwrap()
        };
        let entries = [
            said(json!({"type":"goal_status","met":false,"sentinel":true,"condition":"ship"})),
            work("msg_1"),
            said(json!({"type":"goal_status","met":false,"condition":"ship","reason":"no"})),
            work("msg_2"),
            work("msg_3"),
            said(json!({"type":"goal_status","met":true,"condition":"ship","reason":"done"})),
        ];
        let held = held(&entries).unwrap();
        assert_eq!(held.check_after.as_deref(), Some("msg_1"));
        assert_eq!(held.ended_after.as_deref(), Some("msg_3"));
    }

    #[test]
    fn a_setting_is_known_by_the_message_that_carried_its_command() {
        let set = |objective: &str| {
            entry(&status(
                json!({"type":"goal_status","met":false,"sentinel":true,"condition":objective}),
            ))
            .unwrap()
        };
        // As Claude Code writes it: the setting's record, then the command
        // under the id of the message that carried it.
        let command = |args: &str, uuid: &str| {
            let text = format!(
                "<command-name>/goal</command-name>\n            <command-message>goal</command-message>\n            <command-args>{args}</command-args>"
            );
            entry(&json!({"type":"user","uuid":uuid,"message":{"role":"user","content":text}}))
                .unwrap()
        };
        assert_eq!(command("ship", "m1"), Entry::Command("m1".into()));
        let first = held(&[set("ship"), command("ship", "m1")]).unwrap();
        assert_eq!(first.by.as_deref(), Some("m1"));
        let second = held(&[
            set("ship"),
            command("ship", "m1"),
            set("lint"),
            command("lint", "t1"),
            command("clear", "m2"),
        ])
        .unwrap();
        assert_eq!(
            (second.objective.as_str(), second.by.as_deref()),
            ("lint", Some("t1"))
        );
        // A command after anything else is not the setting's.
        let wrote =
            entry(&json!({"type":"user","message":{"role":"user","content":"go on"}})).unwrap();
        let unknown = held(&[set("ship"), wrote, command("clear", "m3")]).unwrap();
        assert_eq!(unknown.by, None);
    }

    #[test]
    fn the_records_are_read_as_the_transcript_grows() {
        let home = crate::scratch::Scratch::new("claude-goals-records");
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let folder = home
            .join("projects")
            .join(crate::claude_records::mangle(&project));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("s1.jsonl");
        let line = |value: Value| format!("{value}\n");
        let mut written =
            line(json!({"type":"user","message":{"role":"user","content":"goal_status in words"}}));
        written.push_str(&line(status(
            json!({"type":"goal_status","met":false,"sentinel":true,"condition":"ship"}),
        )));
        std::fs::write(&file, &written).unwrap();
        let mut records = Records::new(home.to_path_buf(), project, "s1");
        let read: Vec<GoalSaid> = records
            .since()
            .unwrap()
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Said(said, _) => Some(said),
                _ => None,
            })
            .collect();
        assert_eq!(
            read,
            [GoalSaid::Set {
                objective: "ship".into()
            }]
        );
        assert!(records.since().unwrap().is_empty());
        // A line not yet whole waits for its end.
        let met = line(status(
            json!({"type":"goal_status","met":true,"condition":"ship","reason":"done"}),
        ));
        let (head, tail) = met.split_at(20);
        written.push_str(head);
        std::fs::write(&file, &written).unwrap();
        assert!(records.since().unwrap().is_empty());
        written.push_str(tail);
        std::fs::write(&file, &written).unwrap();
        assert!(matches!(
            records.since().unwrap().as_slice(),
            [Entry::Said(GoalSaid::Met { .. }, _)]
        ));
    }
}
