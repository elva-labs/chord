//! Codex's conversation files, found by thread id under its home.
//!
//! A Codex thread is the rollout file Codex appends to under
//! `sessions/YYYY/MM/DD/`, named `rollout-<start>-<id>.jsonl`, or
//! `rollout-<start>-<id>_<revision>.jsonl` once the thread has been taken
//! back. A rollout whose first line names a `history_base` reads the start
//! of its history from the rollouts of another thread, or of an earlier
//! revision of the same one, which may since have been archived flat under
//! `archived_sessions/`. A conversation is the thread's newest rollout and
//! every rollout of each thread its history reaches; Codex's databases are
//! never carried, since Codex rebuilds its index of a thread from the
//! rollout.

use std::collections::{BTreeSet, HashSet};
use std::io::{BufRead, Read};
use std::path::Path;

use serde_json::{json, Value};

use crate::adapter::{Codex, Harness};
use crate::carry::*;

/// The most threads a conversation's history reaches through.
const MAX_LINEAGE: usize = 32;
/// The most rollouts a conversation is made of.
pub(crate) const MAX_ROLLOUTS: usize = 256;
/// The longest first line of a rollout read, which holds the thread's
/// instructions.
const MAX_HEAD: u64 = 16 * 1024 * 1024;
/// The state database's generation Chord has placed threads beside.
pub(crate) const KNOWN_STATE: &str = "state_5";

/// The thread id a Codex conversation handle holds, checked: Codex's ids
/// are UUIDs, written lower case.
pub(crate) fn handle(conversation: &Conversation) -> Result<&str, Error> {
    let id = conversation
        .data()
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if conversation.version() != 1 || !is_id(id) {
        return Err(Error::InvalidPath {
            path: id.into(),
            reason: "invalid Codex conversation".into(),
        });
    }
    Ok(id)
}

pub(crate) fn conversation_of(id: &str) -> Result<Conversation, Error> {
    let conversation = Conversation::new(1, json!({ "id": id }));
    handle(&conversation)?;
    Ok(conversation)
}

fn is_id(id: &str) -> bool {
    id.len() == 36
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-')
        && uuid::Uuid::parse_str(id).is_ok()
}

/// A rollout file's name, read: when the thread started, its id, and the
/// revision for a thread taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rollout<'a> {
    pub(crate) name: &'a str,
    pub(crate) stamp: &'a str,
    pub(crate) id: &'a str,
    pub(crate) revision: Option<&'a str>,
}

impl<'a> Rollout<'a> {
    pub(crate) fn parse(name: &'a str) -> Option<Self> {
        let rest = name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
        let stamp = rest.get(..19)?;
        let shape = stamp.bytes().enumerate().all(|(at, b)| match at {
            4 | 7 | 13 | 16 => b == b'-',
            10 => b == b'T',
            _ => b.is_ascii_digit(),
        });
        let rest = rest.get(19..)?.strip_prefix('-')?;
        let (id, revision) = match rest.split_once('_') {
            Some((id, revision)) => (id, Some(revision)),
            None => (rest, None),
        };
        (shape && is_id(id) && revision.is_none_or(is_id)).then_some(Self {
            name,
            stamp,
            id,
            revision,
        })
    }

    /// The dated folder Codex files the rollout in, from when it started.
    pub(crate) fn folder(&self) -> String {
        format!(
            "sessions/{}/{}/{}",
            &self.stamp[0..4],
            &self.stamp[5..7],
            &self.stamp[8..10]
        )
    }

    /// Where Codex files the rollout while it is not archived.
    pub(crate) fn path(&self) -> Result<RelativePath, Error> {
        RelativePath::new(format!("{}/{}", self.folder(), self.name))
    }

    /// Newer rollouts of a thread sort later: by start, then a revision
    /// after none, then by name.
    pub(crate) fn order(&self) -> (&str, bool, &str) {
        (self.stamp, self.revision.is_some(), self.name)
    }
}

/// The rollout a carried or listed path names, when it is one where Codex
/// keeps rollouts: under its dated folder, or flat under
/// `archived_sessions/`.
pub(crate) fn rollout_at(path: &RelativePath) -> Option<Rollout<'_>> {
    let path = path.as_str();
    if let Some(name) = path.strip_prefix("archived_sessions/") {
        return Rollout::parse(name);
    }
    let (folder, name) = path.rsplit_once('/')?;
    let rollout = Rollout::parse(name)?;
    (folder == rollout.folder()).then_some(rollout)
}

/// What a rollout's first line says of its thread.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Meta {
    pub(crate) id: Option<String>,
    pub(crate) history_mode: Option<String>,
    /// The thread whose rollouts the start of this one's history is read
    /// from.
    pub(crate) base: Option<String>,
    /// How many lines of the base's rollout the history starts from, and
    /// the byte those lines end at.
    pub(crate) base_end: Option<(u64, u64)>,
}

/// Reads the `session_meta` line a rollout starts with. None for a first
/// line that is not one.
pub(crate) fn meta(head: &[u8]) -> Option<Meta> {
    let line = head.split(|b| *b == b'\n').next()?;
    let value: Value = serde_json::from_slice(line).ok()?;
    if value["type"] != "session_meta" {
        return None;
    }
    let payload = &value["payload"];
    let text = |v: &Value| v.as_str().map(str::to_string);
    Some(Meta {
        id: text(&payload["id"]),
        history_mode: text(&payload["history_mode"]),
        base: payload
            .get("history_base")
            .filter(|base| !base.is_null())
            .map(|base| text(&base["thread_id"]).unwrap_or_default()),
        base_end: payload.get("history_base").and_then(|base| {
            Some((
                base["end_ordinal_exclusive"].as_u64()?,
                base["end_byte_offset"].as_u64()?,
            ))
        }),
    })
}

/// The first line of a carried rollout file on disk, read without following
/// links.
fn head_of(root: &Path, path: &RelativePath) -> Result<Meta, Error> {
    let file = open_regular_under(root, path)?;
    let mut line = Vec::new();
    std::io::BufReader::new(file.take(MAX_HEAD))
        .read_until(b'\n', &mut line)
        .map_err(|e| Error::io(format!("could not read {path}"), e))?;
    meta(&line).ok_or_else(|| Error::Failed(format!("{path} does not start as a Codex rollout")))
}

/// The rollouts of the threads given under a Codex home, where Codex keeps
/// them and in its archive, never through a link. A compressed rollout of
/// one of them is an error: Chord carries rollouts as Codex appends to them.
pub(crate) fn rollouts_of(root: &Path, ids: &HashSet<&str>) -> Result<Vec<RelativePath>, Error> {
    let mut found = Vec::new();
    let mut take = |folder: &Path, relative: &str| -> Result<(), Error> {
        for (name, is_dir) in list(folder)? {
            if is_dir {
                continue;
            }
            let plain = name.strip_suffix(".zst").unwrap_or(&name);
            let Some(rollout) = Rollout::parse(plain) else {
                continue;
            };
            if !ids.contains(rollout.id) {
                continue;
            }
            if plain != name {
                return Err(Error::Failed(
                    "Codex has compressed part of this conversation. Resume it once on the machine it ran on, then try again.".into(),
                ));
            }
            if found.len() >= MAX_ROLLOUTS {
                return Err(Error::Failed("Too many conversation files".into()));
            }
            found.push(RelativePath::new(format!("{relative}/{name}"))?);
        }
        Ok(())
    };
    let sessions = root.join("sessions");
    for (year, _) in list(&sessions)?
        .into_iter()
        .filter(|(n, d)| *d && digits(n, 4))
    {
        let year_dir = sessions.join(&year);
        for (month, _) in list(&year_dir)?
            .into_iter()
            .filter(|(n, d)| *d && digits(n, 2))
        {
            let month_dir = year_dir.join(&month);
            for (day, _) in list(&month_dir)?
                .into_iter()
                .filter(|(n, d)| *d && digits(n, 2))
            {
                take(
                    &month_dir.join(&day),
                    &format!("sessions/{year}/{month}/{day}"),
                )?;
            }
        }
    }
    take(&root.join("archived_sessions"), "archived_sessions")?;
    found.sort();
    Ok(found)
}

fn digits(name: &str, count: usize) -> bool {
    name.len() == count && name.bytes().all(|b| b.is_ascii_digit())
}

/// A folder's entries and whether each is a folder, links and other
/// entries left out. A missing folder has none.
fn list(folder: &Path) -> Result<Vec<(String, bool)>, Error> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::io("list Codex's sessions", e)),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| Error::io("list Codex's sessions", e))?;
        let kind = entry
            .file_type()
            .map_err(|e| Error::io("list Codex's sessions", e))?;
        if kind.is_symlink() || !(kind.is_dir() || kind.is_file()) {
            continue;
        }
        if let Ok(name) = entry.file_name().into_string() {
            out.push((name, kind.is_dir()));
        }
    }
    Ok(out)
}

/// The thread's newest rollout here: the one Codex's index names when it
/// is under this home, else the newest found.
fn leaf(root: &Path, id: &str) -> Result<RelativePath, Error> {
    if let Some(indexed) = crate::codex::rollout_path(root, id) {
        let base = dunce::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let indexed = dunce::canonicalize(&indexed).unwrap_or(indexed);
        let relative = indexed
            .strip_prefix(&base)
            .ok()
            .and_then(|p| p.to_str())
            .map(|p| p.replace('\\', "/"))
            .and_then(|p| RelativePath::new(p).ok());
        if let Some(relative) = relative.filter(|r| rollout_at(r).is_some_and(|r| r.id == id)) {
            if relative.join_under(root).is_file() {
                return Ok(relative);
            }
        }
    }
    let found = rollouts_of(root, &HashSet::from([id]))?;
    found
        .into_iter()
        .max_by(|a, b| {
            let (a, b) = (rollout_at(a).unwrap(), rollout_at(b).unwrap());
            a.order().cmp(&b.order())
        })
        .ok_or_else(|| Error::NotFound(format!("Codex has no conversation {id} here")))
}

/// The conversation's files under a Codex home: the thread's newest
/// rollout first, then every rollout of each thread its history reaches.
pub(crate) fn files(root: &Path, id: &str) -> Result<Vec<RelativePath>, Error> {
    let leaf = leaf(root, id)?;
    let mut files = vec![leaf.clone()];
    let mut seen: BTreeSet<String> = BTreeSet::from([id.to_string()]);
    let mut next: Vec<String> = head_of(root, &leaf)?.base.into_iter().collect();
    let mut taken: BTreeSet<RelativePath> = BTreeSet::from([leaf]);
    while let Some(thread) = next.pop() {
        if !is_id(&thread) {
            return Err(Error::Failed(
                "This conversation's history names a thread Codex cannot have".into(),
            ));
        }
        seen.insert(thread.clone());
        if seen.len() > MAX_LINEAGE {
            return Err(Error::Failed(
                "This conversation's history is too long".into(),
            ));
        }
        let found = rollouts_of(root, &HashSet::from([thread.as_str()]))?;
        if found.iter().all(|path| taken.contains(path)) && thread != id {
            return Err(Error::NotFound(format!(
                "Part of this conversation's history, thread {thread}, is not here"
            )));
        }
        for path in found {
            if !taken.insert(path.clone()) {
                continue;
            }
            if let Some(base) = head_of(root, &path)?.base {
                if !seen.contains(&base) {
                    next.push(base);
                }
            }
            files.push(path);
        }
    }
    Ok(files)
}

impl Carry for Codex {
    fn conversation(&self, ctx: &CarryCtx, session: &str, _: &Path) -> Result<Conversation, Error> {
        let conversation = conversation_of(session)?;
        leaf(ctx.account_dir, session)?;
        Ok(conversation)
    }

    fn version(&self, ctx: &CarryCtx) -> Result<Version, Error> {
        let binary = self
            .detect(ctx.vars)
            .ok_or_else(|| Error::Unavailable("Codex is not installed".into()))?;
        let mut version = crate::claude_carry::cached_version(&binary, ctx)
            .ok_or_else(|| Error::Unavailable("Codex's version could not be read".into()))?;
        version.format = state_format(ctx.account_dir);
        Ok(version)
    }

    /// Codex reads the rollouts its older versions wrote, from the oldest
    /// whose app-server Chord drives on. A conversation from a newer Codex
    /// warns, and one beside a state database of a generation Chord has not
    /// placed threads beside, or from a version that cannot be read, is
    /// refused rather than guessed at.
    fn can_place(&self, from: &Version, here: &Version) -> CanPlace {
        use crate::version::numbers;
        let oldest = crate::codex_app_server::OLDEST;
        let (Some(from_numbers), Some(here_numbers)) =
            (numbers(&from.release), numbers(&here.release))
        else {
            if from == here && from.format.as_deref().is_none_or(|f| f == KNOWN_STATE) {
                return CanPlace::Yes;
            }
            return CanPlace::No(format!(
                "Chord cannot tell whether Codex {here} here reads a conversation from Codex {from}."
            ));
        };
        if here_numbers < (oldest.0, oldest.1, oldest.2) {
            return CanPlace::No(format!(
                "Codex here is {}. Update it to {}.{}.{} or later to continue this conversation.",
                here.release, oldest.0, oldest.1, oldest.2
            ));
        }
        for (which, version) in [("there", from), ("here", here)] {
            if let Some(format) = version.format.as_deref().filter(|f| *f != KNOWN_STATE) {
                return CanPlace::No(format!(
                    "Codex {} {which} keeps its conversations in a form Chord does not know yet ({format}). Update Chord to continue it.",
                    version.release
                ));
            }
        }
        if from_numbers > here_numbers {
            return CanPlace::Warn(format!(
                "This conversation last ran under Codex {}, and this machine has {}. Update Codex here if it does not resume cleanly.",
                from.release, here.release
            ));
        }
        CanPlace::Yes
    }

    /// Refuses a conversation whose newest rollout, the one Codex resumes,
    /// is not the newest by name among the thread's rollouts carried: the
    /// other machine picks the rollout it resumes by name.
    fn take_out(&self, ctx: &CarryCtx, conversation: &Conversation) -> Result<TakenOut, Error> {
        let id = handle(conversation)?;
        let files = files(ctx.account_dir, id)?;
        let newest = files
            .iter()
            .filter_map(|path| rollout_at(path).filter(|r| r.id == id))
            .max_by(|a, b| a.order().cmp(&b.order()))
            .map(|rollout| rollout.name);
        if newest != files.first().and_then(rollout_at).map(|r| r.name) {
            return Err(Error::Failed(
                "Codex resumes this conversation from an older part of it than another it keeps, which Chord cannot carry. Fork it in Codex and continue the fork.".into(),
            ));
        }
        let entries = files
            .into_iter()
            .map(|path| {
                open_regular_under(ctx.account_dir, &path)?;
                Ok(Entry {
                    path,
                    growth: Growth::Append,
                    content: Content::File,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Ok(TakenOut {
            root: ctx.account_dir.to_path_buf(),
            entries,
        })
    }

    /// Warns that a thread whose message was taken back on the other
    /// machine since it left here is let go of in Codex here first, losing
    /// what Codex keeps of it apart from its rollouts.
    fn placing_costs(&self, ctx: &CarryCtx, carried: &Carried) -> CanPlace {
        crate::codex_place::costs(ctx, carried)
    }

    fn place(
        &self,
        ctx: &CarryCtx,
        carried: &Carried,
        from: &Origin,
        to: &Target,
        record_receipt: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
    ) -> Result<Placed, Error> {
        crate::codex_place::place(
            ctx,
            carried,
            from,
            to,
            record_receipt,
            &crate::codex_place::AppServer,
        )
    }

    fn unplace(&self, ctx: &CarryCtx, receipt: &Receipt) -> Result<(), Error> {
        crate::codex_place::unplace(ctx, receipt, &crate::codex_place::AppServer)
    }
}

/// The generation of the state database under a Codex home, such as
/// `state_5`. None where Codex has made none yet.
fn state_format(root: &Path) -> Option<String> {
    let path = crate::codex::state_db(root)?;
    let name = path.file_name()?.to_str()?;
    Some(name.strip_suffix(".sqlite")?.to_string())
}

#[cfg(test)]
#[path = "codex_carry_tests.rs"]
pub(crate) mod tests;
