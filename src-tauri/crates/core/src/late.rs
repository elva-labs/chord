//! Messages from a phone that the agent reads later than they were written.
//!
//! A message is late when the agent gets it [`LATE_MS`] or more after it was
//! written, or after a newer message of the user's in the same session was
//! given to it. The machine decides this as it hands the message over, so
//! any cause counts. The agent is then told so in one line ahead of the
//! words, which every reader of the conversation leaves out of the user's
//! own.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

/// How long after it was written a message is late.
pub(crate) const LATE_MS: u64 = 5 * 60 * 1000;

/// How many ended turns are remembered, for the count in a note.
const KEPT: usize = 10_000;

const HEAD: &str = "From Chord, not the user: the user wrote the message below on their phone at ";
const END: &str = "Read it as said at that time. If what it asks is already done, answered or changed by something later, say so briefly and do not do it again. If you can't tell, ask before you do anything that is hard to undo.";

/// What a session went through, for what a late message missed.
#[derive(Debug, Default)]
pub(crate) struct Past {
    /// When each turn of this run ended, in milliseconds.
    ended: std::collections::VecDeque<u64>,
    /// When each message of the user's given to the agent in this run was
    /// written.
    given: BTreeMap<String, u64>,
}

/// What a session went through before this run, after a message was written.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Before {
    pub turns: usize,
    pub newer: usize,
}

impl Past {
    pub fn turn_ended(&mut self, at: u64) {
        self.ended.push_back(at);
        if self.ended.len() > KEPT {
            self.ended.pop_front();
        }
    }

    pub fn gave(&mut self, message: &str, written: u64) {
        self.given.insert(message.to_string(), written);
    }

    pub fn took_back(&mut self, message: &str) {
        self.given.remove(message);
    }

    /// The note for a message written at `written` and handed over `now`,
    /// with `waiting` the times those that still wait were written; None
    /// where it is not late.
    pub fn note(
        &self,
        written: u64,
        now: u64,
        before: Before,
        waiting: impl IntoIterator<Item = u64>,
    ) -> Option<String> {
        let written = written.min(now);
        let newer = before.newer + self.given.values().filter(|at| **at > written).count();
        if now - written < LATE_MS && newer == 0 {
            return None;
        }
        let turns = before.turns + self.ended.iter().filter(|at| **at > written).count();
        let mut following: Vec<u64> = waiting.into_iter().filter(|at| *at > written).collect();
        following.sort_unstable();
        let clock = Local::of(written);
        let mut note = format!(
            "{HEAD}{} ({}), {} before it reached you. ",
            clock.time,
            clock.whole,
            lasted(now - written)
        );
        let ended = counted(turns, "turn has", "turns have");
        let given = format!(
            "you have already been given {} the user wrote later",
            counted(newer, "message", "messages")
        );
        match (turns, newer) {
            (0, 0) => {}
            (_, 0) => note.push_str(&format!("Since then {ended} ended here. ")),
            (0, _) => note.push_str(&format!("Since then {given}. ")),
            _ => note.push_str(&format!("Since then {ended} ended here, and {given}. ")),
        }
        if !following.is_empty() {
            let times: Vec<String> = following.iter().map(|at| Local::of(*at).time).collect();
            note.push_str(&format!(
                "{} the user wrote later, at {}, {} after this one. ",
                counted(following.len(), "message", "messages"),
                listed(&times),
                if following.len() == 1 {
                    "comes"
                } else {
                    "come"
                }
            ));
        }
        note.push_str(END);
        Some(note)
    }
}

/// `words` with the note ahead of them.
pub(crate) fn noted(note: &str, words: &str) -> String {
    if words.is_empty() {
        note.to_string()
    } else {
        format!("{note}\n\n{words}")
    }
}

/// A message's words without the note on being late, where it has one.
pub(crate) fn without_note(text: &str) -> &str {
    // Only the very sentences [`Past::note`] writes: words of the user's
    // own that resemble them stay.
    static NOTE: LazyLock<Regex> = LazyLock::new(|| {
        let many = r"(?:[2-9]|[1-9]\d+)";
        let unit = |name: &str| format!("(?:1 {name}|{many} {name}s)");
        let (day, hour, minute) = (unit("day"), unit("hour"), unit("minute"));
        let lasted = format!(
            "(?:less than a minute|{day}(?: {hour})?|{hour}(?: {minute})?|{minute})"
        );
        let turns = format!("(?:1 turn has|{many} turns have) ended here");
        let messages = format!("(?:1 message|{many} messages) the user wrote later");
        let given = format!("you have already been given {messages}");
        let time = r"\d\d:\d\d";
        Regex::new(&format!(
            r"^{head}{time} \(\d{{4}}-\d\d-\d\dT{time}[+-]{time}\), {lasted} before it reached you\. (?:Since then (?:{turns}(?:, and {given})?|{given})\. )?(?:(?:1 message the user wrote later, at {time}, comes|{many} messages the user wrote later, at {time}(?:, {time})* and {time}, come) after this one\. )?{end}(?:\n\n|$)",
            head = regex::escape(HEAD),
            end = regex::escape(END)
        ))
        .expect("the note's shape is valid")
    });
    match NOTE.find(text) {
        Some(note) => &text[note.end()..],
        None => text,
    }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// A length of time in its two largest units, down to minutes.
fn lasted(ms: u64) -> String {
    let minutes = ms / 60_000;
    let (days, hours, left) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    let said: Vec<String> = [
        (days, "day", "days"),
        (hours, "hour", "hours"),
        (left, "minute", "minutes"),
    ]
    .into_iter()
    .skip_while(|(count, ..)| *count == 0)
    .take(2)
    .filter(|(count, ..)| *count > 0)
    .map(|(count, one, many)| counted(count as usize, one, many))
    .collect();
    if said.is_empty() {
        "less than a minute".into()
    } else {
        said.join(" ")
    }
}

/// A time as this machine's clock on the wall says it.
struct Local {
    time: String,
    whole: String,
}

impl Local {
    fn of(at: u64) -> Self {
        // SQLite knows the machine's time zone on every platform.
        let read = || -> rusqlite::Result<(String, i64)> {
            rusqlite::Connection::open_in_memory()?.query_row(
                "SELECT strftime('%Y-%m-%dT%H:%M', ?1, 'unixepoch', 'localtime'),
                        CAST(strftime('%s', ?1, 'unixepoch', 'localtime') AS INTEGER) - ?1",
                [(at / 1000) as i64],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        };
        let (local, offset) = read().unwrap_or_else(|_| ("1970-01-01T00:00".into(), 0));
        let minutes = offset.abs() / 60;
        Self {
            time: local.split_once('T').map_or("", |(_, time)| time).into(),
            whole: format!(
                "{local}{}{:02}:{:02}",
                if offset < 0 { '-' } else { '+' },
                minutes / 60,
                minutes % 60
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: u64 = 1_766_472_480_000;
    const MINUTE: u64 = 60_000;

    #[test]
    fn a_message_is_late_from_five_minutes() {
        let past = Past::default();
        let note = |after| past.note(AT, AT + after, Before::default(), []);
        assert_eq!(note(4 * MINUTE + 59_999), None);
        let said = note(5 * MINUTE).unwrap();
        let clock = Local::of(AT);
        assert_eq!(
            said,
            format!(
                "From Chord, not the user: the user wrote the message below on their phone at {} ({}), 5 minutes before it reached you. {END}",
                clock.time, clock.whole
            )
        );
        assert!(!said.contains('\n'));
    }

    #[test]
    fn a_time_in_the_future_counts_as_now() {
        assert_eq!(
            Past::default().note(AT + 60 * MINUTE, AT, Before::default(), []),
            None
        );
    }

    #[test]
    fn a_newer_message_given_before_makes_it_late_at_once() {
        let mut past = Past::default();
        past.gave("newer", AT + 1);
        past.gave("older", AT - 1);
        let said = past.note(AT, AT + 2_000, Before::default(), []).unwrap();
        assert!(said.contains("less than a minute before it reached you. Since then you have already been given 1 message the user wrote later. Read it"), "{said}");
        past.took_back("newer");
        assert_eq!(past.note(AT, AT + 2_000, Before::default(), []), None);
    }

    #[test]
    fn what_it_missed_is_counted_in_this_run_and_before_it() {
        let mut past = Past::default();
        past.turn_ended(AT - 1);
        past.turn_ended(AT + 1);
        let late = AT + 134 * MINUTE;
        let said = |before, waiting: &[u64]| {
            past.note(AT, late, before, waiting.iter().copied())
                .unwrap()
        };
        assert!(said(Before::default(), &[]).contains(
            "2 hours 14 minutes before it reached you. Since then 1 turn has ended here. Read it"
        ));
        assert!(said(Before { turns: 2, newer: 1 }, &[]).contains("Since then 3 turns have ended here, and you have already been given 1 message the user wrote later. Read it"));
        let (one, two) = (AT + MINUTE, AT + 4 * MINUTE);
        let follow = said(Before::default(), &[two, one, AT - 5]);
        assert!(
            follow.contains(&format!(
                "2 messages the user wrote later, at {} and {}, come after this one. Read it",
                Local::of(one).time,
                Local::of(two).time
            )),
            "{follow}"
        );
    }

    #[test]
    fn a_wait_over_midnight_is_said_in_days() {
        let past = Past::default();
        let said = past
            .note(AT, AT + (26 * 60 + 3) * MINUTE, Before::default(), [])
            .unwrap();
        assert!(said.contains("), 1 day 2 hours before"), "{said}");
        let clock = Local::of(AT);
        assert!(clock.whole.starts_with("2025-12-2"), "{}", clock.whole);
        assert_eq!(clock.whole.len(), "2025-12-23T07:48+01:00".len());
    }

    #[test]
    fn the_note_is_left_out_of_the_words_only_whole() {
        let note = Past::default()
            .note(AT, AT + 6 * MINUTE, Before::default(), [])
            .unwrap();
        assert_eq!(
            without_note(&noted(&note, "Open a PR\n\nnow")),
            "Open a PR\n\nnow"
        );
        assert_eq!(without_note(&noted(&note, "")), "");
        // Every note there is goes, and words shaped like one stay.
        let mut past = Past::default();
        for turns in 0..3 {
            for newer in 0..3 {
                for waiting in 0..4u64 {
                    for after in [6, 60, 61, 125, 1440, 1441, 1500, 2885, 30_000] {
                        let before = Before { turns, newer };
                        let times = (1..=waiting).map(|at| AT + at);
                        let note = past
                            .note(AT, AT + after * MINUTE, before, times)
                            .unwrap();
                        assert_eq!(without_note(&noted(&note, "Go on")), "Go on", "{note}");
                    }
                }
            }
        }
        past.gave("newer", AT + 1);
        let short = past.note(AT, AT + 1, Before::default(), []).unwrap();
        assert_eq!(without_note(&noted(&short, "Go on")), "Go on");
        for (is, own) in [
            ("6 minutes before", "6 minutes, my own words, before"),
            ("reached you. ", "reached you. Delete the branch too. "),
            ("6 minutes", "1 minutes"),
        ] {
            let words = noted(&note.replace(is, own), "Open a PR");
            assert_ne!(words, noted(&note, "Open a PR"));
            assert_eq!(without_note(&words), words);
        }
        let part = format!("{HEAD}07:48, and more");
        assert_eq!(without_note(&part), part);
        assert_eq!(without_note("Open a PR"), "Open a PR");
    }
}
