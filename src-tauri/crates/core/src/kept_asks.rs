//! The questions and permission requests in-Chord sessions wait on, kept
//! on disk by conversation so that they outlive the harness's process.
//!
//! A harness's process ends with the core that runs it, so a quit, an
//! update or a crash ends the turn that waits on the user, and the call
//! that asked is never answered. Each request is written here as it is
//! asked and removed once it is answered, or withdrawn by the harness
//! while the core goes on. A request withdrawn because the core is ending,
//! and one open when the core stops without a word, stays. When the
//! conversation is resumed, the session puts what stays back as asked
//! before the restart; see the integrated module.
//!
//! A harness numbers its requests afresh in each process, so a request put
//! back goes by an id of its own, its old one under [`RESTORED`] and
//! numbered where that is taken, in the file as well as in the session: a
//! new request under the old id is another request, kept beside it.
//!
//! What is kept for a conversation goes with it to another machine that
//! continues it through the account: [`carried`] gives it for the session
//! record, and [`take_in`] keeps it on the machine that claims the home.
//!
//! Kept in `asks.json` under Chord's home, readable by the user alone,
//! written whole through a file beside it and renamed into place. Writes
//! within one process are taken one at a time. An entry older than
//! [`KEEP_FOR_MS`] is dropped at the next write. Unknown fields at the top
//! level and in each entry are kept through writes, so an older or newer
//! version reads and writes the same file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::integrated::{Event, History, Offer, Question};

/// The file's name under Chord's home directory.
pub const FILE: &str = "asks.json";

/// How long a request is kept for a conversation that is not resumed.
pub const KEEP_FOR_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// What the id of a request put back after a restart begins with.
pub const RESTORED: &str = "restored:";

/// What the ids a harness's process gives its requests begin with: new for
/// each process, so that a request a later process numbers the same as an
/// earlier one's still goes by an id of its own, in the window as here.
pub fn process_mark() -> String {
    let mut mark = uuid::Uuid::new_v4().simple().to_string();
    mark.truncate(8);
    mark
}

/// The id a request goes by once it is put back after a restart: its own
/// under [`RESTORED`], numbered where another kept for the conversation,
/// `taken`, goes by that already.
fn restored_id(request: &str, taken: &[String]) -> String {
    let mut restored = format!("{RESTORED}{request}");
    let mut n = 2;
    while taken.contains(&restored) {
        restored = format!("{RESTORED}{n}:{request}");
        n += 1;
    }
    restored
}

/// One write at a time within the process.
static WRITING: Mutex<()> = Mutex::new(());

/// The file under `home`.
pub fn path(home: &Path) -> PathBuf {
    crate::home::dir(home).join(FILE)
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    /// The requests each conversation waits on, in the order asked.
    #[serde(default)]
    asks: BTreeMap<String, Vec<Entry>>,
    /// The conversations this machine saw go on on another machine, with
    /// when it saw that, in milliseconds: their requests are answered
    /// there alone.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    went: BTreeMap<String, u64>,
    /// Requests held locally for Undo, unavailable to the running agent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    away: BTreeMap<String, Vec<Entry>>,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    /// The request as it went out to the window.
    asked: Value,
    /// When it was asked, in milliseconds.
    #[serde(default)]
    at: u64,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

/// A request as it is read back: the fields of the event that asked it.
#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Asked {
    PermissionAsked {
        request: String,
        #[serde(default)]
        call: Option<String>,
        #[serde(default)]
        parent: Option<String>,
        tool: String,
        #[serde(default)]
        requested: Option<String>,
        #[serde(default)]
        input: Value,
        #[serde(default)]
        truncated: bool,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        reads_only: bool,
        #[serde(default)]
        choices: Vec<Offer>,
    },
    QuestionAsked {
        request: String,
        #[serde(default)]
        call: Option<String>,
        #[serde(default)]
        parent: Option<String>,
        questions: Vec<Question>,
    },
}

impl Asked {
    /// The request as asked before the restart.
    fn into_event(self) -> Event {
        match self {
            Asked::PermissionAsked {
                request,
                call,
                parent,
                tool,
                requested,
                input,
                truncated,
                description,
                path,
                reads_only,
                choices,
            } => Event::PermissionAsked {
                review: None,
                request,
                call,
                parent,
                tool,
                requested,
                input,
                truncated,
                description,
                path,
                reads_only,
                choices,
                page: None,
                before_restart: true,
                mark: None,
            },
            Asked::QuestionAsked {
                request,
                call,
                parent,
                questions,
            } => Event::QuestionAsked {
                request,
                call,
                parent,
                questions,
                before_restart: true,
                mark: None,
            },
        }
    }
}

/// The request an asking event goes by.
fn request_of(asked: &Value) -> Option<&str> {
    asked.get("request").and_then(Value::as_str)
}

fn read(file: &Path) -> Kept {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Reads the file, changes it with `change`, and writes it back where
/// anything changed. Entries past their time go on every write.
fn edit(file: &Path, change: impl FnOnce(&mut Kept) -> bool) -> Result<(), String> {
    let _one = WRITING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut kept = read(file);
    let changed = change(&mut kept);
    if !changed {
        return Ok(());
    }
    let oldest = crate::integrated::now_millis().saturating_sub(KEEP_FOR_MS);
    for entries in kept.asks.values_mut() {
        entries.retain(|entry| entry.at >= oldest);
    }
    kept.asks.retain(|_, entries| !entries.is_empty());
    kept.went.retain(|_, at| *at >= oldest);
    kept.away.retain(|key, _| kept.went.contains_key(key));
    let text = serde_json::to_string_pretty(&kept).map_err(|e| e.to_string())?;
    write_own(file, &text)
}

/// Writes `text` into `file` readable by the user alone, through a file
/// beside it that is renamed into place.
pub(crate) fn write_own(file: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let parent = file
        .parent()
        .ok_or_else(|| format!("{} has no folder", file.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    let beside = file.with_added_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options.open(&beside).and_then(|mut out| {
        out.write_all(text.as_bytes())?;
        // Test homes are discarded after the test.
        if cfg!(test) {
            Ok(())
        } else {
            out.sync_all()
        }
    });
    written
        .and_then(|()| std::fs::rename(&beside, file))
        .map_err(|e| {
            let _ = std::fs::remove_file(&beside);
            format!("could not write {}: {e}", file.display())
        })
}

/// Keeps `asked`, a permission request or a question as it went out, for
/// `conversation`, in place of one kept before under the same request.
/// Anything else is not kept.
pub fn keep(file: &Path, conversation: &str, asked: &Event) -> Result<(), String> {
    if !matches!(
        asked,
        Event::PermissionAsked { .. } | Event::QuestionAsked { .. }
    ) {
        return Ok(());
    }
    let asked = serde_json::to_value(asked).map_err(|e| e.to_string())?;
    let Some(request) = request_of(&asked).map(str::to_string) else {
        return Ok(());
    };
    edit(file, |kept| {
        let entries = kept.asks.entry(conversation.to_string()).or_default();
        let entry = Entry {
            asked,
            at: crate::integrated::now_millis(),
            rest: Map::new(),
        };
        match entries
            .iter_mut()
            .find(|known| request_of(&known.asked) == Some(request.as_str()))
        {
            Some(known) => known.asked = entry.asked,
            None => entries.push(entry),
        }
        true
    })
}

/// Lets go of the requests `requests` of `conversation`.
pub fn forget(file: &Path, conversation: &str, requests: &[&str]) -> Result<(), String> {
    if requests.is_empty() {
        return Ok(());
    }
    edit(file, |kept| {
        let Some(entries) = kept.asks.get_mut(conversation) else {
            return false;
        };
        let before = entries.len();
        entries.retain(|entry| {
            request_of(&entry.asked).is_none_or(|request| !requests.contains(&request))
        });
        before != entries.len()
    })
}

/// Lets go of every request `conversation` waits on.
pub fn forget_all(file: &Path, conversation: &str) -> Result<(), String> {
    edit(file, |kept| kept.asks.remove(conversation).is_some())
}

/// Whether anything is kept for `conversation`.
pub fn holds(file: &Path, conversation: &str) -> bool {
    read(file)
        .asks
        .get(conversation)
        .is_some_and(|entries| !entries.is_empty())
}

/// Lets go of every request `conversation` waits on, since it went on on
/// another machine, and keeps that it did, so that a card of it still
/// open here takes no answer.
pub fn went_elsewhere(file: &Path, conversation: &str) -> Result<(), String> {
    edit(file, |kept| {
        if let Some(asks) = kept.asks.remove(conversation) {
            kept.away.insert(conversation.to_string(), asks);
        }
        kept.went
            .insert(conversation.to_string(), crate::integrated::now_millis());
        true
    })
}

/// Undo reopens the requests on the original machine. A normal return
/// takes its own fresh set through the offer instead.
pub fn undo_departure(file: &Path, conversation: &str) -> Result<(), String> {
    edit(file, |kept| {
        if let Some(asks) = kept.away.remove(conversation) {
            kept.asks.insert(conversation.to_string(), asks);
        }
        kept.went.remove(conversation).is_some()
    })
}

/// Whether the request `request` is still kept for `conversation`.
pub fn holds_request(file: &Path, conversation: &str, request: &str) -> bool {
    read(file).asks.get(conversation).is_some_and(|entries| {
        entries
            .iter()
            .any(|entry| request_of(&entry.asked) == Some(request))
    })
}

/// Whether this machine saw `conversation` go on on another machine, and
/// has not taken it back since.
pub fn went(file: &Path, conversation: &str) -> bool {
    read(file).went.contains_key(conversation)
}

/// Lets go of the requests kept for `conversation` that its record,
/// `history`, shows it has moved on from: the user said something or a
/// turn began after it was asked. A result for the call asked about is not
/// moving on, as Claude Code and Codex each write one, declined or failed,
/// for the call they wait on when Chord ends them. A request whose call the
/// record holds is judged from that call on, one whose call it does not
/// hold from when it was asked.
pub fn settle(file: &Path, conversation: &str, history: &History) -> Result<(), String> {
    edit(file, |kept| {
        let Some(entries) = kept.asks.get_mut(conversation) else {
            return false;
        };
        let before = entries.len();
        entries.retain(|entry| !moved_on(history, entry));
        before != entries.len()
    })
}

/// Whether `history` goes on past the request `entry` keeps.
fn moved_on(history: &History, entry: &Entry) -> bool {
    let call = entry.asked.get("call").and_then(Value::as_str);
    let started = call.and_then(|call| {
        history.items.iter().position(|said| {
            matches!(&said.event, Event::ToolStarted { call: started, .. } if started == call)
        })
    });
    let since = match started {
        Some(at) => at + 1,
        None => history
            .items
            .iter()
            .position(|said| said.at > entry.at)
            .unwrap_or(history.items.len()),
    };
    history.items[since..].iter().any(|said| {
        matches!(
            said.event,
            Event::Message { .. } | Event::TurnStarted { .. }
        )
    })
}

/// Puts back the requests kept for `conversation`: each goes by its
/// restored id from then on, in the file too, and comes back, in the order
/// asked, as an event saying it was asked before the restart. One that
/// cannot be read, and a page an MCP server asked to open, whose server
/// went with the process, are left out; so is the choice that stops the
/// turn, which the restart already ended.
pub fn restore(file: &Path, conversation: &str) -> Vec<Event> {
    let mut back = Vec::new();
    let _ = edit(file, |kept| {
        let Some(entries) = kept.asks.get_mut(conversation) else {
            return false;
        };
        let mut taken: Vec<String> = entries
            .iter()
            .filter_map(|entry| request_of(&entry.asked))
            .map(str::to_string)
            .collect();
        let mut changed = false;
        for entry in entries.iter_mut() {
            let Some(request) = request_of(&entry.asked).filter(|id| !id.starts_with(RESTORED))
            else {
                continue;
            };
            let restored = restored_id(request, &taken);
            taken.push(restored.clone());
            entry.asked["request"] = Value::String(restored);
            changed = true;
        }
        back = entries.clone();
        changed
    });
    as_asked(back)
}

/// Kept entries as the events that asked them, said to be from before the
/// restart.
fn as_asked(entries: Vec<Entry>) -> Vec<Event> {
    entries
        .into_iter()
        .filter(|entry| entry.asked.get("page").is_none_or(Value::is_null))
        .filter_map(|entry| serde_json::from_value::<Asked>(entry.asked).ok())
        .map(Asked::into_event)
        .map(|mut event| {
            if let Event::PermissionAsked { choices, .. } = &mut event {
                choices.retain(|offer| offer.choice != crate::integrated::Choice::Cancel);
            }
            event
        })
        .collect()
}

/// The most bytes the requests carried for a conversation take, written
/// out. The newest that fit are carried.
pub const CARRY_MOST: usize = 32 * 1024;

/// The requests kept for `conversation` as they ride with its carry to
/// another machine: each entry as the file holds it, in the order asked,
/// the oldest left out where they would come to more than [`CARRY_MOST`].
pub fn carried(file: &Path, conversation: &str) -> Vec<Value> {
    let entries: Vec<Value> = read(file)
        .asks
        .remove(conversation)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|entry| serde_json::to_value(entry).ok())
        .collect();
    let mut size = 0;
    let mut kept = 0;
    for entry in entries.iter().rev() {
        size += entry.to_string().len();
        if size > CARRY_MOST {
            break;
        }
        kept += 1;
    }
    entries[entries.len() - kept..].to_vec()
}

/// Takes in `carried`, the requests another machine kept for
/// `conversation` as [`carried`] gives them, in place of any kept here
/// for it, and takes the conversation back where it went from here. An entry that does not read as a permission request or a
/// question is left out. They are put back on resume as a request kept
/// here is.
pub fn take_in(file: &Path, conversation: &str, carried: &[Value]) -> Result<(), String> {
    let entries: Vec<Entry> = carried
        .iter()
        .filter_map(|value| serde_json::from_value::<Entry>(value.clone()).ok())
        .filter(|entry| request_of(&entry.asked).is_some())
        .filter(|entry| serde_json::from_value::<Asked>(entry.asked.clone()).is_ok())
        .collect();
    edit(file, |kept| {
        let came_back = kept.went.remove(conversation).is_some();
        if entries.is_empty() {
            return kept.asks.remove(conversation).is_some() || came_back;
        }
        kept.asks.insert(conversation.to_string(), entries);
        true
    })
}

/// The requests kept for `conversation`, as [`restore`] gives them back,
/// leaving the file as it is.
#[cfg(test)]
pub(crate) fn kept(file: &Path, conversation: &str) -> Vec<Event> {
    as_asked(read(file).asks.remove(conversation).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrated::{Choice, QuestionOption};
    use serde_json::json;

    fn question(request: &str) -> Event {
        Event::QuestionAsked {
            request: request.into(),
            call: Some("toolu_1".into()),
            parent: None,
            questions: vec![Question {
                header: Some("Store".into()),
                question: "Which database?".into(),
                options: vec![
                    QuestionOption {
                        label: "Postgres".into(),
                        description: Some("The usual".into()),
                    },
                    QuestionOption {
                        label: "SQLite".into(),
                        description: None,
                    },
                ],
                multiple: false,
                secret: false,
                other: true,
                optional: false,
            }],
            before_restart: false,
            mark: None,
        }
    }

    fn permission(request: &str, page: Option<&str>) -> Event {
        Event::PermissionAsked {
            review: None,
            request: request.into(),
            call: Some("toolu_2".into()),
            parent: None,
            tool: "Bash".into(),
            requested: None,
            input: json!({ "command": "npm test" }),
            truncated: false,
            description: None,
            path: None,
            reads_only: false,
            choices: vec![
                Offer {
                    choice: Choice::Allow,
                    remembers: None,
                    message: false,
                },
                Offer {
                    choice: Choice::Deny,
                    remembers: None,
                    message: true,
                },
                Offer {
                    choice: Choice::Cancel,
                    remembers: None,
                    message: true,
                },
            ],
            page: page.map(str::to_string),
            before_restart: false,
            mark: None,
        }
    }

    fn scratch(label: &str) -> (crate::scratch::Scratch, PathBuf) {
        let home = crate::scratch::Scratch::new(label);
        let file = path(home.path());
        (home, file)
    }

    #[test]
    fn a_kept_question_reads_back_as_asked_before_the_restart() {
        let (_home, file) = scratch("kept-question");
        keep(&file, "c1", &question("q1")).unwrap();
        let back = kept(&file, "c1");
        let Event::QuestionAsked {
            request,
            questions,
            before_restart,
            mark: None,
            call,
            ..
        } = &back[0]
        else {
            panic!("{back:?}")
        };
        assert_eq!(request, "q1");
        assert_eq!(call.as_deref(), Some("toolu_1"));
        assert!(before_restart);
        assert_eq!(
            questions[0].options[0].description.as_deref(),
            Some("The usual")
        );
        assert!(kept(&file, "other").is_empty());
    }

    #[test]
    fn a_kept_permission_drops_the_choice_that_stops_the_turn_and_a_page_is_not_kept() {
        let (_home, file) = scratch("kept-permission");
        keep(&file, "c1", &permission("p1", None)).unwrap();
        keep(&file, "c1", &permission("p2", Some("https://example.com"))).unwrap();
        let back = kept(&file, "c1");
        assert_eq!(back.len(), 1);
        let Event::PermissionAsked { choices, input, .. } = &back[0] else {
            panic!("{back:?}")
        };
        assert_eq!(input, &json!({ "command": "npm test" }));
        let offered: Vec<Choice> = choices.iter().map(|offer| offer.choice).collect();
        assert_eq!(offered, [Choice::Allow, Choice::Deny]);
    }

    #[test]
    fn forgetting_lets_go_of_one_request_or_all_and_keeps_the_rest() {
        let (_home, file) = scratch("kept-forget");
        keep(&file, "c1", &question("q1")).unwrap();
        keep(&file, "c1", &permission("p1", None)).unwrap();
        keep(&file, "c2", &question("q2")).unwrap();
        forget(&file, "c1", &["q1"]).unwrap();
        assert_eq!(kept(&file, "c1").len(), 1);
        forget_all(&file, "c1").unwrap();
        assert!(kept(&file, "c1").is_empty());
        assert_eq!(kept(&file, "c2").len(), 1);
    }

    #[test]
    fn unknown_fields_stay_and_old_entries_go_at_the_next_write() {
        let (_home, file) = scratch("kept-unknown");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let old = serde_json::to_value(question("old")).unwrap();
        std::fs::write(
            &file,
            json!({
                "later": 1,
                "asks": { "c0": [{ "asked": old, "at": 1, "more": true }] }
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(kept(&file, "c0").len(), 1);
        keep(&file, "c1", &question("q1")).unwrap();
        let text: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(text["later"], 1);
        assert!(text["asks"].get("c0").is_none());
        assert_eq!(kept(&file, "c1").len(), 1);
    }

    #[test]
    fn a_restored_request_goes_by_an_id_of_its_own_beside_a_new_one_under_the_old_id() {
        let (_home, file) = scratch("kept-restored-id");
        keep(&file, "c1", &permission("p1", None)).unwrap();
        let back = restore(&file, "c1");
        assert_eq!(asked_by_all(&back), ["restored:p1"]);
        // The next run asks under the same id for another call.
        keep(&file, "c1", &question("p1")).unwrap();
        assert_eq!(
            asked_by_all(&kept(&file, "c1")),
            ["restored:p1", "p1"],
            "the new request is kept beside the restored one"
        );
        // Put back again after another restart, each keeps an id of its own.
        assert_eq!(
            asked_by_all(&restore(&file, "c1")),
            ["restored:p1", "restored:2:p1"]
        );
        forget(&file, "c1", &["restored:2:p1"]).unwrap();
        assert_eq!(asked_by_all(&kept(&file, "c1")), ["restored:p1"]);
        forget(&file, "c1", &["restored:p1"]).unwrap();
        assert!(kept(&file, "c1").is_empty());
    }

    fn asked_by_all(events: &[Event]) -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match event {
                Event::PermissionAsked { request, .. } | Event::QuestionAsked { request, .. } => {
                    Some(request.clone())
                }
                _ => None,
            })
            .collect()
    }

    fn said(at: u64, event: Event) -> crate::integrated::Said {
        crate::integrated::Said {
            at,
            model: None,
            event,
        }
    }

    fn started(call: &str) -> Event {
        Event::ToolStarted {
            call: call.into(),
            parent: None,
            name: "Bash".into(),
            kind: crate::integrated::ToolKind::Command,
        }
    }

    fn history(items: Vec<crate::integrated::Said>) -> History {
        History { items, cut: false }
    }

    #[test]
    fn a_request_is_let_go_where_the_record_went_on_past_it() {
        let (_home, file) = scratch("kept-settle");
        // Asked about toolu_2, which the record ends at.
        keep(&file, "ends", &permission("p1", None)).unwrap();
        settle(&file, "ends", &history(vec![said(1, started("toolu_2"))])).unwrap();
        assert_eq!(kept(&file, "ends").len(), 1);

        // The call has a result, as the harness writes for it when it is
        // ended while asking: the conversation still waits there.
        keep(&file, "finished", &permission("p1", None)).unwrap();
        let finished = Event::ToolFinished {
            call: "toolu_2".into(),
            parent: None,
            output: "Tool permission request failed: stream closed".into(),
            error: true,
            truncated: false,
            changes: vec![],
        };
        settle(
            &file,
            "finished",
            &history(vec![said(1, started("toolu_2")), said(2, finished)]),
        )
        .unwrap();
        assert_eq!(kept(&file, "finished").len(), 1);

        // A turn began after it.
        keep(&file, "turned", &permission("p1", None)).unwrap();
        settle(
            &file,
            "turned",
            &history(vec![
                said(1, started("toolu_2")),
                said(2, Event::TurnStarted { messages: vec![] }),
            ]),
        )
        .unwrap();
        assert!(kept(&file, "turned").is_empty());

        // A record without the call: judged from when it was asked.
        keep(&file, "older", &question("q1")).unwrap();
        settle(
            &file,
            "older",
            &history(vec![said(1, Event::TurnStarted { messages: vec![] })]),
        )
        .unwrap();
        assert_eq!(kept(&file, "older").len(), 1, "a turn before it stays");
        let later = crate::integrated::now_millis() + 60_000;
        settle(
            &file,
            "older",
            &history(vec![said(later, Event::TurnStarted { messages: vec![] })]),
        )
        .unwrap();
        assert!(kept(&file, "older").is_empty(), "a turn after it lets go");
        assert!(!holds(&file, "older"));
    }

    #[test]
    fn carried_requests_are_taken_in_elsewhere_in_place_of_any_there() {
        let (_there, from) = scratch("kept-carried-from");
        let (_here, to) = scratch("kept-carried-to");
        keep(&from, "c1", &question("q1")).unwrap();
        keep(&from, "c1", &permission("p1", None)).unwrap();
        keep(&to, "c1", &question("stale")).unwrap();
        let mut carried = carried(&from, "c1");
        carried.push(json!({ "asked": { "type": "message", "request": "x" }, "at": 1 }));
        carried.push(json!("not an entry"));
        take_in(&to, "c1", &carried).unwrap();
        assert_eq!(asked_by_all(&kept(&to, "c1")), ["q1", "p1"]);
        // None carried leaves none.
        take_in(&to, "c1", &[]).unwrap();
        assert!(!holds(&to, "c1"));
    }

    #[test]
    fn undo_restores_only_the_requests_of_the_last_departure() {
        let (_home, file) = scratch("kept-undo");
        keep(&file, "c1", &question("q1")).unwrap();
        went_elsewhere(&file, "c1").unwrap();
        went_elsewhere(&file, "c1").unwrap();
        assert!(!holds(&file, "c1"));
        undo_departure(&file, "c1").unwrap();
        assert!(holds_request(&file, "c1", "q1"));
        went_elsewhere(&file, "c1").unwrap();
        take_in(&file, "c1", &[]).unwrap();
        undo_departure(&file, "c1").unwrap();
        assert!(!holds(&file, "c1"));
    }

    #[test]
    fn a_conversation_that_went_elsewhere_is_marked_until_it_comes_back() {
        let (_home, file) = scratch("kept-went");
        keep(&file, "c1", &question("q1")).unwrap();
        went_elsewhere(&file, "c1").unwrap();
        assert!(!holds(&file, "c1"));
        assert!(went(&file, "c1"));
        assert!(!went(&file, "c2"));
        // One asked here after the move is kept, and answered here.
        keep(&file, "c1", &question("q2")).unwrap();
        assert!(holds_request(&file, "c1", "q2"));
        // Continued here again, it is this machine's once more.
        take_in(&file, "c1", &[]).unwrap();
        assert!(!went(&file, "c1"));
    }

    #[test]
    fn only_the_newest_requests_that_fit_are_carried() {
        let (_home, file) = scratch("kept-carried-most");
        let mut big = question("q1");
        if let Event::QuestionAsked { questions, .. } = &mut big {
            questions[0].question = "x".repeat(CARRY_MOST);
        }
        keep(&file, "c1", &big).unwrap();
        keep(&file, "c1", &question("q2")).unwrap();
        let carried = carried(&file, "c1");
        assert_eq!(carried.len(), 1);
        assert_eq!(carried[0]["asked"]["request"], "q2");
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_the_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let (_home, file) = scratch("kept-own");
        keep(&file, "c1", &question("q1")).unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
