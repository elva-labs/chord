//! What limits a session as its row moves from one conversation to another:
//! reading only, and the permission mode. The session keeps the narrower of
//! what is known for each of the two, so moving on never lets it do more.
//! The window moves its rows by the same rule.
use crate::adapter::Description;
use crate::conversation_policy::{Policy, Selection, MODES};
use crate::session_store::SessionData;

/// Where a mode that asks before anything changes stands.
const ASKS: u8 = 1;

/// The mode a conversation is kept to go no further than, where the one it
/// ran in is not known.
fn most(data: &SessionData, id: &str) -> Option<String> {
    let most = &data.extra.get("desktop")?["limits"][id]["most"];
    most.as_str().map(str::to_owned)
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

/// What a conversation is kept with, by the window's record of it and by
/// what the core keeps of its own runs.
fn kept<'a>(data: &'a SessionData, id: &str) -> (Option<bool>, Option<&'a str>) {
    let limits = data.extra.get("desktop").map(|it| &it["limits"][id]);
    let window = limits.and_then(|it| it["readsOnly"].as_bool());
    let core = data.reads_only.get(id).copied();
    let reads = match (window, core) {
        (Some(one), Some(other)) => Some(one || other),
        (one, other) => one.or(other),
    };
    (reads, limits.and_then(|it| it["mode"].as_str()))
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
    let (reads, mode) = kept(data, row.id);
    Limits {
        reads_only: row.reads_only.or(reads.filter(|on| *on)),
        most: most(data, row.id),
        ..start_in(row.harness, row.mode.or(mode).map(str::to_owned))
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
    let (was_reading, was_in) = kept(data, from.id);
    let (own, own_mode) = kept(data, to);
    let before = from.reads_only.or(was_reading);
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
            .any(|id| id != from.id && !passed.contains(id) && kept(data, id).0 == Some(true));
    }
    let (was_most, own_most) = (most(data, from.id), most(data, to));
    let mode = from.mode.or(was_in).or(was_most.as_deref());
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
            (row, Some(own)) => within(onto, row, &own),
            (row, None) => row,
        }
    });
    Limits {
        reads_only: if limited { Some(true) } else { from.reads_only },
        most,
        ..start_in(onto, next)
    }
}
