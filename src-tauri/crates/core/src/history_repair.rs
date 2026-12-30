//! History reads can verify an existing split in the continuation graph.
//! A transcript alone cannot establish that a conversation went on.
use crate::going_on::{END, HEAD, RECORDS};
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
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

/// The conversations the row at `head` shows, oldest first.
fn shown(data: &crate::session_store::SessionData, head: &str) -> Vec<String> {
    let mut chain = crate::one_row::chain(data, head);
    chain.reverse();
    chain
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
        let registry = self.registry();
        let accounts = self
            .settings_get()
            .map(|stored| stored.settings.accounts.list)
            .unwrap_or_default();
        for (id, from) in &due {
            let kept = &data.tokens[id];
            let state = self
                .home()
                .and_then(|home| crate::briefings::load(home, &kept.token, id));
            let proof = match state {
                Some(state) => (!state.alone && !state.lost).then_some(state.from),
                None => registry.agent_ids().into_iter().find_map(|agent| {
                    let named = accounts
                        .values()
                        .filter_map(|account| account.directories.of(agent));
                    std::iter::once(None)
                        .chain(named.map(Some))
                        .find_map(|dir| {
                            let (records, ctx) = self.records(&registry, agent, dir)?;
                            records.briefing_source(&ctx, Path::new(&kept.project), None, id)
                        })
                }),
            };
            // A pasted briefing can name any conversation. Only one of the
            // same session can be the one it went on from.
            let proof = proof.filter(|parent| {
                from.as_ref() != Some(parent)
                    && data
                        .tokens
                        .get(parent)
                        .is_some_and(|p| p.token == kept.token && p.project == kept.project)
            });
            if let Some(parent) = proof {
                store.link_briefing(id, &parent, from.as_deref(), None)?;
            }
            self.repaired
                .checked
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id.clone());
        }
        Ok(due.len())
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
                        return Ok(shown(&data, head));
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
                return Ok(shown(&data, head));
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
