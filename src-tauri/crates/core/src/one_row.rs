//! A session's token names its row. The conversations of one token in one
//! project are joined into one line where a link between them is missing or
//! names the wrong one, oldest first, so the row leads to each of them.
//! What is joined is worked out as it is asked for and never stored. The
//! window works out the same, and both read the cases in
//! `tests/fixtures/one-row.json`.
use crate::session_store::{Continuation, SessionData};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// When a conversation had its last turn and its first, in one unit, each
/// where it is known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct Turns {
    pub last: Option<u64>,
    pub began: Option<u64>,
}

impl Turns {
    /// Of a record at `path`, in seconds since the epoch, with the `last`
    /// turn found in it. One that holds none was last used as it was
    /// written.
    pub(crate) fn read(path: &std::path::Path, last: Option<u64>) -> Option<Self> {
        let written = || {
            let at = std::fs::metadata(path).ok()?.modified().ok()?;
            Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
        };
        let head = crate::transcripts::read_head(path)?;
        Some(Turns {
            last: Some(last.or_else(written)?),
            began: crate::transcripts::first_at(&head),
        })
    }
}

pub(crate) type Times<'a> = dyn Fn(&str) -> Turns + 'a;

struct Group<'a> {
    ids: Vec<&'a str>,
    data: &'a SessionData,
    times: &'a Times<'a>,
    /// Where each stands among those the project took up, oldest first.
    place: HashMap<&'a str, usize>,
    /// The one whose row is asked for and whether that row was opened by
    /// hand, whatever mark is kept of it.
    asked: Option<(&'a str, bool)>,
}

/// The conversations of a row that nothing went on from, oldest first: the
/// last is the one the row has now.
#[derive(Default)]
struct Line<'a> {
    heads: Vec<&'a str>,
    /// Whether their order is by their last turns, all of them known.
    timed: bool,
}

#[derive(Default)]
struct Joined<'a> {
    /// What a conversation goes on from in place of what its link says.
    from: BTreeMap<&'a str, &'a str>,
    /// Those of the session's own row, and of the one opened by hand.
    own: Line<'a>,
    by_hand: Line<'a>,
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

/// All that `ids` went on from, by the links alone.
pub(crate) fn behind<'a>(
    data: &'a SessionData,
    ids: impl Iterator<Item = &'a String>,
) -> BTreeSet<&'a str> {
    let mut behind = BTreeSet::new();
    for id in ids {
        for at in earlier(data, id) {
            reach(data, at, &mut behind);
        }
    }
    behind
}

fn group<'a>(
    data: &'a SessionData,
    token: &str,
    project: &str,
    times: &'a Times<'a>,
) -> Option<Group<'a>> {
    let ids = of_token(data, token, project);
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
        times,
        place,
        asked: None,
    })
}

/// The conversations of one token in one project whose token can be trusted.
fn of_token<'a>(data: &'a SessionData, token: &str, project: &str) -> Vec<&'a str> {
    data.tokens
        .iter()
        .filter(|(id, kept)| {
            kept.token == token && kept.project == project && !data.quarantined.contains(*id)
        })
        .map(|(id, _)| id.as_str())
        .collect()
}

/// The conversations that share the row or rows of `id`, itself among them.
pub(crate) fn of_session<'a>(data: &'a SessionData, id: &str) -> Vec<&'a str> {
    data.tokens
        .get(id)
        .map(|kept| of_token(data, &kept.token, &kept.project))
        .filter(|ids| ids.contains(&id))
        .unwrap_or_default()
}

/// The conversations that belong to the row opened by hand. A mark alone
/// does not say so: an end without warning can leave one on a conversation
/// the session had already gone on from. Such a one had no turn after the
/// session's next conversation began, and goes with that.
fn marked<'a>(group: &Group<'a>) -> BTreeSet<&'a str> {
    let asked = |id: &str| group.asked.filter(|(asked, _)| *asked == id);
    let by_hand = |id: &str| asked(id).map_or_else(|| group.data.detached(id), |(_, hand)| hand);
    let mut marked: BTreeSet<_> = group.ids.iter().copied().filter(|id| by_hand(id)).collect();
    if marked.is_empty() {
        return marked;
    }
    let mut listed = Vec::new();
    for &id in &group.ids {
        let turns = (group.times)(id);
        match (turns.last, turns.began) {
            (Some(last), Some(began)) => listed.push((began, last, id)),
            (Some(_), None) => return marked,
            (None, _) => {}
        }
    }
    listed.sort();
    for pair in listed.windows(2).rev() {
        let ((_, last, id), (next_began, _, next)) = (pair[0], pair[1]);
        if asked(id).is_none() && !marked.contains(next) && last <= next_began {
            marked.remove(id);
        }
    }
    marked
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
    let mut folded = BTreeSet::new();
    for &id in &group.ids {
        if let Some(took) = link(data, id).and_then(|l| l.took.as_deref()) {
            if empty.contains(took) && behind.insert(took) {
                folded.insert(took);
                left.remove(took);
            }
        }
    }
    // The row opened by hand and the session's own are each a line of their
    // own, so what one went on from says nothing of the other.
    let marked = marked(group);
    let (by_hand, own): (Vec<_>, Vec<_>) = group.ids.iter().partition(|id| marked.contains(*id));
    let mut from = BTreeMap::new();
    let mut line = |side: &[&'a str]| join_line(group, side, &left, &folded, &mut from);
    let (own, by_hand) = (line(&own), line(&by_hand));
    Joined { from, own, by_hand }
}

fn join_line<'a>(
    group: &Group<'a>,
    side: &[&'a str],
    left: &BTreeSet<&'a str>,
    folded: &BTreeSet<&'a str>,
    from: &mut BTreeMap<&'a str, &'a str>,
) -> Line<'a> {
    let data = group.data;
    let mut behind = folded.clone();
    for id in side {
        for at in earlier(data, id) {
            reach(data, at, &mut behind);
        }
    }
    // A fork, and a conversation the row says it left without going on from
    // it, stand apart with all that went on from them.
    let mut heads: Vec<_> = side
        .iter()
        .copied()
        .filter(|id| !behind.contains(id))
        .filter(|id| {
            let mut own = BTreeSet::new();
            reach(data, id, &mut own);
            !own.iter()
                .any(|at| left.contains(at) || data.forks.contains_key(*at))
        })
        .collect();
    let timed = heads.iter().all(|id| (group.times)(id).last.is_some());
    heads.sort_by_key(|id| {
        (
            timed.then(|| (group.times)(id).last).flatten(),
            group.place.get(id).copied(),
            *id,
        )
    });
    let mut before = BTreeSet::new();
    for (at, &head) in heads.iter().enumerate() {
        if at > 0 {
            // The oldest of this one's own line that the line so far does
            // not hold.
            let mut first = head;
            let mut line = BTreeSet::from([first]);
            let mut apart = false;
            while let Some(next) = link(data, first).and_then(|l| l.from.as_deref()) {
                if before.contains(next) || line.contains(next) {
                    break;
                }
                // What it went on from is the other row's, and stays there.
                if group.ids.contains(&next) && !side.contains(&next) {
                    apart = true;
                    break;
                }
                line.insert(next);
                first = next;
            }
            if !apart {
                from.insert(first, heads[at - 1]);
            }
        }
        reach(data, head, &mut before);
    }
    Line { heads, timed }
}

/// Whether the links alone say how the conversations of `id`'s session
/// follow one another. A mark of a row opened by hand is judged by times.
pub(crate) fn whole(data: &SessionData, id: &str) -> bool {
    let Some(kept) = data.tokens.get(id) else {
        return true;
    };
    group(data, &kept.token, &kept.project, &|_| Turns::default()).is_none_or(|group| {
        !group.ids.iter().any(|id| data.detached(id)) && join(&group).own.heads.len() < 2
    })
}

/// Whether the project of a conversation still holds it.
pub(crate) fn held(data: &SessionData, id: &str) -> bool {
    data.tokens
        .get(id)
        .and_then(|kept| data.mine.get(&kept.project))
        .is_some_and(|ids| ids.iter().any(|one| one == id))
}

/// Whether the links alone say that the row at `id` is on the conversation
/// it has now.
pub(crate) fn ends_at(data: &SessionData, id: &str, by_hand: bool) -> bool {
    let stored = |one: &str| one == id || held(data, one);
    whole(data, id)
        && current_from(data, id, by_hand, &stored, &|_| Turns::default())
            .is_ok_and(|current| current == id)
}

/// The conversations the projects hold of each session that has several.
pub(crate) fn several(data: &SessionData) -> BTreeMap<(&str, &str), Vec<String>> {
    let mut sessions = BTreeMap::<_, Vec<String>>::new();
    for (id, kept) in &data.tokens {
        if !data.quarantined.contains(id) && held(data, id) {
            sessions
                .entry((kept.project.as_str(), kept.token.as_str()))
                .or_default()
                .push(id.clone());
        }
    }
    sessions.retain(|_, ids| ids.len() > 1);
    sessions
}

/// The conversations whose messages the row at `head` shows, newest first.
pub(crate) fn chain(data: &SessionData, head: &str, times: &Times) -> Vec<String> {
    let joined = data
        .tokens
        .get(head)
        .filter(|_| !data.quarantined.contains(head))
        .and_then(|kept| group(data, &kept.token, &kept.project, times))
        .map(|group| join(&group).from)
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
/// `listed`: the newest listed one its line leads to. The session's own row
/// comes before one opened by hand.
pub(crate) fn current(
    data: &SessionData,
    token: &str,
    project: &str,
    listed: &dyn Fn(&str) -> bool,
    times: &Times,
) -> Option<String> {
    let group = group(data, token, project, times)?;
    let joined = join(&group);
    let current = [&joined.own, &joined.by_hand]
        .into_iter()
        .find_map(|line| newest_listed(data, &joined.from, line.heads.last().copied()?, listed))
        .or_else(|| {
            group
                .ids
                .iter()
                .filter(|id| listed(id))
                .max_by_key(|id| group.place.get(**id))
                .copied()
        });
    current.map(str::to_owned)
}

fn newest_listed<'a>(
    data: &'a SessionData,
    from: &BTreeMap<&'a str, &'a str>,
    end: &'a str,
    listed: &dyn Fn(&str) -> bool,
) -> Option<&'a str> {
    let mut seen = BTreeSet::new();
    let mut next = Some(end);
    while let Some(id) = next.filter(|id| seen.insert(*id)) {
        if listed(id) {
            return Some(id);
        }
        next = from
            .get(id)
            .copied()
            .or_else(|| link(data, id)?.from.as_deref());
    }
    None
}

/// The conversation the row at `id` has now, `id` itself where none of its
/// line came after. `by_hand` is whether that row was opened by hand. Only
/// those `stored` count, so where `id` is not, it is the newest that is. An
/// error where several came last and nothing says which.
pub(crate) fn current_from(
    data: &SessionData,
    id: &str,
    by_hand: bool,
    stored: &dyn Fn(&str) -> bool,
    times: &Times,
) -> Result<String, String> {
    let itself = || Ok(id.to_owned());
    let Some((id, kept)) = data.tokens.get_key_value(id) else {
        return itself();
    };
    let id = id.as_str();
    let Some(mut group) = group(data, &kept.token, &kept.project, times) else {
        return itself();
    };
    group.ids.retain(|one| stored(one));
    group.asked = Some((id, by_hand));
    let joined = join(&group);
    let line = if by_hand {
        &joined.by_hand
    } else {
        &joined.own
    };
    let Some(&end) = line.heads.last() else {
        return itself();
    };
    let mut held = BTreeSet::new();
    let mut pending = vec![end];
    while let Some(at) = pending.pop() {
        if held.insert(at) {
            pending.extend(joined.from.get(at).copied());
            pending.extend(earlier(data, at));
        }
    }
    if stored(id) && !held.contains(id) {
        return itself();
    }
    if line.heads.len() > 1 && !line.timed {
        return Err("nothing says which conversation the session was last in".into());
    }
    Ok(end.to_owned())
}

/// The conversations whose place in their row is in doubt, each with what
/// its link says it went on from, newest first: those with nothing after
/// them where their row has several such, and those that share the one they
/// went on from. A link that says what a row left or went back to is the
/// user's own doing and is none of them, and neither is a fork.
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
            if data.forks.contains_key(id) {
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
            let times = |id: &str| Turns {
                last: case["times"][id].as_u64(),
                began: case["began"][id].as_u64(),
            };
            let group = group(&data, "t", "/p", &times).unwrap();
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
                let mut read = chain(&data, head, &times);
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
        let none = |_: &str| Turns::default();
        let of = |listed: &dyn Fn(&str) -> bool| current(&data, "t", "/p", listed, &none);
        assert_eq!(of(&|_| true).as_deref(), Some("c"));
        assert_eq!(of(&|id| id != "c").as_deref(), Some("b"));
        assert_eq!(of(&|id| id == "a").as_deref(), Some("a"));
        assert_eq!(of(&|_| false), None);
    }
}
