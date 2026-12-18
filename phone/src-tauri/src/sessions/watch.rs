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
//! The page is told to read it again as well where the machine could not
//! send what came while its connection was down, and where the session
//! went on another run, or ended, without the phone starting it: the
//! session's row names its run.
//!
//! While the phone starts the session again, the events of runs it does not
//! know yet are kept a while, since the new run may speak before the answer
//! that names it comes. Once it is named its events are told in order.

use std::collections::VecDeque;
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

/// How many events of runs not known yet are kept while the phone starts
/// the session again.
pub const EARLY_MOST: usize = 2000;

/// Why the page reads the conversation again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Again {
    /// What came while the connection was down was not sent.
    Missed,
    /// The session runs another run, or none.
    Run,
}

/// What the page is told.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub n: u64,
    /// The session followed.
    pub token: String,
    /// One of its events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<Value>,
    /// Read the conversation again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<Again>,
}

/// Hands the page an item.
pub type EmitItem = Arc<dyn Fn(&Item) + Send + Sync>;

/// The conversation followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub machine: String,
    pub token: String,
    /// The run whose events are told, none while it runs none.
    pub run: Option<String>,
}

#[derive(Default)]
struct State {
    followed: Option<Followed>,
    /// The phone is starting the followed session again.
    resuming: bool,
    /// Events of runs not known, kept while it does.
    early: Vec<Value>,
    /// The run the phone started, until a row names it: a row from before
    /// the machine heard of it still names none.
    started: Option<String>,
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

    /// Follows `token` of `machine`, whose run is `run`. Answers the
    /// number of the last item, after which its items come.
    pub fn follow(&self, machine: &str, token: &str, run: Option<String>) -> u64 {
        let mut state = self.state();
        state.followed = Some(Followed {
            machine: machine.to_string(),
            token: token.to_string(),
            run,
        });
        state.resuming = false;
        state.early.clear();
        state.started = None;
        state.kept.clear();
        state.bytes = 0;
        state.last
    }

    /// Follows nothing.
    pub fn unfollow(&self) {
        let mut state = self.state();
        state.followed = None;
        state.resuming = false;
        state.early.clear();
        state.started = None;
        state.kept.clear();
        state.bytes = 0;
    }

    pub fn followed(&self) -> Option<Followed> {
        self.state().followed.clone()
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
        let mut told = Vec::new();
        {
            let mut state = self.state();
            let Some(followed) = state.followed.clone() else {
                return;
            };
            if followed.machine != device {
                return;
            }
            match said {
                Said::Event(event) => {
                    let id = event["id"].as_str();
                    if id.is_some() && id == followed.run.as_deref() {
                        told.push(state.push(&followed.token, Some(event), None));
                    } else if state.resuming && state.early.len() < EARLY_MOST {
                        state.early.push(event);
                    }
                }
                Said::Resumed(true) => {}
                Said::Resumed(false) => {
                    told.push(state.push(&followed.token, None, Some(Again::Missed)))
                }
                Said::Rows(rows) => {
                    if state.resuming {
                        return;
                    }
                    let Some(row) = rows.iter().find(|row| row.token == followed.token) else {
                        return;
                    };
                    if state.started.is_some() {
                        if row.run.is_none() {
                            return;
                        }
                        state.started = None;
                    }
                    if row.run != followed.run {
                        if let Some(followed) = state.followed.as_mut() {
                            followed.run = row.run.clone();
                        }
                        told.push(state.push(&followed.token, None, Some(Again::Run)));
                    }
                }
            }
        }
        self.tell(&told);
    }

    /// The phone starts the followed session again: the events of runs
    /// not known are kept until it says which run it started. False where
    /// it starts it already.
    pub fn resuming(&self, machine: &str, token: &str) -> bool {
        let mut state = self.state();
        let follows = state
            .followed
            .as_ref()
            .is_some_and(|followed| followed.machine == machine && followed.token == token);
        if !follows || state.resuming {
            return false;
        }
        state.resuming = true;
        state.early.clear();
        true
    }

    /// The start of the followed session ended: with `run` where it
    /// started, whose events kept meanwhile are told now in order.
    pub fn resumed(&self, run: Option<&str>) {
        let mut told = Vec::new();
        {
            let mut state = self.state();
            state.resuming = false;
            let early = std::mem::take(&mut state.early);
            let Some(run) = run else {
                return;
            };
            let Some(followed) = state.followed.as_mut() else {
                return;
            };
            followed.run = Some(run.to_string());
            let token = followed.token.clone();
            state.started = Some(run.to_string());
            for event in early {
                if event["id"].as_str() == Some(run) {
                    told.push(state.push(&token, Some(event), None));
                }
            }
        }
        self.tell(&told);
    }

    /// The row of the followed session as `rows` hold it.
    pub fn row_of<'a>(&self, rows: &'a [HeldRow]) -> Option<&'a HeldRow> {
        let token = self.followed()?.token;
        rows.iter().find(|row| row.token == token)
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
    fn push(&mut self, token: &str, event: Option<Value>, again: Option<Again>) -> Item {
        self.last += 1;
        let size = event.as_ref().map_or(16, |event| event.to_string().len());
        let item = Item {
            n: self.last,
            token: token.to_string(),
            event,
            again,
        };
        self.kept.push_back((item.clone(), size));
        self.bytes += size;
        while self.kept.len() > KEPT_ITEMS || (self.bytes > KEPT_BYTES && self.kept.len() > 1) {
            if let Some((_, size)) = self.kept.pop_front() {
                self.bytes -= size;
            }
        }
        item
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
        watch.unfollow();
        watch.heard("studio", event("int-2", "b"));
        assert!(watch.since(second).unwrap().is_empty());
    }

    #[test]
    fn a_connection_that_could_not_pick_up_where_it_was_has_the_page_read_again() {
        let watch = Watch::default();
        let from = watch.follow("studio", "t-1", Some("int-1".into()));
        watch.heard("studio", Said::Resumed(true));
        assert!(watch.since(from).unwrap().is_empty());
        watch.heard("studio", Said::Resumed(false));
        assert_eq!(texts(&watch.since(from).unwrap()), ["Missed"]);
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
        watch.heard("studio", Said::Rows(vec![row("t-1", Some("int-3"))]));
        assert!(watch.since(from).unwrap().is_empty());
        watch.resumed(Some("int-3"));
        watch.heard("studio", Said::Rows(vec![row("t-1", None)]));
        watch.heard("studio", event("int-3", "said"));
        watch.heard("studio", Said::Rows(vec![row("t-1", Some("int-3"))]));
        assert_eq!(texts(&watch.since(from).unwrap()), ["ready", "said"]);
        assert!(watch.resuming("studio", "t-1"), "free to start again");
        watch.resumed(None);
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
