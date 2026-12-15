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

use crate::integrated::{Event, Offer, Question};

/// The file's name under Chord's home directory.
pub const FILE: &str = "asks.json";

/// How long a request is kept for a conversation that is not resumed.
pub const KEEP_FOR_MS: u64 = 30 * 24 * 60 * 60 * 1000;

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
    let text = serde_json::to_string_pretty(&kept).map_err(|e| e.to_string())?;
    write_own(file, &text)
}

/// Writes `text` into `file` readable by the user alone, through a file
/// beside it that is renamed into place.
fn write_own(file: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let parent = file
        .parent()
        .ok_or_else(|| format!("{} has no folder", file.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    let beside = parent.join(format!("{FILE}.{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options.open(&beside).and_then(|mut out| {
        out.write_all(text.as_bytes())?;
        out.sync_all()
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

/// The requests kept for `conversation`, in the order asked, each as an
/// event saying it was asked before the restart. One that cannot be read,
/// and a page an MCP server asked to open, whose server went with the
/// process, are left out; so is the choice that stops the turn, which the
/// restart already ended.
pub fn kept(file: &Path, conversation: &str) -> Vec<Event> {
    read(file)
        .asks
        .remove(conversation)
        .unwrap_or_default()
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
        }
    }

    fn permission(request: &str, page: Option<&str>) -> Event {
        Event::PermissionAsked {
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
