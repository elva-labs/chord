//! A session's token names its row. The conversations of one token in one
//! project are joined into one line where a link between them is missing or
//! names the wrong one, oldest first, so the row leads to each of them.
//! What is joined is worked out as it is asked for and never stored. The
//! window works out the same, and both read the cases in
//! `tests/fixtures/one-row.json`.
use crate::session_store::{Continuation, SessionData};
use std::collections::{BTreeMap, BTreeSet, HashMap};

struct Group<'a> {
    ids: Vec<&'a str>,
    data: &'a SessionData,
    /// When each last had a turn, where that is known.
    time: &'a dyn Fn(&str) -> Option<u64>,
    /// Where each stands among those the project took up, oldest first.
    place: HashMap<&'a str, usize>,
    /// The conversation the others are to lead up to, where one is asked for.
    last: Option<&'a str>,
}

#[derive(Default)]
struct Joined<'a> {
    /// What a conversation goes on from in place of what its link says.
    from: BTreeMap<&'a str, &'a str>,
    /// The one the row has now, where any of them is.
    current: Option<&'a str>,
}

fn link<'a>(data: &'a SessionData, id: &str) -> Option<&'a Continuation> {
    data.continuations.get(id).filter(|link| link.readable())
}

fn earlier<'a>(data: &'a SessionData, id: &str) -> impl Iterator<Item = &'a str> {
    link(data, id)
        .into_iter()
        .flat_map(|link| link.from.iter().chain(link.back.iter()))
        .map(String::as_str)
}

/// Adds `id` and all it leads back to.
fn reach<'a>(data: &'a SessionData, id: &'a str, into: &mut BTreeSet<&'a str>) {
    let mut pending = vec![id];
    while let Some(at) = pending.pop() {
        if into.insert(at) {
            pending.extend(earlier(data, at));
        }
    }
}

/// The conversations of the row `id` belongs to, none where it is alone in
/// it or its token cannot be trusted.
fn group<'a>(
    data: &'a SessionData,
    id: &str,
    time: &'a dyn Fn(&str) -> Option<u64>,
) -> Option<Group<'a>> {
    let kept = data.tokens.get(id)?;
    of_token(data, &kept.token, &kept.project, time)
        .filter(|group| group.ids.len() > 1 && group.ids.contains(&id))
}

fn of_token<'a>(
    data: &'a SessionData,
    token: &str,
    project: &str,
    time: &'a dyn Fn(&str) -> Option<u64>,
) -> Option<Group<'a>> {
    let ids: Vec<_> = data
        .tokens
        .iter()
        .filter(|(id, kept)| {
            kept.token == token && kept.project == project && !data.quarantined.contains(*id)
        })
        .map(|(id, _)| id.as_str())
        .collect();
    let place = data
        .mine
        .get(project)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(at, id)| (id.as_str(), at))
        .collect();
    (!ids.is_empty()).then_some(Group {
        ids,
        data,
        time,
        place,
        last: None,
    })
}

fn join<'a>(group: &Group<'a>) -> Joined<'a> {
    let data = group.data;
    let mut behind = BTreeSet::new();
    for id in &group.ids {
        for at in earlier(data, id) {
            reach(data, at, &mut behind);
        }
    }
    let (mut left, mut empty) = (BTreeSet::new(), BTreeSet::new());
    for &id in &group.ids {
        let Some(entry) = link(data, id).filter(|l| l.from.is_none() && l.back.is_none()) else {
            continue;
        };
        match entry.took.as_deref() {
            None => {
                empty.insert(id);
            }
            Some(took) => {
                // One resumed whole again took the row back from the one
                // it left.
                let mut again = BTreeSet::new();
                reach(data, took, &mut again);
                if !again.contains(id) {
                    left.insert(took);
                }
            }
        }
    }
    // A going back that was undone holds nothing the one it went back to
    // does not.
    for &id in &group.ids {
        if let Some(took) = link(data, id).and_then(|l| l.took.as_deref()) {
            if empty.contains(took) && behind.insert(took) {
                left.remove(took);
            }
        }
    }
    // A fork, and a conversation the row says it left without going on from
    // it, stand apart with all that went on from them.
    let mut heads: Vec<_> = group
        .ids
        .iter()
        .copied()
        .filter(|id| !behind.contains(id) && !data.detached(id))
        .filter(|id| {
            let mut own = BTreeSet::new();
            reach(data, id, &mut own);
            !own.iter()
                .any(|at| left.contains(at) || data.forks.contains_key(*at))
        })
        .collect();
    let timed = heads.iter().all(|id| (group.time)(id).is_some());
    heads.sort_by_key(|id| {
        (
            Some(*id) == group.last,
            timed.then(|| (group.time)(id)).flatten(),
            group.place.get(id).copied(),
            *id,
        )
    });
    let mut joined = Joined {
        from: BTreeMap::new(),
        current: heads.last().copied(),
    };
    let mut before = BTreeSet::new();
    for (at, &head) in heads.iter().enumerate() {
        if at > 0 {
            // The oldest of this one's own line that the line so far does
            // not hold.
            let mut first = head;
            let mut line = BTreeSet::from([first]);
            while let Some(next) = link(data, first).and_then(|l| l.from.as_deref()) {
                if before.contains(next) || !line.insert(next) {
                    break;
                }
                first = next;
            }
            joined.from.insert(first, heads[at - 1]);
        }
        reach(data, head, &mut before);
    }
    joined
}

/// The conversations whose messages the row at `head` shows, newest first.
pub(crate) fn chain(data: &SessionData, head: &str) -> Vec<String> {
    let unknown = |_: &str| None;
    let joined = group(data, head, &unknown)
        .map(|mut group| {
            group.last = group.ids.iter().copied().find(|id| *id == head);
            join(&group).from
        })
        .unwrap_or_default();
    let mut chain: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut next = Some(head);
    while let Some(id) = next {
        if !seen.insert(id) {
            break;
        }
        chain.push(id.to_owned());
        next = joined
            .get(id)
            .copied()
            .or_else(|| link(data, id)?.from.as_deref())
            .filter(|id| !data.quarantined.contains(*id));
    }
    chain
}

/// The conversation the row of `token` in `project` has now, among those
/// `listed`: the newest listed one its line leads to.
pub(crate) fn current(
    data: &SessionData,
    token: &str,
    project: &str,
    listed: &dyn Fn(&str) -> bool,
    time: &dyn Fn(&str) -> Option<u64>,
) -> Option<String> {
    let group = of_token(data, token, project, time)?;
    let joined = join(&group);
    let mut next = joined.current;
    let mut seen = BTreeSet::new();
    while let Some(id) = next.filter(|id| seen.insert(*id)) {
        if listed(id) {
            return Some(id.to_owned());
        }
        next = joined
            .from
            .get(id)
            .copied()
            .or_else(|| link(data, id)?.from.as_deref());
    }
    group
        .ids
        .iter()
        .filter(|id| listed(id))
        .max_by_key(|id| group.place.get(**id))
        .map(|id| (*id).to_owned())
}

/// The conversations whose place in their row is in doubt, each with what
/// its link says it went on from, newest first: those with nothing after
/// them where their row has several such, and those that share the one they
/// went on from. A link that says what a row left or went back to is the
/// user's own doing and is none of them, and neither is a fork or one
/// opened by hand.
pub(crate) fn doubtful(data: &SessionData) -> Vec<(String, Option<String>)> {
    let mut rows = BTreeMap::<(&str, &str), Vec<&str>>::new();
    for (id, kept) in &data.tokens {
        if !data.quarantined.contains(id) {
            rows.entry((&kept.project, &kept.token))
                .or_default()
                .push(id);
        }
    }
    let mut found = Vec::new();
    for ids in rows.into_values().filter(|ids| ids.len() > 1) {
        let mut after = HashMap::<&str, usize>::new();
        for id in &ids {
            for at in earlier(data, id) {
                *after.entry(at).or_default() += 1;
            }
        }
        if ids.iter().filter(|id| !after.contains_key(**id)).count() < 2 {
            continue;
        }
        for id in ids {
            // A fork begins with a copy of what it was forked from, the
            // briefing too.
            if data.forks.contains_key(id) || data.detached(id) {
                continue;
            }
            match data.continuations.get(id) {
                None => found.push((id, None)),
                Some(link) if link.plain() => {
                    let from = link.from.as_deref().unwrap_or_default();
                    if after[from] > 1 || !after.contains_key(id) {
                        found.push((id, Some(from)));
                    }
                }
                Some(_) => {}
            }
        }
    }
    let place: HashMap<&str, usize> = data
        .mine
        .values()
        .flat_map(|ids| ids.iter().enumerate().map(|(at, id)| (id.as_str(), at)))
        .collect();
    found.sort_by_key(|(id, _)| std::cmp::Reverse(place.get(id).copied()));
    found
        .into_iter()
        .map(|(id, from)| (id.to_owned(), from.map(str::to_owned)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn the_cases_the_window_reads_too() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../../tests/fixtures/one-row.json")).unwrap();
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let each = |ids: &Value, value: Value| -> serde_json::Map<String, Value> {
                let ids = ids.as_array().unwrap().iter();
                ids.map(|id| (id.as_str().unwrap().into(), value.clone()))
                    .collect()
            };
            let data: SessionData = serde_json::from_value(json!({
                "mine": {"/p": case["mine"]},
                "tokens": each(&case["ids"], json!({"token":"t","project":"/p"})),
                "continuations": case["links"],
                "forks": each(&case["forks"], json!({"from":"elsewhere","at":1})),
                "desktop": {"detached": each(&case["detached"], json!("t"))},
            }))
            .unwrap();
            let time = |id: &str| case["times"][id].as_u64();
            let group = of_token(&data, "t", "/p", &time).unwrap();
            let joined = join(&group);
            let mut behind: BTreeSet<&str> = joined.from.values().copied().collect();
            for id in &group.ids {
                behind.extend(earlier(&data, id));
                // One undone folds under the one it went back to.
                if let Some(took) = link(&data, id).and_then(|l| l.took.as_deref()) {
                    if link(&data, took).is_some_and(|l| *l == Continuation::default()) {
                        behind.insert(took);
                    }
                }
            }
            let rows: Vec<_> = group
                .ids
                .iter()
                .filter(|id| !behind.contains(**id))
                .collect();
            assert_eq!(json!(rows), case["rows"], "{name}");
            for (head, expected) in case["chain"].as_object().unwrap() {
                let mut read = chain(&data, head);
                read.reverse();
                assert_eq!(json!(read), *expected, "{name}");
            }
        }
    }

    #[test]
    fn a_conversation_without_a_transcript_gives_way_to_the_one_before_it() {
        let data: SessionData = serde_json::from_value(json!({
            "mine": {"/p": ["a", "b", "c"]},
            "tokens": {"a":{"token":"t","project":"/p"},"b":{"token":"t","project":"/p"},"c":{"token":"t","project":"/p"}},
            "continuations": {"b":{"from":"a","took":"a"}},
        }))
        .unwrap();
        let none = |_: &str| None;
        let of = |listed: &dyn Fn(&str) -> bool| current(&data, "t", "/p", listed, &none);
        assert_eq!(of(&|_| true).as_deref(), Some("c"));
        assert_eq!(of(&|id| id != "c").as_deref(), Some("b"));
        assert_eq!(of(&|id| id == "a").as_deref(), Some("a"));
        assert_eq!(of(&|_| false), None);
    }
}
