//! The conversation the page follows: one session of one machine.
//!
//! The machine's connection says every conversation event it runs; the
//! watch keeps those of the followed session's run and numbers them, `n`,
//! counting on from one follow to the next. Each goes to the page as it
//! comes while the app is open. The latest are kept, so a page that was
//! told nothing a while, as while the app was locked, asks for what came
//! after the last number it has and catches up; where they are no longer
//! kept, it is told to read the conversation again.
//!
//! The page is told to read it again as well where a connection opened
//! that did not send all that came since the last one, and where the
//! session went on another run, or ended, without the phone starting it:
//! the session's row names its run. It is told of a connection only once
//! the machine can be asked over it.
//!
//! Every call the page makes names its session. The followed one takes
//! every method. One admitted by a prior follow, restored words or the
//! phone’s list takes a message and the start it needs, with snapshot and
//! history reads to check delivery.
//! A message still goes to the session it was
//! written to once the page has left it. Any other is refused.
//!
//! While the phone starts a session again, the events of runs it does not
//! know yet are kept while the page follows it, since the new run may speak
//! before the answer that names it comes. Once it is named its events are
//! told in order, or the page is told to read again where not all of them
//! were kept.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde_json::Value;

use super::held::HeldRow;
use super::machine::Said;

/// The event the page hears the followed conversation in.
pub const CONVERSATION_CHANGED: &str = "chord-conversation";

/// How many of the latest items are kept for a page that catches up.
pub const KEPT_ITEMS: usize = 4000;

/// How many bytes of events the kept items may hold, as their JSON.
pub const KEPT_BYTES: usize = 8 << 20;

/// How many bytes of events of runs not known yet are kept, as their JSON,
/// while the phone starts the session again.
pub const EARLY_BYTES: usize = 4 << 20;

/// Why the page reads the conversation again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Again {
    /// Something that came was not told.
    Missed,
    /// Renew the journal only. Ordinary events were replayed.
    Journal,
    /// The session runs another run, or none.
    Run,
}

/// What the page is told.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub n: u64,
    /// The session followed, and the machine it is on.
    pub machine: String,
    pub token: String,
    /// One of its events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presentation: Option<Value>,
    /// Read the conversation again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<Again>,
}

/// Hands the page an item.
pub type EmitItem = Arc<dyn Fn(&Item) + Send + Sync>;

/// A session, with the run its calls go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub machine: String,
    pub token: String,
    /// Its run, none while it runs none.
    pub run: Option<String>,
}

impl Followed {
    fn is(&self, machine: &str, token: &str) -> bool {
        self.machine == machine && self.token == token
    }
}

/// A session's machine and token.
type Key = (String, String);

fn key(machine: &str, token: &str) -> Key {
    (machine.to_string(), token.to_string())
}

/// A start of a session under way, with the events of runs not known that
/// came while the page followed it.
#[derive(Default)]
struct Start {
    early: Vec<Value>,
    bytes: usize,
    /// Not every event since the start began was kept.
    missed: bool,
    /// The run a row has named meanwhile.
    named: Option<String>,
}

#[derive(Default)]
struct State {
    followed: Option<Followed>,
    /// The sessions the page has followed.
    opened: HashSet<Key>,
    /// The sessions the phone is starting again.
    starts: HashMap<Key, Start>,
    /// The runs the phone started, each until a row names its session's
    /// run: a row from before the machine heard of it still names none.
    started: HashMap<Key, String>,
    last: u64,
    kept: VecDeque<(Item, usize)>,
    bytes: usize,
}

/// The conversation the page follows, and what it was told of it lately.
#[derive(Default)]
pub struct Watch {
    state: Mutex<State>,
    emit: Mutex<Option<EmitItem>>,
}

impl Watch {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands each item to `emit` from now on.
    pub fn emit_with(&self, emit: EmitItem) {
        *self.emit.lock().unwrap_or_else(PoisonError::into_inner) = Some(emit);
    }

    /// Admits delivery checks for a session restored from sealed outgoing words.
    pub fn remember(&self, machine: &str, token: &str) {
        self.state().opened.insert(key(machine, token));
    }

    /// Follows `token` of `machine`, whose row names `run`. Answers the
    /// number of the last item, after which its items come.
    pub fn follow(&self, machine: &str, token: &str, run: Option<String>) -> u64 {
        let mut state = self.state();
        let session = key(machine, token);
        let run = run.or_else(|| state.started.get(&session).cloned());
        state.let_go();
        if let Some(start) = state.starts.get_mut(&session) {
            start.missed = true;
        }
        state.opened.insert(session);
        state.followed = Some(Followed {
            machine: machine.to_string(),
            token: token.to_string(),
            run,
        });
        state.last
    }

    /// Follows `token` of `machine` no more. Nothing where another session
    /// is followed.
    pub fn unfollow(&self, machine: &str, token: &str) {
        let mut state = self.state();
        if state
            .followed
            .as_ref()
            .is_some_and(|followed| followed.is(machine, token))
        {
            state.let_go();
        }
    }

    /// Follows nothing, and forgets every session followed before, as when
    /// the phone leaves the account.
    pub fn forget(&self) {
        let mut state = self.state();
        *state = State {
            last: state.last,
            ..State::default()
        };
    }

    pub fn followed(&self) -> Option<Followed> {
        self.state().followed.clone()
    }

    /// The session `token` of `machine` as followed, where it is.
    pub fn following(&self, machine: &str, token: &str) -> Option<Followed> {
        self.followed()
            .filter(|followed| followed.is(machine, token))
    }

    /// The session `token` of `machine`, followed or admitted for delivery,
    /// to write to. `row` is its row's run.
    pub fn writing(&self, machine: &str, token: &str, row: Option<&str>) -> Option<Followed> {
        let state = self.state();
        if let Some(followed) = &state.followed {
            if followed.is(machine, token) {
                return Some(followed.clone());
            }
        }
        let session = key(machine, token);
        state.opened.contains(&session).then(|| Followed {
            machine: machine.to_string(),
            token: token.to_string(),
            run: row
                .map(str::to_string)
                .or_else(|| state.started.get(&session).cloned()),
        })
    }

    /// The items after `n`, or none where they are no longer all kept.
    pub fn since(&self, n: u64) -> Option<Vec<Item>> {
        let state = self.state();
        if n >= state.last {
            return Some(Vec::new());
        }
        match state.kept.front() {
            Some((first, _)) if first.n <= n + 1 => Some(
                state
                    .kept
                    .iter()
                    .filter(|(item, _)| item.n > n)
                    .map(|(item, _)| item.clone())
                    .collect(),
            ),
            _ => None,
        }
    }

    /// What the machine `device` said.
    pub fn heard(&self, device: &str, said: Said) {
        let told = {
            let mut state = self.state();
            match said {
                Said::Event(event) => state.event(device, event),
                Said::Presentation(mut payload) => {
                    let token = payload["token"].as_str();
                    if state
                        .followed
                        .as_ref()
                        .is_some_and(|s| s.machine == device && Some(s.token.as_str()) == token)
                        && payload["row"].is_object()
                    {
                        state.keep(None, None, Some(payload["row"].take()))
                    } else {
                        None
                    }
                }
                Said::Rows(rows) => state.rows(device, &rows, None),
                Said::Opened {
                    resumed,
                    rows,
                    presentation_events,
                } => {
                    if !resumed {
                        state.started.retain(|(machine, _), _| machine != device);
                    }
                    // A replay covers runs, but a journal subscription ends
                    // with its connection. Refollow and read the gap.
                    state.rows(
                        device,
                        &rows,
                        if !resumed {
                            Some(Again::Missed)
                        } else {
                            presentation_events.then_some(Again::Journal)
                        },
                    )
                }
            }
        };
        self.tell(told.as_slice());
    }

    /// The phone starts the session `token` of `machine` again: the events
    /// of runs not known are kept until it says which run it started.
    /// False where it starts it already, or where the page never followed
    /// it.
    pub fn resuming(&self, machine: &str, token: &str) -> bool {
        let mut state = self.state();
        let session = key(machine, token);
        if !state.opened.contains(&session) || state.starts.contains_key(&session) {
            return false;
        }
        state.starts.insert(session, Start::default());
        true
    }

    /// The start of the session `token` of `machine` ended: with `run`
    /// where it started, whose events kept meanwhile are told now in order
    /// where the page follows it.
    pub fn resumed(&self, machine: &str, token: &str, run: Option<&str>) {
        let mut told = Vec::new();
        {
            let mut state = self.state();
            let session = key(machine, token);
            let Some(start) = state.starts.remove(&session) else {
                return;
            };
            let Some(run) = run else {
                return;
            };
            if start.named.as_deref() != Some(run) {
                state.started.insert(session, run.to_string());
            }
            let Some(followed) = state
                .followed
                .as_mut()
                .filter(|followed| followed.is(machine, token))
            else {
                return;
            };
            followed.run = Some(run.to_string());
            if start.missed {
                told.extend(state.push(None, Some(Again::Run)));
            } else {
                for event in start.early {
                    if event["id"].as_str() == Some(run) {
                        told.extend(state.push(Some(event), None));
                    }
                }
            }
        }
        self.tell(&told);
    }

    fn tell(&self, items: &[Item]) {
        if items.is_empty() {
            return;
        }
        let emit = self
            .emit
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(emit) = emit {
            for item in items {
                emit(item);
            }
        }
    }
}

impl State {
    /// Lets the followed session go, with what was kept of it. A start of
    /// it goes on.
    fn let_go(&mut self) {
        if let Some(followed) = self.followed.take() {
            if let Some(start) = self.starts.get_mut(&(followed.machine, followed.token)) {
                start.early.clear();
                start.missed = true;
            }
        }
        self.kept.clear();
        self.bytes = 0;
    }

    /// An event of `device`: told where it is of the followed run, kept
    /// where the followed session is being started.
    fn event(&mut self, device: &str, event: Value) -> Option<Item> {
        let followed = self.followed.as_ref()?;
        if followed.machine != device {
            return None;
        }
        let id = event["id"].as_str();
        if id.is_some() && id == followed.run.as_deref() {
            return self.push(Some(event), None);
        }
        let start = self.starts.get_mut(&key(device, &followed.token))?;
        if !start.missed {
            start.bytes += event.to_string().len();
            if start.bytes > EARLY_BYTES {
                start.early.clear();
                start.missed = true;
            } else {
                start.early.push(event);
            }
        }
        None
    }

    /// The rows of `device` as they stand. The page reads again where the
    /// followed session runs another run than told, and otherwise for
    /// `again`.
    fn rows(&mut self, device: &str, rows: &[HeldRow], again: Option<Again>) -> Option<Item> {
        for row in rows.iter().filter(|row| row.run.is_some()) {
            let session = key(device, &row.token);
            self.started.remove(&session);
            if let Some(start) = self.starts.get_mut(&session) {
                start.named = row.run.clone();
            }
        }
        let followed = self.followed.as_mut()?;
        if followed.machine != device {
            return None;
        }
        let session = key(device, &followed.token);
        let named = rows.iter().find(|row| row.token == followed.token);
        let moved = match named {
            Some(row) if !self.starts.contains_key(&session) => {
                let waits = row.run.is_none() && self.started.contains_key(&session);
                let moved = !waits && row.run != followed.run;
                if moved {
                    followed.run = row.run.clone();
                }
                moved
            }
            _ => false,
        };
        let again = if moved { Some(Again::Run) } else { again };
        again.and_then(|again| self.push(None, Some(again)))
    }

    /// Numbers and keeps an item of the followed session.
    fn push(&mut self, event: Option<Value>, again: Option<Again>) -> Option<Item> {
        self.keep(event, again, None)
    }

    fn keep(
        &mut self,
        event: Option<Value>,
        again: Option<Again>,
        presentation: Option<Value>,
    ) -> Option<Item> {
        let followed = self.followed.as_ref()?;
        self.last += 1;
        let size = event
            .as_ref()
            .or(presentation.as_ref())
            .map_or(16, |event| event.to_string().len());
        let item = Item {
            n: self.last,
            machine: followed.machine.clone(),
            token: followed.token.clone(),
            event,
            presentation,
            again,
        };
        self.kept.push_back((item.clone(), size));
        self.bytes += size;
        while self.kept.len() > KEPT_ITEMS || (self.bytes > KEPT_BYTES && self.kept.len() > 1) {
            if let Some((_, size)) = self.kept.pop_front() {
                self.bytes -= size;
            }
        }
        Some(item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(run: &str, text: &str) -> Said {
        Said::Event(json!({ "id": run, "type": "text", "text": text }))
    }

    fn row(token: &str, run: Option<&str>) -> HeldRow {
        serde_json::from_value(json!({ "token": token, "project": "/p", "run": run })).unwrap()
    }

    fn opened(resumed: bool, rows: Vec<HeldRow>) -> Said {
        Said::Opened {
            resumed,
            rows,
            presentation_events: false,
        }
    }

    #[test]
    fn replay_does_not_cover_a_gap_in_the_followed_journal() {
        let watch = Watch::default();
        let from = watch.follow("desk", "a", None);
        for device in ["other", "desk"] {
            watch.heard(
                device,
                Said::Opened {
                    resumed: true,
                    presentation_events: true,
                    rows: vec![row("a", None)],
                },
            );
        }
        assert_eq!(texts(&watch.since(from).unwrap()), ["Journal"]);
    }

    fn texts(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .map(|item| match (&item.event, item.again) {
                (Some(event), _) => event["text"].as_str().unwrap().to_string(),
                (None, Some(again)) => format!("{again:?}"),
                _ => unreachable!(),
            })
            .collect()
    }

    fn told(watch: &Watch) -> Arc<Mutex<Vec<Item>>> {
        let told = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&told);
        watch.emit_with(Arc::new(move |item| {
            into.lock().unwrap().push(item.clone())
        }));
        told
    }

    #[test]
    fn tells_the_followed_run_s_events_in_order_and_no_other() {
        let watch = Watch::default();
        let told = told(&watch);
        let from = watch.follow("studio", "t-1", Some("int-1".into()));
        watch.heard("studio", event("int-1", "a"));
        watch.heard("studio", event("int-2", "other run"));
        watch.heard("lab", event("int-1", "other machine"));
        watch.heard("studio", event("int-1", "b"));
        assert_eq!(texts(&told.lock().unwrap()), ["a", "b"]);
        assert_eq!(texts(&watch.since(from).unwrap()), ["a", "b"]);
        assert_eq!(texts(&watch.since(from + 1).unwrap()), ["b"]);
        assert!(watch.since(from + 2).unwrap().is_empty());
    }

    #[test]
    fn a_page_that_asks_from_before_what_is_kept_reads_again() {
        let watch = Watch::default();
        let from = watch.follow("studio", "t-1", Some("int-1".into()));
        for n in 0..KEPT_ITEMS + 5 {
            watch.heard("studio", event("int-1", &n.to_string()));
        }
        assert_eq!(watch.since(from), None);
        assert_eq!(watch.since(from + 5).unwrap().len(), KEPT_ITEMS);
    }

    #[test]
    fn a_following_anew_counts_on_and_keeps_nothing_of_the_last() {
        let watch = Watch::default();
        let first = watch.follow("studio", "t-1", Some("int-1".into()));
        watch.heard("studio", event("int-1", "a"));
        let second = watch.follow("studio", "t-2", Some("int-2".into()));
        assert_eq!(second, first + 1);
        assert!(watch.since(second).unwrap().is_empty());
        watch.unfollow("studio", "t-1");
        assert!(watch.followed().is_some(), "another session is followed");
        watch.unfollow("studio", "t-2");
        watch.heard("studio", event("int-2", "b"));
        assert!(watch.since(second).unwrap().is_empty());
    }

    #[test]
    fn a_connection_that_could_not_pick_up_where_it_was_has_the_page_read_again() {
        let watch = Watch::default();
        let from = watch.follow("studio", "t-1", Some("int-1".into()));
        let rows = vec![row("t-1", Some("int-1"))];
        watch.heard("studio", opened(true, rows.clone()));
        watch.heard("lab", opened(false, vec![]));
        assert!(watch.since(from).unwrap().is_empty());
        watch.heard("studio", opened(false, rows));
        assert_eq!(texts(&watch.since(from).unwrap()), ["Missed"]);
        watch.heard("studio", opened(false, vec![row("t-1", Some("int-2"))]));
        assert_eq!(
            texts(&watch.since(from).unwrap()),
            ["Missed", "Run"],
            "one item says to read again, also where the run changed"
        );
    }

    #[test]
    fn a_row_that_runs_another_run_or_none_has_the_page_read_again() {
        let watch = Watch::default();
        let from = watch.follow("studio", "t-1", Some("int-1".into()));
        watch.heard("studio", Said::Rows(vec![row("t-1", Some("int-1"))]));
        assert!(watch.since(from).unwrap().is_empty());
        watch.heard("studio", Said::Rows(vec![row("t-1", Some("int-9"))]));
        watch.heard("studio", event("int-9", "new run"));
        watch.heard("studio", Said::Rows(vec![row("t-1", None)]));
        assert_eq!(
            texts(&watch.since(from).unwrap()),
            ["Run", "new run", "Run"]
        );
        assert_eq!(watch.followed().unwrap().run, None);
    }

    #[test]
    fn the_events_of_a_run_started_again_before_it_was_named_are_told_once_it_is() {
        let watch = Watch::default();
        let from = watch.follow("studio", "t-1", None);
        assert!(watch.resuming("studio", "t-1"));
        assert!(!watch.resuming("studio", "t-1"), "one start at a time");
        watch.heard("studio", event("int-3", "ready"));
        watch.heard("studio", event("int-4", "someone else's"));
        assert!(watch.since(from).unwrap().is_empty());
        watch.resumed("studio", "t-1", Some("int-3"));
        watch.heard("studio", Said::Rows(vec![row("t-1", None)]));
        watch.heard("studio", event("int-3", "said"));
        watch.heard("studio", Said::Rows(vec![row("t-1", Some("int-3"))]));
        assert_eq!(texts(&watch.since(from).unwrap()), ["ready", "said"]);
        assert!(watch.resuming("studio", "t-1"), "free to start again");
        watch.resumed("studio", "t-1", None);
    }

    #[test]
    fn a_run_its_row_named_during_the_start_ends_when_its_row_says_so() {
        let watch = Watch::default();
        let from = watch.follow("studio", "t-1", None);
        watch.resuming("studio", "t-1");
        watch.heard("studio", Said::Rows(vec![row("t-1", Some("int-3"))]));
        watch.resumed("studio", "t-1", Some("int-3"));
        assert!(watch.since(from).unwrap().is_empty());
        watch.heard("studio", Said::Rows(vec![row("t-1", None)]));
        assert_eq!(texts(&watch.since(from).unwrap()), ["Run"]);
    }

    #[test]
    fn a_start_that_ends_after_another_session_is_followed_leaves_that_one_alone() {
        let watch = Watch::default();
        watch.follow("studio", "t-1", None);
        assert!(watch.resuming("studio", "t-1"));
        let from = watch.follow("lab", "t-2", Some("int-3".into()));
        watch.heard("studio", event("int-3", "the other machine's"));
        watch.resumed("studio", "t-1", Some("int-3"));
        assert_eq!(
            watch.followed(),
            Some(Followed {
                machine: "lab".into(),
                token: "t-2".into(),
                run: Some("int-3".into()),
            })
        );
        assert!(watch.since(from).unwrap().is_empty());
        let written = watch.writing("studio", "t-1", None).unwrap();
        assert_eq!(written.run.as_deref(), Some("int-3"));
        assert_eq!(watch.writing("lab", "t-1", None), None, "never followed");
    }

    #[test]
    fn background_delivery_preserves_visible_events_and_answer_capability() {
        let watch = Watch::default();
        watch.follow("studio", "t-1", None);
        assert!(watch.resuming("studio", "t-1"));
        let from = watch.follow("lab", "t-2", Some("int-3".into()));
        watch.heard("studio", event("int-3", "the other machine's"));
        watch.resumed("studio", "t-1", Some("int-3"));
        assert_eq!(
            watch.followed(),
            Some(Followed {
                machine: "lab".into(),
                token: "t-2".into(),
                run: Some("int-3".into()),
            })
        );
        watch.heard("lab", event("int-3", "still visible"));
        assert_eq!(texts(&watch.since(from).unwrap()), ["still visible"]);
        assert_eq!(watch.followed().unwrap().run.as_deref(), Some("int-3"));
        let answer = crate::conversation::shape(
            "integrated_answer",
            &serde_json::json!({"run":"int-3", "request":"ask-1", "choice":"yes"}),
            &watch.followed().unwrap(),
            None,
        )
        .unwrap();
        assert_eq!(answer["id"], "int-3");
        assert_eq!(answer["request"], "ask-1");
        let written = watch.writing("studio", "t-1", None).unwrap();
        assert_eq!(written.run.as_deref(), Some("int-3"));
        assert_eq!(watch.writing("lab", "t-1", None), None, "never followed");
    }

    #[test]
    fn a_session_followed_again_during_its_start_is_read_again_once_it_ends() {
        let watch = Watch::default();
        watch.follow("studio", "t-1", None);
        watch.resuming("studio", "t-1");
        watch.heard("studio", event("int-3", "ready"));
        watch.unfollow("studio", "t-1");
        let from = watch.follow("studio", "t-1", None);
        assert!(!watch.resuming("studio", "t-1"), "one start at a time");
        watch.resumed("studio", "t-1", Some("int-3"));
        watch.heard("studio", event("int-3", "said"));
        assert_eq!(texts(&watch.since(from).unwrap()), ["Run", "said"]);
    }

    #[test]
    fn the_events_kept_during_a_start_are_bounded_by_their_size() {
        let watch = Watch::default();
        let from = watch.follow("studio", "t-1", None);
        watch.resuming("studio", "t-1");
        let long = "x".repeat(EARLY_BYTES / 2);
        for _ in 0..3 {
            watch.heard("studio", event("int-3", &long));
        }
        assert!(watch.state().starts.values().all(|s| s.early.is_empty()));
        watch.resumed("studio", "t-1", Some("int-3"));
        assert_eq!(
            texts(&watch.since(from).unwrap()),
            ["Run"],
            "the page reads what was not kept"
        );
    }

    #[test]
    fn only_the_followed_session_is_started_again() {
        let watch = Watch::default();
        assert!(!watch.resuming("studio", "t-1"));
        watch.follow("studio", "t-1", None);
        assert!(!watch.resuming("studio", "t-2"));
        assert!(!watch.resuming("lab", "t-1"));
    }
}
