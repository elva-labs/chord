//! History reads can verify an existing split in the continuation graph.
//! A transcript alone cannot establish that a conversation went on.
use crate::going_on::{END, HEAD, RECORDS};
use crate::one_row::Turns;
use crate::records::{Records, RecordsCtx};
use crate::session_store::{SessionData, SessionStore};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::Mutex;

const CHECKS: usize = 8;

/// The first unchecked child for each recent head. A cursor only changes
/// the order of work. Each pass reads the current links and proofs again.
#[derive(Default)]
pub(crate) struct Progress(Mutex<VecDeque<(String, String)>>);

impl Progress {
    fn take(&self, head: &str) -> Option<String> {
        let mut pending = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let at = pending.iter().position(|(id, _)| id == head)?;
        pending.remove(at).map(|(_, child)| child)
    }

    fn resume_at(&self, head: &str, child: &str) {
        let mut pending = self.0.lock().unwrap_or_else(|e| e.into_inner());
        pending.retain(|(id, _)| id != head);
        pending.push_front((head.into(), child.into()));
        pending.truncate(256);
    }
}

pub(crate) fn source(text: &str) -> Option<String> {
    let rest = text
        .strip_prefix(HEAD)?
        .strip_prefix("\n\nEarlier conversation id: ")?;
    let (quoted, body) = rest.split_once(".\n\n")?;
    let id: String = serde_json::from_str(quoted).ok()?;
    let body = body.strip_prefix(RECORDS)?.strip_prefix("\n\n")?;
    let (_, tail) = body.split_once(&format!("\n{END}"))?;
    (!id.is_empty()
        && id.len() <= 256
        && !id.contains(char::is_control)
        && (tail.is_empty() || tail.starts_with("\n\n")))
    .then_some(id)
}

pub(crate) fn content(value: &Value) -> Option<&str> {
    if let Some(text) = value.as_str() {
        return Some(text);
    }
    let first = value.as_array()?.iter().find(|block| {
        !matches!(
            block["type"].as_str(),
            Some("image" | "input_image" | "Image")
        )
    })?;
    match first["type"].as_str()? {
        "text" | "input_text" | "Text" => first["text"].as_str(),
        _ => None,
    }
}

/// The conversations whose place in their row was looked into in this run
/// of the core, and whether a look is under way.
#[derive(Default)]
pub(crate) struct Repaired {
    checked: Mutex<HashSet<String>>,
    under_way: std::sync::atomic::AtomicBool,
    /// When the store was written that the last look read.
    seen: Mutex<Option<std::time::SystemTime>>,
}

/// How long the look into the rows rests between its passes.
const REST: std::time::Duration = std::time::Duration::from_millis(250);

/// What is stored of one of a session's conversations, its times in seconds
/// since the epoch.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Kept {
    pub agent: String,
    pub account: Option<String>,
    #[serde(flatten)]
    pub turns: Turns,
}

/// Which conversation a session's row has now, and what is stored of each
/// it had.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Settled {
    pub current: String,
    pub conversations: BTreeMap<String, Kept>,
}

/// Where the store says a conversation is kept.
#[derive(Clone)]
struct Place {
    agent: String,
    account: Option<String>,
    directory: Option<String>,
    /// Whether the folder it was kept in is not there now.
    away: bool,
}

/// The harness the store names for a conversation: by the login it ran
/// under, else by the model it last ran on. None where it names none.
fn places(data: &SessionData, id: &str) -> Vec<Place> {
    let logins = data.extra.get("sessionLogins").and_then(Value::as_object);
    let logins: Vec<_> = logins
        .into_iter()
        .flatten()
        .filter(|(key, login)| {
            let named = key.split_once(':');
            named.is_some_and(|(agent, of)| of == id && login["harness"] == agent)
        })
        .filter_map(|(_, login)| {
            let login: crate::account_logins::Login = serde_json::from_value(login.clone()).ok()?;
            Some(Place {
                away: login.existed && !Path::new(&login.folder).is_dir(),
                agent: login.harness,
                account: login.account,
                directory: login.directory,
            })
        })
        .collect();
    if !logins.is_empty() {
        return logins;
    }
    let models = data.extra.get("desktop").map(|desktop| &desktop["models"]);
    let ran = models
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|ran| ran[0] == id);
    ran.and_then(|ran| ran[1].as_str())
        .map(|agent| Place {
            agent: agent.to_owned(),
            account: None,
            directory: None,
            away: false,
        })
        .into_iter()
        .collect()
}

/// An unreadable row ends the search. Later messages can quote a briefing.
pub(crate) fn rows(path: &Path) -> Option<impl Iterator<Item = Option<Value>>> {
    if !path.is_file() {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    Some(
        BufReader::new(file.take(1024 * 1024))
            .lines()
            .take(512)
            .map(|line| serde_json::from_str(&line.ok()?).ok()),
    )
}

impl crate::Core {
    /// Looks into the rows with several ends on a thread of its own, so a
    /// wrong link is put right though nobody opens the session.
    pub fn repair_rows_soon(self: &std::sync::Arc<Self>) {
        use std::sync::atomic::Ordering;
        if self.repaired.under_way.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = std::sync::Arc::clone(self);
        std::thread::spawn(move || {
            let stamp = core.sessions_held_store_stamp();
            let seen = std::mem::replace(
                &mut *core.repaired.seen.lock().unwrap_or_else(|e| e.into_inner()),
                stamp,
            );
            while (seen.is_none() || seen != stamp)
                && matches!(core.repair_rows(), Ok(looked) if looked == CHECKS)
            {
                std::thread::sleep(REST);
            }
            core.repaired.under_way.store(false, Ordering::SeqCst);
        });
    }

    /// Puts right the links a briefing proves wrong or missing, among the
    /// conversations of rows with several ends. A pass reads the start of
    /// at most [`CHECKS`] conversations, each once in a run of the core.
    /// What no briefing proves is left as it is. Answers how many it read.
    pub(crate) fn repair_rows(&self) -> Result<usize, String> {
        let store = self.session_store()?;
        let data = store.get()?.data;
        let due: Vec<_> = {
            let checked = self
                .repaired
                .checked
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            crate::one_row::doubtful(&data)
                .into_iter()
                .filter(|(id, _)| !checked.contains(id))
                .take(CHECKS)
                .collect()
        };
        if due.is_empty() {
            return Ok(0);
        }
        for (id, from) in &due {
            self.prove(store, &data, id, from.as_deref())?;
        }
        Ok(due.len())
    }

    /// Links `id` to the conversation its briefing proves it went on from,
    /// where its link says `from`. Looked for once in a run of the core.
    fn prove(
        &self,
        store: &SessionStore,
        data: &SessionData,
        id: &str,
        from: Option<&str>,
    ) -> Result<(), String> {
        let kept = &data.tokens[id];
        let project = Path::new(&kept.project);
        let state = self
            .home()
            .and_then(|home| crate::briefings::load(home, &kept.token, id));
        let proof = match state {
            Some(state) => (!state.alone && !state.lost).then_some(state.from),
            None => self.found_in(|records, ctx| records.briefing_source(ctx, project, None, id)),
        };
        // A pasted briefing can name any conversation. Only one of the same
        // session can be the one it went on from.
        let proof = proof.filter(|parent| {
            from != Some(parent.as_str())
                && data
                    .tokens
                    .get(parent)
                    .is_some_and(|p| p.token == kept.token && p.project == kept.project)
        });
        if let Some(parent) = proof {
            store.link_briefing(id, &parent, from, None)?;
        }
        self.repaired
            .checked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_owned());
        Ok(())
    }

    /// What `look` finds first among the records of each harness, under the
    /// harness's own directory and then each account's.
    fn found_in<T>(
        &self,
        mut look: impl FnMut(&dyn Records, &RecordsCtx) -> Option<T>,
    ) -> Option<T> {
        self.each_records(&[], |_, _, records, ctx| look(records, ctx))
    }

    /// Asks the harnesses `places` name, each also in the directories they
    /// name, or every harness where they name none.
    fn each_records<T>(
        &self,
        places: &[Place],
        mut look: impl FnMut(&str, Option<&str>, &dyn Records, &RecordsCtx) -> Option<T>,
    ) -> Option<T> {
        let registry = self.registry();
        let accounts = self
            .settings_get()
            .map(|stored| stored.settings.accounts.list)
            .unwrap_or_default();
        let named = |agent: &str| places.is_empty() || places.iter().any(|at| at.agent == agent);
        for agent in registry.agent_ids().into_iter().filter(|id| named(id)) {
            let mut dirs = vec![(None, None)];
            dirs.extend(accounts.iter().filter_map(|(name, account)| {
                Some((Some(name.as_str()), Some(account.directories.of(agent)?)))
            }));
            for at in places.iter().filter(|at| at.agent == agent) {
                let dir = at.directory.as_deref();
                if !dirs.iter().any(|(_, known)| *known == dir) {
                    dirs.push((at.account.as_deref(), dir));
                }
            }
            for (name, dir) in dirs {
                let found = self
                    .records(&registry, agent, dir)
                    .and_then(|(records, ctx)| look(agent, name, records, &ctx));
                if found.is_some() {
                    return found;
                }
            }
        }
        None
    }

    /// What is stored of a conversation, from its own record alone.
    fn kept_of(&self, project: &Path, id: &str, places: &[Place]) -> Option<Kept> {
        self.each_records(places, |agent, account, records, ctx| {
            Some(Kept {
                agent: agent.to_owned(),
                account: account.map(str::to_owned),
                turns: records.turns(ctx, project, None, id)?,
            })
        })
    }

    /// Adds to `into` what the lists of harnesses that keep no record of
    /// their own to read say of `ids`.
    fn kept_in_lists(
        &self,
        project: &Path,
        ids: &[(&String, Vec<Place>)],
        into: &mut BTreeMap<String, Kept>,
    ) {
        let places: Vec<_> = ids.iter().flat_map(|(_, places)| places.clone()).collect();
        if places.is_empty() {
            return;
        }
        self.each_records(&places, |agent, account, records, ctx| {
            if records.answers_alone() {
                return None::<()>;
            }
            for listed in records.list(ctx, project) {
                let last = listed.active.unwrap_or(listed.modified);
                if last > 0 && ids.iter().any(|(id, _)| **id == listed.id) {
                    into.entry(listed.id).or_insert_with(|| Kept {
                        agent: agent.to_owned(),
                        account: account.map(str::to_owned),
                        turns: Turns {
                            last: Some(last),
                            began: listed.began,
                        },
                    });
                }
            }
            None
        });
    }

    /// What is stored of each of a session's conversations `ids`, those
    /// `known` first. Beside them, an unreadable one that may be the latest.
    /// One its harness says is gone is left out.
    fn read_session(
        &self,
        data: &SessionData,
        project: &Path,
        ids: &[String],
        known: &dyn Fn(&str) -> Option<Kept>,
    ) -> (BTreeMap<String, Kept>, Option<String>) {
        let all: Vec<_> = ids.iter().map(|id| (id, places(data, id))).collect();
        let mut kept = BTreeMap::new();
        let mut unread = Vec::new();
        for (id, at) in &all {
            if let Some(found) = known(id).or_else(|| self.kept_of(project, id, at)) {
                kept.insert((*id).clone(), found);
            } else if !self.surely_gone(project, id, at, &all) {
                unread.push((*id, at.clone()));
            }
        }
        self.kept_in_lists(project, &unread, &mut kept);
        // One that a conversation read here went on from is not the latest,
        // whatever its record says.
        let behind = crate::one_row::behind(data, kept.keys());
        let unknown = unread
            .into_iter()
            .map(|(id, _)| id)
            .find(|id| !kept.contains_key(*id) && !behind.contains(id.as_str()));
        (kept, unknown.cloned())
    }

    /// The conversations whose messages the row at `head` shows, newest
    /// first. Only where the links do not say how the session's follow one
    /// another are the records of those read for their times.
    pub(crate) fn row_chain(&self, data: &SessionData, head: &str) -> Vec<String> {
        let mut known = BTreeMap::new();
        if !crate::one_row::whole(data, head) {
            let project = Path::new(&data.tokens[head].project);
            for id in crate::one_row::of_session(data, head) {
                if let Some(kept) = self.kept_of(project, id, &places(data, id)) {
                    known.insert(id, kept.turns);
                }
            }
        }
        crate::one_row::chain(data, head, &|id| known.get(id).copied().unwrap_or_default())
    }

    /// The conversations the row at `head` shows, oldest first.
    fn shown(&self, data: &SessionData, head: &str) -> Vec<String> {
        let mut chain = self.row_chain(data, head);
        chain.reverse();
        chain
    }

    /// The conversation the row at `id` has now with what is stored of it,
    /// or None where that is `id`. The links say so alone where they are
    /// whole, and nothing is read.
    pub(crate) fn current_of(
        &self,
        agent: &str,
        project: &Path,
        id: &str,
        by_hand: bool,
    ) -> Result<Option<(String, Kept)>, String> {
        let data = self.session_store()?.get()?.data;
        if crate::one_row::ends_at(&data, id, by_hand) {
            return Ok(None);
        }
        let mut settled = self.settle_row(agent, project, id, by_hand)?;
        if settled.current == id {
            return Ok(None);
        }
        let kept = settled.conversations.remove(&settled.current);
        Ok(kept.map(|kept| (settled.current, kept)))
    }

    /// Settles which conversation the row at `id` has now: by the briefings
    /// that name the one before, and where several still came last, by the
    /// times of that session's conversations alone. `by_hand` is whether the
    /// row was opened by hand as a session of its own. One the project no
    /// longer holds is left out, as the list leaves it out. An error where
    /// one that nothing went on from cannot be read, since it may be the
    /// latest.
    pub fn settle_row(
        &self,
        _agent: &str,
        project: &Path,
        id: &str,
        by_hand: bool,
    ) -> Result<Settled, String> {
        let store = self.session_store()?;
        let mut data = store.get()?.data;
        let named: HashSet<String> = crate::one_row::of_session(&data, id)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let doubtful: Vec<_> = {
            let checked = self
                .repaired
                .checked
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            crate::one_row::doubtful(&data)
                .into_iter()
                .filter(|(one, _)| named.contains(one) && !checked.contains(one))
                .collect()
        };
        for (one, from) in &doubtful {
            self.prove(store, &data, one, from.as_deref())?;
        }
        if !doubtful.is_empty() {
            data = store.get()?.data;
        }
        // A session another one started and the user's own are two rows,
        // though they can share a token.
        let starts = store.held_starters(&data);
        let ids: Vec<_> = named
            .into_iter()
            .filter(|one| one == id || crate::one_row::held(&data, one))
            .filter(|one| starts.contains_key(one) == starts.contains_key(id))
            .collect();
        let (conversations, unknown) = self.read_session(&data, project, &ids, &|_| None);
        if let Some(id) = unknown {
            return Err(format!("the conversation {id} could not be read"));
        }
        let current = if conversations.is_empty() {
            id.to_owned()
        } else {
            crate::one_row::current_from(
                &data,
                id,
                by_hand,
                &|one| conversations.contains_key(one),
                &|one| {
                    conversations
                        .get(one)
                        .map(|kept| kept.turns)
                        .unwrap_or_default()
                },
            )?
        };
        Ok(Settled {
            current,
            conversations,
        })
    }

    /// Settles what a machine with no window found of its sessions with
    /// several conversations, by the rule a start of one is held to. One
    /// `found` lacks that can be read is added, and where the latest cannot
    /// be told the session is marked so.
    pub(crate) fn settle_found(
        &self,
        data: &SessionData,
        found: &mut BTreeMap<String, crate::sessions_held::StoredConversation>,
    ) {
        for ((project, _), ids) in crate::one_row::several(data) {
            let known = |id: &str| {
                let kept = found.get(id)?;
                Some(Kept {
                    agent: kept.harness.clone(),
                    account: kept.account.clone(),
                    turns: Turns {
                        last: kept.last_turn.map(|at| at / 1000),
                        began: kept.began.map(|at| at / 1000),
                    },
                })
            };
            let (read, unknown) = self.read_session(data, Path::new(project), &ids, &known);
            // Even when the whole login folder is away, the row can say why
            // it cannot start. Prefer a conversation whose history can open.
            if let Some(id) = unknown.as_ref().filter(|_| read.is_empty()) {
                let place = places(data, id).into_iter().next();
                found.insert(
                    id.clone(),
                    crate::sessions_held::StoredConversation {
                        harness: place.as_ref().map(|p| p.agent.clone()).unwrap_or_default(),
                        account: place.and_then(|p| p.account),
                        unsettled: true,
                        ..Default::default()
                    },
                );
            }
            for (id, kept) in read {
                let conversation =
                    found
                        .entry(id)
                        .or_insert_with(|| crate::sessions_held::StoredConversation {
                            harness: kept.agent,
                            account: kept.account,
                            last_turn: kept.turns.last.map(|at| at * 1000),
                            began: kept.turns.began.map(|at| at * 1000),
                            ..Default::default()
                        });
                conversation.unsettled = unknown.is_some();
            }
        }
    }

    /// Whether the harness of a conversation says that nothing is stored of
    /// it, under each of its directories there are, rather than that it
    /// could not look. One whose harness the store does not name is asked of
    /// every harness that can say so, unless the session, `all`, has had one
    /// that cannot.
    fn surely_gone(
        &self,
        project: &Path,
        id: &str,
        at: &[Place],
        all: &[(&String, Vec<Place>)],
    ) -> bool {
        let registry = self.registry();
        let answers = |place: &Place| {
            self.records(&registry, &place.agent, None)
                .is_some_and(|(records, _)| records.answers_alone())
        };
        if at.iter().any(|place| !answers(place) || place.away) {
            return false;
        }
        if at.is_empty() && !all.iter().flat_map(|(_, at)| at).all(answers) {
            return false;
        }
        let mut looked = false;
        let doubt = self.each_records(at, |_, _, records, ctx| {
            if !records.answers_alone() || matches!(ctx.dir.try_exists(), Ok(false)) {
                return None;
            }
            looked = true;
            (!records.missing(ctx, project, None, id)).then_some(())
        });
        looked && doubt.is_none()
    }

    /// Oldest first, as the window lays the thread. Only the requested
    /// chain is examined, with a fixed budget for reading transcript heads.
    pub fn history_lineage(
        &self,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        head: &str,
        config_dir: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let store = self.session_store()?;
        let mut data = store.get()?.data;
        let registry = self.registry();
        let records = self.records(&registry, agent, config_dir);
        let mut checked = HashSet::new();
        let mut resume = self.history_checks.take(head);
        // A correction can turn the next predecessor into a split. Rebuild
        // the path after each write, starting at its oldest split. A skipped
        // sibling can itself be the proof needed for the next correction.
        loop {
            let mut chain = Vec::new();
            let mut seen = HashSet::new();
            let mut next = Some(head);
            while let Some(id) = next {
                if !seen.insert(id) {
                    break;
                }
                chain.push(id.to_owned());
                next = data
                    .continuations
                    .get(id)
                    .and_then(|link| link.from.as_deref())
                    .filter(|parent| !data.quarantined.contains(*parent));
            }
            chain.reverse();
            let mut children = std::collections::HashMap::<_, Vec<_>>::new();
            for (id, link) in &data.continuations {
                if let Some(from) = link.from.as_deref().filter(|from| seen.contains(from)) {
                    children.entry(from).or_default().push(id);
                }
            }
            let mut changed = false;
            // Visit the requested path first, then its siblings. Resume in
            // either group only while the saved child is still at a split.
            let mut pending = resume.take().filter(|id| {
                chain.windows(2).any(|pair| {
                    children
                        .get(pair[0].as_str())
                        .is_some_and(|ids| ids.len() > 1 && ids.contains(&id))
                })
            });
            let splits = [true, false]
                .into_iter()
                .flat_map(|own| chain.windows(2).map(move |pair| (own, pair)));
            'splits: for (own, pair) in splits {
                let from = pair[0].as_str();
                let Some(ids) = children.get(from) else {
                    continue;
                };
                if ids.len() < 2 {
                    continue;
                }
                for &id in ids.iter().filter(|&&id| (id == &pair[1]) == own) {
                    if pending.as_ref().is_some_and(|next| next != id) {
                        continue;
                    }
                    pending = None;
                    let link = &data.continuations[id];
                    if !link.plain() || data.quarantined.contains(id) || checked.contains(id) {
                        continue;
                    }
                    if checked.len() == CHECKS {
                        self.history_checks.resume_at(head, id);
                        return Ok(self.shown(&data, head));
                    }
                    checked.insert(id.clone());
                    let state = data.tokens.get(id).and_then(|binding| {
                        crate::briefings::load(self.home()?, &binding.token, id)
                    });
                    let proof = match state {
                        Some(state) => (!state.alone && !state.lost).then_some(state.from),
                        None => records
                            .as_ref()
                            .and_then(|(records, ctx)| {
                                records.briefing_source(ctx, project, cwd, id)
                            })
                            // A pasted briefing cannot introduce a conversation
                            // outside the already recorded branch.
                            .filter(|parent| {
                                let mut next = Some(parent.as_str());
                                for _ in 0..64 {
                                    let Some(at) = next else { break };
                                    if at == from {
                                        return true;
                                    }
                                    if at == id || data.quarantined.contains(at) {
                                        break;
                                    }
                                    next = data
                                        .continuations
                                        .get(at)
                                        .and_then(|link| link.from.as_deref());
                                }
                                false
                            }),
                    };
                    if let Some(parent) = proof
                        .filter(|parent| parent != from && (id == &pair[1] || parent == &pair[1]))
                    {
                        if store.link_briefing(id, &parent, Some(from), None)? {
                            changed = true;
                            break 'splits;
                        }
                    }
                }
            }
            if !changed {
                return Ok(self.shown(&data, head));
            }
            data = store.get()?.data;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{events::testing::Recorder, scratch::Scratch, Core};
    use serde_json::json;
    use std::{fs, sync::Arc};

    fn briefing(id: &str) -> String {
        crate::going_on::text_with_source(&crate::going_on::briefing(None, None, &[], None), id)
    }

    fn setup(home: &Path) -> Core {
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_owned());
        core.session_store_hand_over(
            serde_json::from_value(json!({"continuations":{
                "b":{"from":"a","took":"a"},
                "c":{"from":"a","took":"a","future":42},
                "gone":{"from":null,"took":"a"},
                "back":{"from":"a","back":"old","took":"old"},
                "child":{"from":"c","took":"c"}
            }}))
            .unwrap(),
        )
        .unwrap();
        core
    }

    #[test]
    fn only_a_complete_first_briefing_can_confirm_a_split() {
        let home = Scratch::new("repair-head");
        let file = home.join("c.jsonl");
        let text = briefing("b");
        let first = |words: &str| json!({"type":"user","message":{"content":words}});
        for bad in [
            format!("pasted\n{text}"),
            format!("> {text}"),
            text.replace(END, ""),
            text.replace(RECORDS, "a note"),
            text.replace("\"b\"", "null"),
        ] {
            fs::write(&file, format!("{}\n{}", first(&bad), first(&text))).unwrap();
            assert_eq!(crate::claude_records::first_briefing(&file, "c"), None);
        }
        let event = |words: &str| json!({"type":"event_msg","payload":{"type":"user_message","message":words}});
        fs::write(&file, format!("{}\n{}", event("hello"), event(&text))).unwrap();
        assert_eq!(crate::codex_records::first_briefing(&file, "c"), None);
        for row in [
            event(&text),
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}}),
            json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"Text","text":text}]}}}),
        ] {
            fs::write(&file, row.to_string()).unwrap();
            assert_eq!(
                crate::codex_records::first_briefing(&file, "c").as_deref(),
                Some("b")
            );
        }
    }

    #[test]
    fn older_siblings_cannot_exhaust_the_budget_before_the_requested_chain() {
        let home = Scratch::new("repair-siblings");
        let project = home.join("project");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_owned());
        let folder = crate::claude_records::directory_for(&home.join(".claude"), &project);
        fs::create_dir_all(&folder).unwrap();
        let mut links = json!({
            "b":{"from":"a","took":"a"},
            "c":{"from":"b","took":"b"},
            "d":{"from":"b","took":"b"}
        });
        for i in 0..8 {
            links[format!("sibling-{i}")] = json!({"from":"a","took":"a"});
        }
        fs::write(
            folder.join("d.jsonl"),
            json!({"type":"user","message":{"content":briefing("c")}}).to_string(),
        )
        .unwrap();
        core.session_store_hand_over(
            serde_json::from_value(json!({"continuations":links})).unwrap(),
        )
        .unwrap();
        assert_eq!(
            core.history_lineage("claude-code", &project, None, "d", None)
                .unwrap(),
            ["a", "b", "c", "d"]
        );
    }

    #[test]
    fn a_later_read_checks_the_ninth_split_on_the_requested_chain() {
        let home = Scratch::new("repair-deep");
        let project = home.join("project");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_owned());
        let folder = crate::claude_records::directory_for(&home.join(".claude"), &project);
        fs::create_dir_all(&folder).unwrap();
        let mut links = json!({});
        for i in 1..=9 {
            let from = (i - 1).to_string();
            links[i.to_string()] = json!({"from":from,"took":from});
            links[format!("side-{i}")] = json!({"from":from,"took":from});
            let actual = if i == 9 { "side-9" } else { &from };
            fs::write(
                folder.join(format!("{i}.jsonl")),
                json!({"type":"user","message":{"content":briefing(actual)}}).to_string(),
            )
            .unwrap();
        }
        core.session_store_hand_over(
            serde_json::from_value(json!({"continuations":links})).unwrap(),
        )
        .unwrap();
        let read = || {
            core.history_lineage("claude-code", &project, None, "9", None)
                .unwrap()
        };
        assert_eq!(read(), ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]);
        assert_eq!(
            read(),
            ["0", "1", "2", "3", "4", "5", "6", "7", "8", "side-9", "9"]
        );
    }

    #[test]
    fn siblings_get_a_turn_after_eight_splits_on_the_requested_chain() {
        let home = Scratch::new("repair-sibling-turn");
        let project = home.join("project");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_owned());
        let folder = crate::claude_records::directory_for(&home.join(".claude"), &project);
        fs::create_dir_all(&folder).unwrap();
        let mut links = json!({});
        for i in 1..=8 {
            let from = (i - 1).to_string();
            links[i.to_string()] = json!({"from":from,"took":from});
            links[format!("side-{i}")] = json!({"from":from,"took":from});
        }
        fs::write(
            folder.join("side-8.jsonl"),
            json!({"type":"user","message":{"content":briefing("8")}}).to_string(),
        )
        .unwrap();
        core.session_store_hand_over(
            serde_json::from_value(json!({"continuations":links})).unwrap(),
        )
        .unwrap();
        let read = || {
            core.history_lineage("claude-code", &project, None, "8", None)
                .unwrap();
            core.session_store_get().unwrap().data.continuations["side-8"]
                .from
                .clone()
        };
        assert_eq!(read().as_deref(), Some("7"));
        assert_eq!(read().as_deref(), Some("8"));
    }

    /// A store whose conversations all have the token `row`, and a
    /// transcript for each briefing named.
    fn one_token(home: &Path, ids: &[&str], links: Value, briefings: &[(&str, &str)]) -> Core {
        let project = home.join("project");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_owned());
        let folder = crate::claude_records::directory_for(&home.join(".claude"), &project);
        fs::create_dir_all(&folder).unwrap();
        for (id, from) in briefings {
            fs::write(
                folder.join(format!("{id}.jsonl")),
                json!({"type":"user","message":{"content":briefing(from)}}).to_string(),
            )
            .unwrap();
        }
        let mut tokens = json!({});
        for id in ids {
            tokens[id] = json!({"token":"row","project":project});
        }
        let mut mine = json!({});
        mine[project.to_str().unwrap()] = json!(ids);
        core.session_store_hand_over(
            serde_json::from_value(json!({"mine":mine,"tokens":tokens,"continuations":links}))
                .unwrap(),
        )
        .unwrap();
        core
    }

    fn from_of(core: &Core, id: &str) -> Option<String> {
        let data = core.session_store_get().unwrap().data;
        data.continuations.get(id)?.from.clone()
    }

    #[test]
    fn a_wrong_or_missing_link_is_put_right_though_nobody_opens_the_session() {
        for (wrong, briefing) in [
            (json!({"from":"a","took":"a"}), "b"),
            // As a window's own records were brought in.
            (json!({"from":"a"}), "b"),
        ] {
            let home = Scratch::new("repair-unopened");
            let links = json!({"b":{"from":"a","took":"a"},"c":wrong});
            let core = one_token(&home, &["a", "b", "c"], links, &[("c", briefing)]);
            while core.repair_rows().unwrap() > 0 {}
            assert_eq!(from_of(&core, "c").as_deref(), Some("b"));
            assert_eq!(from_of(&core, "b").as_deref(), Some("a"));
        }
        let home = Scratch::new("repair-missing");
        let core = one_token(&home, &["a", "b"], json!({}), &[("b", "a")]);
        while core.repair_rows().unwrap() > 0 {}
        assert_eq!(from_of(&core, "b").as_deref(), Some("a"));
        assert_eq!(from_of(&core, "a"), None);
    }

    #[test]
    fn what_no_briefing_proves_is_left_as_it_is_and_read_once() {
        let home = Scratch::new("repair-unproved");
        let links = json!({
            "b":{"from":"a","took":"a"},
            "c":{"from":"a","took":"a"},
            "left":{"took":"a"},
            "hand":{"from":"a","back":"b","took":"b"}
        });
        let ids = ["a", "b", "c", "left", "hand", "fork"];
        // The one named is of no session here, as in a pasted briefing.
        let core = one_token(
            &home,
            &ids,
            links,
            &[("c", "elsewhere"), ("left", "c"), ("fork", "b")],
        );
        core.session_store()
            .unwrap()
            .update(
                &serde_json::from_value(json!({
                    "op":"fork","id":"fork","from":"c","at":1
                }))
                .unwrap(),
                None,
            )
            .unwrap();
        let before = core.session_store_get().unwrap().data;
        assert!(core.repair_rows().unwrap() > 0);
        assert_eq!(core.repair_rows().unwrap(), 0);
        assert_eq!(core.session_store_get().unwrap().data, before);
    }

    #[test]
    fn a_pass_reads_a_few_conversations_and_none_of_a_row_in_order() {
        let home = Scratch::new("repair-few");
        let ids: Vec<_> = (0..20).map(|i| format!("c{i:02}")).collect();
        let ids: Vec<_> = ids.iter().map(String::as_str).collect();
        let core = one_token(&home, &ids, json!({}), &[("c19", "c18")]);
        assert_eq!(core.repair_rows().unwrap(), CHECKS);
        // The newest come first.
        assert_eq!(from_of(&core, "c19").as_deref(), Some("c18"));
        let home = Scratch::new("repair-in-order");
        let links = json!({"b":{"from":"a","took":"a"},"c":{"from":"b","took":"b"}});
        let core = one_token(&home, &["a", "b", "c"], links, &[]);
        assert_eq!(core.repair_rows().unwrap(), 0);
    }

    #[test]
    fn the_thread_reads_every_conversation_of_the_session_where_no_link_says_so() {
        let home = Scratch::new("repair-thread");
        let links = json!({"b":{"from":"a","took":"a"}});
        let core = one_token(&home, &["a", "b", "c"], links, &[]);
        let project = home.join("project");
        let read = core.history_lineage("claude-code", &project, None, "c", None);
        assert_eq!(read.unwrap(), ["a", "b", "c"]);
    }

    /// Writes a conversation's record, with a message at each of `turns`,
    /// in seconds after ten o'clock, and its first the briefing from `from`.
    fn said(home: &Path, id: &str, from: Option<&str>, turns: &[u32]) {
        let folder =
            crate::claude_records::directory_for(&home.join(".claude"), &home.join("project"));
        let lines: Vec<_> = turns
            .iter()
            .enumerate()
            .map(|(at, second)| {
                let text = match from {
                    Some(from) if at == 0 => briefing(from),
                    _ => "Go on".to_owned(),
                };
                json!({"type":"user","timestamp":format!("2026-01-01T10:00:{second:02}.000Z"),
                    "message":{"content":text}})
                .to_string()
            })
            .collect();
        fs::write(folder.join(format!("{id}.jsonl")), lines.join("\n") + "\n").unwrap();
    }

    fn settled(core: &Core, home: &Path, id: &str, by_hand: bool) -> Result<Settled, String> {
        core.settle_row("claude-code", &home.join("project"), id, by_hand)
    }

    #[test]
    fn a_row_is_settled_by_the_briefing_that_names_the_one_before() {
        for wrong in [Some("a"), None] {
            let home = Scratch::new("settle-briefing");
            let mut links = json!({"b":{"from":"a","took":"a"}});
            if let Some(from) = wrong {
                links["c"] = json!({"from":from,"took":from});
            }
            let core = one_token(&home, &["a", "b", "c"], links, &[]);
            said(&home, "a", None, &[1, 2]);
            // Its last message is later than any in the one after it.
            said(&home, "b", Some("a"), &[10, 40]);
            said(&home, "c", Some("b"), &[20, 30]);
            for from in ["a", "b", "c"] {
                assert_eq!(settled(&core, &home, from, false).unwrap().current, "c");
            }
            assert_eq!(from_of(&core, "c").as_deref(), Some("b"));
        }
    }

    #[test]
    fn a_row_is_settled_by_the_times_of_its_own_session_where_nothing_else_says() {
        let home = Scratch::new("settle-times");
        let core = one_token(&home, &["a", "b", "c"], json!({}), &[]);
        said(&home, "a", None, &[1, 2]);
        said(&home, "b", None, &[10, 40]);
        said(&home, "c", None, &[20, 30]);
        said(&home, "elsewhere", None, &[50]);
        let read = settled(&core, &home, "a", false).unwrap();
        assert_eq!(read.current, "b");
        assert_eq!(
            read.conversations.keys().collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        let of_b = &read.conversations["b"];
        assert_eq!(of_b.turns.last.unwrap() - of_b.turns.began.unwrap(), 30);
        assert_eq!(of_b.agent, "claude-code");
    }

    #[test]
    fn a_row_opened_by_hand_is_settled_apart_from_its_sessions_own() {
        let home = Scratch::new("settle-by-hand");
        let core = one_token(&home, &["a", "b", "c"], json!({}), &[]);
        said(&home, "a", None, &[1, 50]);
        said(&home, "b", None, &[10, 20]);
        said(&home, "c", None, &[30, 40]);
        assert_eq!(settled(&core, &home, "a", true).unwrap().current, "a");
        assert_eq!(settled(&core, &home, "b", false).unwrap().current, "a");
        let open = json!([{"id":"a","project":home.join("project"),"token":"row","detached":true}]);
        core.session_store()
            .unwrap()
            .update(
                &crate::session_store::Change::Desktop {
                    snapshot: json!({"rows":{"open":open}}),
                },
                None,
            )
            .unwrap();
        assert_eq!(settled(&core, &home, "b", false).unwrap().current, "c");
    }

    #[test]
    fn a_row_is_not_settled_while_one_that_may_be_the_latest_cannot_be_read() {
        let home = Scratch::new("settle-unread");
        let links = json!({"b":{"from":"a","took":"a"}});
        let core = one_token(&home, &["a", "b", "c"], links, &[]);
        said(&home, "b", None, &[10]);
        said(&home, "c", None, &[20]);
        // Nothing is kept of the first, and the second went on from it.
        assert_eq!(settled(&core, &home, "b", false).unwrap().current, "c");
        // With no project folder nothing says the others are gone.
        fs::rename(
            home.join(".claude").join("projects"),
            home.join(".claude").join("unmounted"),
        )
        .unwrap();
        assert!(settled(&core, &home, "b", false).is_err());
    }

    #[test]
    fn one_whose_record_has_gone_gives_way_to_the_latest_there_is() {
        let home = Scratch::new("settle-gone");
        let core = one_token(&home, &["a", "b", "c"], json!({}), &[]);
        said(&home, "a", None, &[1]);
        said(&home, "b", None, &[10]);
        assert_eq!(settled(&core, &home, "a", false).unwrap().current, "b");
    }

    #[test]
    fn a_session_whose_links_are_whole_is_started_with_nothing_read() {
        let home = Scratch::new("settle-whole");
        let links = json!({"b":{"from":"a","took":"a"},"c":{"from":"b","took":"b"}});
        let core = one_token(&home, &["a", "b", "c"], links, &[]);
        fs::remove_dir(crate::claude_records::directory_for(
            &home.join(".claude"),
            &home.join("project"),
        ))
        .unwrap();
        let of = core.current_of("claude-code", &home.join("project"), "c", false);
        assert!(of.unwrap().is_none());
    }

    #[test]
    fn an_earlier_conversation_opened_by_hand_reads_nothing_later_than_itself() {
        for wrong in [
            json!({}),
            json!({"b":{"from":"a","took":"a"},"c":{"from":"a","took":"a"}}),
        ] {
            let home = Scratch::new("settle-thread");
            let core = one_token(&home, &["a", "b", "c"], wrong, &[]);
            for (id, turns) in [("a", [1]), ("b", [10]), ("c", [20])] {
                said(&home, id, None, &turns);
            }
            let project = home.join("project");
            let read = |id| core.history_lineage("claude-code", &project, None, id, None);
            assert_eq!(read("a").unwrap(), ["a"]);
            assert_eq!(read("b").unwrap(), ["a", "b"]);
            assert_eq!(read("c").unwrap(), ["a", "b", "c"]);
        }
    }

    #[test]
    fn consecutive_skips_recover_from_the_first_messages() {
        let home = Scratch::new("repair-consecutive");
        let project = home.join("project");
        let core = Core::in_home(Arc::new(Recorder::default()), home.to_owned());
        let folder = crate::claude_records::directory_for(&home.join(".claude"), &project);
        fs::create_dir_all(&folder).unwrap();
        let mut links = json!({});
        for (id, from, actual) in [
            ("b", "a", "a"),
            ("c", "a", "b"),
            ("d", "b", "c"),
            ("e", "c", "d"),
        ] {
            links[id] = json!({"from":from,"took":from});
            fs::write(
                folder.join(format!("{id}.jsonl")),
                json!({"type":"user","message":{"content":briefing(actual)}}).to_string(),
            )
            .unwrap();
        }
        core.session_store_hand_over(
            serde_json::from_value(json!({"continuations":links})).unwrap(),
        )
        .unwrap();
        assert_eq!(
            core.history_lineage("claude-code", &project, None, "e", None)
                .unwrap(),
            ["a", "b", "c", "d", "e"]
        );
    }

    #[test]
    fn both_harnesses_repair_only_the_proved_link_once() {
        for agent in ["claude-code", "codex"] {
            let home = Scratch::new("repair-links");
            let project = home.join("project");
            let core = setup(&home);
            let dir = home.join("account");
            let folder = crate::claude_records::directory_for(&dir, &project);
            fs::create_dir_all(&folder).unwrap();
            let file = folder.join("c.jsonl");
            let text = briefing("b");
            let row = if agent == "claude-code" {
                json!({"type":"user","message":{"content":[{"type":"text","text":text}]}})
            } else {
                let db = rusqlite::Connection::open(dir.join("state_5.sqlite")).unwrap();
                db.execute("CREATE TABLE threads(id TEXT, rollout_path TEXT)", [])
                    .unwrap();
                db.execute(
                    "INSERT INTO threads VALUES ('c', ?1)",
                    [file.to_str().unwrap()],
                )
                .unwrap();
                json!({"type":"event_msg","payload":{"type":"user_message","message":text}})
            };
            fs::write(&file, row.to_string()).unwrap();
            let read = || {
                crate::protocol::dispatch(
                    &core,
                    "history_lineage",
                    json!({
                        "agent":agent,"project":project,"configDir":dir,"session":"c"
                    }),
                    |_| unreachable!(),
                )
                .unwrap()
            };
            let revision = core.session_store_get().unwrap().data.revision;
            assert_eq!(read(), json!(["a", "b", "c"]));
            assert_eq!(read(), json!(["a", "b", "c"]));
            let data = core.session_store_get().unwrap().data;
            assert_eq!(data.revision, revision + 1);
            let c = &data.continuations["c"];
            assert_eq!(c.from, c.took);
            assert_eq!(c.extra["future"], 42);
        }
    }

    #[test]
    #[cfg(unix)]
    fn paging_passes_an_unreadable_predecessor_without_confirming_it() {
        let home = Scratch::new("retry-predecessor");
        let project = home.join("project");
        let core = setup(&home);
        let folder = crate::claude_records::directory_for(&home.join(".claude"), &project);
        fs::create_dir_all(&folder).unwrap();
        let write = |id: &str| {
            let item = json!({"type":"user","uuid":id,"parentUuid":null,"timestamp":"2026-03-04T10:00:00Z","message":{"role":"user","content":id}});
            fs::write(folder.join(format!("{id}.jsonl")), format!("{item}\n")).unwrap();
        };
        write("a");
        write("child");
        core.sessions_held_here(vec![serde_json::from_value(json!({
            "token":"row","project":project,"harness":"claude-code","conversation":"child"
        }))
        .unwrap()]);
        let ask = |part| {
            crate::protocol::dispatch(
                &core,
                "integrated_history",
                json!({"heldToken":"row","can":["historyContinuations"],"part":part}),
                |_| unreachable!(),
            )
        };
        let tail = ask(json!({})).unwrap();
        let before = json!({"before":tail["part"]["ids"][0]});
        // A loop makes metadata fail even for a privileged test runner.
        let path = folder.join("c.jsonl");
        std::os::unix::fs::symlink("c.jsonl", &path).unwrap();
        for _ in 0..2 {
            let older = ask(before.clone()).unwrap();
            assert_eq!(older["items"][0]["event"]["text"], "a");
            assert!(older["part"].get("chain").is_none());
            let delta = ask(json!({"after":tail["part"]["cursor"]})).unwrap();
            assert_eq!(delta["part"]["chain"].as_array().unwrap().len(), 3);
        }
        // A confirmed deletion alongside the read error cannot confirm the gap.
        assert!(core
            .session_store()
            .unwrap()
            .link_briefing("c", "b", Some("a"), None)
            .unwrap());
        let mixed = ask(before.clone()).unwrap();
        assert_eq!(mixed["items"][0]["event"]["text"], "a");
        assert!(mixed["part"].get("chain").is_none());
        // Without any older messages the error keeps the cursor retryable.
        fs::remove_file(folder.join("a.jsonl")).unwrap();
        assert!(ask(before.clone()).is_err());
        fs::remove_file(path).unwrap();
        write("c");
        let retry = ask(before).unwrap();
        assert_eq!(retry["items"][0]["event"]["text"], "c");
    }

    #[test]
    fn run_record_repairs_an_empty_delta_and_the_phone_can_page_into_b() {
        let home = Scratch::new("repair-delta");
        let project = home.join("project");
        let core = setup(&home);
        core.session_store()
            .unwrap()
            .update(
                &crate::session_store::Change::SetToken {
                    id: "c".into(),
                    token: "row".into(),
                    project: project.to_string_lossy().into_owned(),
                    team: None,
                    guarded: false,
                },
                None,
            )
            .unwrap();
        let folder = crate::claude_records::directory_for(&home.join(".claude"), &project);
        fs::create_dir_all(&folder).unwrap();
        for id in ["a", "b", "c"] {
            let item = json!({"type":"user","uuid":id,"parentUuid":null,"timestamp":"2026-03-04T10:00:00Z","message":{"role":"user","content":id}});
            fs::write(folder.join(format!("{id}.jsonl")), format!("{item}\n")).unwrap();
        }
        core.sessions_held_here(vec![serde_json::from_value(json!({
            "token":"row","project":project,"harness":"claude-code","conversation":"c"
        }))
        .unwrap()]);
        let ask = |part| {
            crate::protocol::dispatch(
                &core,
                "integrated_history",
                json!({
                    "heldToken":"row","can":["historyContinuations"],"part":part
                }),
                |_| unreachable!(),
            )
            .unwrap()
        };
        let tail = ask(json!({}));
        let before = json!({"before":tail["part"]["ids"][0]});
        let a = ask(before.clone());
        crate::briefings::keep(
            &home,
            "row",
            "c",
            &serde_json::from_value(json!({"from":"b","briefing":briefing("b")})).unwrap(),
        );
        let delta = ask(json!({"after":tail["part"]["cursor"]}));
        assert_eq!(delta["items"], json!([]));
        assert_eq!(delta["part"]["missing"], false);
        let b = ask(before);
        assert_eq!(b["items"][0]["event"]["text"], "b");
        assert_eq!(
            delta["part"]["chain"],
            json!([
                tail["items"][0]["scope"],
                b["items"][0]["scope"],
                a["items"][0]["scope"]
            ])
        );
    }

    #[test]
    fn proof_cannot_override_a_detachment_replacement_cycle_or_concurrent_edit() {
        let home = Scratch::new("repair-guards");
        let core = setup(&home);
        let store = core.session_store().unwrap();
        let data = store.get().unwrap().data;
        for (id, from, old) in [
            ("gone", "b", "a"),
            ("back", "b", "a"),
            ("c", "child", "a"),
            ("c", "b", "stale"),
            ("c", "c", "a"),
        ] {
            assert!(!store.link_briefing(id, from, Some(old), None).unwrap());
        }
        assert_eq!(store.get().unwrap().data, data);
    }
}
