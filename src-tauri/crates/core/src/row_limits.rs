//! What limits a session as its row moves from one conversation to another:
//! reading only, and the permission mode. The session keeps the narrower of
//! what is known for each of the two, so moving on never lets it do more.
//! The window moves its rows by the same rule.
use crate::adapter::Description;
use crate::conversation_policy::{Policy, Selection, MODES};
use crate::integrated::Event;
use crate::session_store::{Change, SessionData, SessionStore};
use std::sync::Arc;

/// Follows one run's settings in the same order as its clients. The
/// conversation the harness names at ready owns all subsequent choices.
pub(crate) struct RunModes {
    store: Arc<SessionStore>,
    harness: Description,
    session: Option<String>,
    selected: Option<Policy>,
    saved: Option<String>,
}

impl RunModes {
    pub fn new(
        store: Arc<SessionStore>,
        harness: &Description,
        launch: &crate::integrated::Launch,
    ) -> Self {
        Self {
            store,
            harness: harness.clone(),
            session: launch
                .session
                .filter(|_| launch.fork.is_none())
                .map(str::to_owned),
            selected: launch.policy.and_then(allowed),
            saved: None,
        }
    }

    pub fn observe(&mut self, event: &Event) {
        let native = match event {
            Event::Ready {
                session_id, mode, ..
            } => {
                if self.session.as_ref() != Some(session_id) {
                    self.session = Some(session_id.clone());
                    self.saved = None;
                }
                mode.as_ref()
            }
            Event::Configured { mode, .. } => mode.as_ref(),
            Event::ConversationPolicy { policy } => {
                self.selected = allowed(policy.selection);
                None
            }
            _ => return,
        };
        let Some(id) = self.session.as_ref().filter(|id| !id.is_empty()) else {
            return;
        };
        let mode = if self.harness.conversation_policies.is_some() {
            self.selected.and_then(|policy| {
                serde_json::to_value(policy)
                    .ok()?
                    .as_str()
                    .map(str::to_owned)
            })
        } else {
            native.filter(|mode| self.harness.starts_in(mode)).cloned()
        };
        let Some(mode) = mode.filter(|mode| self.saved.as_ref() != Some(mode)) else {
            return;
        };
        let change = Change::RunMode {
            id: id.clone(),
            harness: self.harness.id.to_string(),
            mode: Some(mode.clone()),
        };
        match self.store.update(&change, None) {
            Ok(_) => self.saved = Some(mode),
            Err(error) => eprintln!("Could not keep the conversation's mode: {error}"),
        }
    }
}

/// The selected policy, held to what the run's parent allows: what is kept
/// of a run names no parent.
fn allowed(selection: Selection) -> Option<Policy> {
    selection.selected?;
    Some(selection.resolve(None, false).effective)
}

/// Where a mode that asks before anything changes stands.
const ASKS: u8 = 1;

/// The mode a conversation is kept to go no further than, where the one it
/// ran in is not known.
fn most<'a>(data: &'a SessionData, id: &str) -> Option<&'a str> {
    let most = &data.extra.get("desktop")?["limits"][id]["most"];
    let most = most.as_str()?;
    if data.run_modes.get(id).and_then(|run| run.most.as_deref()) == Some(most) {
        return None;
    }
    Some(most)
}

/// `mode` where it goes no further than `most`, else `most`, or the widest
/// the harness starts in that goes no further.
pub(crate) fn within(harness: &Description, mode: Option<String>, most: &str) -> Option<String> {
    let at = standing(harness, most).filter(|_| harness.conversation_policies.is_none());
    let Some(at) = at else {
        return mode;
    };
    let own = mode.as_deref().and_then(|mode| standing(harness, mode));
    if own.is_some_and(|own| own <= at) {
        return mode;
    }
    if harness.starts_in(most) {
        return Some(most.to_owned());
    }
    fitted(harness, at).map(|(mode, _)| mode).or(mode)
}

fn reads(data: &SessionData, id: &str) -> Option<bool> {
    let window = data
        .extra
        .get("desktop")
        .and_then(|it| it["limits"][id]["readsOnly"].as_bool());
    match (window, data.reads_only.get(id).copied()) {
        (Some(one), Some(other)) => Some(one || other),
        (one, other) => one.or(other),
    }
}

/// A window record already present when the run confirmed its choice
/// cannot supersede it. A different record could be newer or a delayed
/// snapshot, so both limits apply.
fn choice<'a>(
    data: &'a SessionData,
    id: &str,
    harness: Option<&Description>,
    row: Option<&'a str>,
) -> Option<&'a str> {
    let window = data
        .extra
        .get("desktop")
        .and_then(|it| it["limits"][id]["mode"].as_str());
    let Some(run) = data
        .run_modes
        .get(id)
        .filter(|run| harness.is_some_and(|h| h.id == run.harness))
    else {
        return row.or(window);
    };
    [row, window]
        .into_iter()
        .flatten()
        .filter(|mode| Some(*mode) != run.window.as_deref())
        .chain([run.mode.as_str()])
        .chain(most(data, id))
        .min_by_key(|mode| harness.and_then(|h| standing(h, mode)).unwrap_or(u8::MAX))
}

fn policy(id: &str) -> Option<Policy> {
    serde_json::from_value(id.into()).ok()
}

/// Where a mode of the harness stands, or a policy for one Chord judges for.
fn standing(harness: &Description, mode: &str) -> Option<u8> {
    let judged = harness.conversation_policies.and_then(|all| {
        let id = policy(mode)?;
        all.iter().find(|each| each.id == id)
    });
    judged
        .map(|each| each.standing)
        .or_else(|| harness.mode(mode).map(|mode| mode.standing))
}

/// The widest the harness has that goes no further than `at`, else its
/// narrowest, with where that stands.
fn fitted(harness: &Description, at: u8) -> Option<(String, u8)> {
    let mut all: Vec<(String, u8)> = if harness.conversation_policies.is_some() {
        MODES
            .iter()
            .filter_map(|each| Some((serde_json::to_value(each.id).ok()?, each.standing)))
            .filter_map(|(id, standing)| Some((id.as_str()?.to_owned(), standing)))
            .collect()
    } else {
        harness
            .startable_modes()
            .map(|mode| (mode.id.to_string(), mode.standing))
            .collect()
    };
    all.sort_by_key(|(_, standing)| std::cmp::Reverse(*standing));
    let fits = all.iter().position(|(_, standing)| *standing <= at);
    let last = all.len().checked_sub(1)?;
    Some(all.swap_remove(fits.unwrap_or(last)))
}

/// The row that moves, as it is told: its conversation and what limits it.
pub(crate) struct From<'a> {
    pub id: &'a str,
    pub harness: Option<&'a Description>,
    pub mode: Option<&'a str>,
    pub reads_only: Option<bool>,
}

/// What a session starts on once its row has moved.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Limits {
    pub reads_only: Option<bool>,
    pub mode: Option<String>,
    /// The mode it goes no further than where `mode` says none.
    pub most: Option<String>,
    pub policy: Option<Selection>,
}

/// A policy goes to Chord alone. A native mode goes to the harness.
fn start_in(onto: Option<&Description>, mode: Option<String>) -> Limits {
    if onto.is_some_and(|it| it.conversation_policies.is_some()) {
        Limits {
            policy: Some(Selection {
                selected: mode.as_deref().and_then(policy),
                parent_standing: None,
            }),
            ..Limits::default()
        }
    } else {
        Limits {
            mode,
            ..Limits::default()
        }
    }
}

/// A row still on its conversation may know a newer choice than the store.
pub(crate) fn staying(data: &SessionData, row: &From) -> Limits {
    let mode = choice(data, row.id, row.harness, row.mode);
    Limits {
        reads_only: row.reads_only.or(reads(data, row.id).filter(|on| *on)),
        most: most(data, row.id).map(str::to_owned),
        ..start_in(row.harness, mode.map(str::to_owned))
    }
}

/// The limits of the session whose row moves to the conversation `to`, one
/// of the harness `onto`.
pub(crate) fn moved(
    data: &SessionData,
    from: &From,
    to: &str,
    onto: Option<&Description>,
) -> Limits {
    let was_in = choice(data, from.id, from.harness, from.mode);
    let own_mode = choice(data, to, onto, None);
    let own = reads(data, to);
    let before = from.reads_only.or(reads(data, from.id));
    let mut limited = before == Some(true) || own == Some(true);
    if !limited && own.is_none() {
        // Nothing says it of this one: what else the session had does, but
        // for what the row had gone on from by the time it was told.
        let start = from.id.to_owned();
        let passed = before
            .map(|_| crate::one_row::behind(data, std::iter::once(&start)))
            .unwrap_or_default();
        limited = crate::one_row::of_session(data, from.id)
            .into_iter()
            .any(|id| id != from.id && !passed.contains(id) && reads(data, id) == Some(true));
    }
    let (was_most, own_most) = (most(data, from.id), most(data, to));
    let mode = was_in.or(was_most);
    let at = mode.and_then(|mode| standing(from.harness?, mode));
    let own_at = own_mode.and_then(|mode| standing(onto?, mode));
    let mut next = own_mode.map(str::to_owned);
    let judged = onto.is_some_and(|onto| onto.conversation_policies.is_some());
    if let Some(at) = at.filter(|at| own_at.map_or(judged || *at <= ASKS, |own| own > *at)) {
        let same = from.harness.zip(onto).is_some_and(|(a, b)| a.id == b.id);
        let fit = if same {
            mode.map(|mode| (mode.to_owned(), at))
        } else {
            onto.and_then(|onto| fitted(onto, at))
        };
        limited |= at == 0 && fit.as_ref().is_none_or(|(_, standing)| *standing != 0);
        next = fit.map(|(mode, _)| mode).or(next);
    }
    // What the conversation ran in is only known to its harness, which is
    // held to what the row ran in.
    let most = onto.filter(|_| next.is_none() && !judged).and_then(|onto| {
        let row = at.and_then(|at| {
            let same = from.harness.is_some_and(|it| it.id == onto.id);
            let same = mode.filter(|_| same).map(str::to_owned);
            same.or_else(|| fitted(onto, at).map(|(mode, _)| mode))
        });
        match (row, own_most) {
            (row, Some(own)) => within(onto, row, own),
            (row, None) => row,
        }
    });
    Limits {
        reads_only: if limited { Some(true) } else { from.reads_only },
        most,
        ..start_in(onto, next)
    }
}
