//! Placing a carried Codex conversation on this machine, and undoing that
//! placing.
//!
//! Codex's rollouts only grow, so the rollouts are placed through the
//! shared placing of files that only grow: each lands in the dated folder
//! Codex files it in, or in its archive when it came from there, the
//! thread's newest rollout last and never archived. Every rollout has its
//! paths rewritten, and a history that starts from another rollout is
//! pointed at the byte that rollout's lines now end at, so a rollout
//! carried back to where it came from matches the copy there.
//!
//! Codex is then made to know the thread through its own app-server: asked
//! to read the thread, it finds the rollout and enters it in its index, as
//! it does for any rollout it finds that its index lacks. Chord writes
//! nothing into Codex's databases. Undoing a placing that brought the
//! thread here asks the app-server to delete the thread once its rollouts
//! are gone, which drops the index's entry and nothing else.
//!
//! A thread already here with a rollout the carried conversation lacks, or
//! one Codex's index places in another file, is refused untouched.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::carry::*;
use crate::carry_files::{self, at, rewrite_lines, Change, Layout, Placeable, Step};
use crate::codex_carry::{
    conversation_of, handle, meta, rollout_at, rollouts_of, Rollout, MAX_ROLLOUTS,
};
use crate::codex_history::{Answer, Ask};

/// How long the app-server may take to read or delete a thread.
const WAIT: Duration = Duration::from_secs(30);

/// Where Codex keeps a conversation's rollouts.
pub(crate) struct Codex;

impl Layout for Codex {
    const NAME: &'static str = "Codex";

    /// The thread's newest rollout among `paths`.
    fn primary(
        conversation: &Conversation,
        paths: &[&RelativePath],
    ) -> Result<Option<RelativePath>, Error> {
        let id = handle(conversation)?;
        Ok(paths
            .iter()
            .filter_map(|path| Some((rollout_at(path).filter(|r| r.id == id)?, *path)))
            .max_by(|(a, _), (b, _)| a.order().cmp(&b.order()))
            .map(|(_, path)| path.clone()))
    }

    /// At the top of Codex's home, outside the folders it reads rollouts
    /// from.
    fn stage(conversation: &Conversation) -> Result<(Option<RelativePath>, String), Error> {
        Ok((None, format!(".chord-place-{}", handle(conversation)?)))
    }

    fn owns(_: &Conversation, path: &RelativePath) -> bool {
        let path_str = path.as_str();
        (path_str.starts_with("sessions/") || path_str.starts_with("archived_sessions/"))
            && rollout_at(path).is_some()
    }
}

/// How Codex is made to know a thread placed here, and to forget one.
pub(crate) trait Register {
    /// Has Codex enter the thread in its index from the rollout placed.
    fn register(&self, ctx: &CarryCtx, thread: &str, folder: &Path) -> Result<(), Error>;
    /// Has Codex drop a thread whose rollouts are gone from its index.
    fn forget(&self, ctx: &CarryCtx, thread: &str) -> Result<(), Error>;
}

/// Codex's own app-server, started under the account's home for one
/// request and ended after it.
pub(crate) struct AppServer;

impl AppServer {
    fn start(ctx: &CarryCtx, folder: &Path) -> Result<crate::codex_history::AppServer, Error> {
        let mut server = crate::codex_history::AppServer::start(
            ctx.vars,
            Some(ctx.account_dir),
            folder,
            Instant::now() + WAIT,
        )
        .map_err(Error::Unavailable)?;
        server.introduce().map_err(Error::Failed)?;
        Ok(server)
    }
}

impl Register for AppServer {
    fn register(&self, ctx: &CarryCtx, thread: &str, folder: &Path) -> Result<(), Error> {
        read_in(&mut Self::start(ctx, folder)?, thread)
    }

    fn forget(&self, ctx: &CarryCtx, thread: &str) -> Result<(), Error> {
        delete_in(&mut Self::start(ctx, &std::env::temp_dir())?, thread)
    }
}

/// Asks Codex to read the thread without its turns: finding a rollout its
/// index lacks, Codex enters it there. Reading runs no hooks and starts no
/// tool servers.
pub(crate) fn read_in(server: &mut dyn Ask, thread: &str) -> Result<(), Error> {
    match server.ask(
        "thread/read",
        json!({ "threadId": thread, "includeTurns": false }),
    ) {
        Answer::Result(value) if value["thread"]["id"] == thread => Ok(()),
        Answer::Result(_) | Answer::TooLong => Err(Error::Failed(
            "Codex did not take the conversation in".into(),
        )),
        Answer::Refused(why) | Answer::Gone(why) => Err(Error::Failed(format!(
            "Codex did not take the conversation in: {why}"
        ))),
    }
}

/// Asks Codex to delete the thread, which drops its index entry.
pub(crate) fn delete_in(server: &mut dyn Ask, thread: &str) -> Result<(), Error> {
    match server.ask("thread/delete", json!({ "threadId": thread })) {
        Answer::Result(_) => Ok(()),
        Answer::TooLong => Err(Error::Failed(
            "Codex did not forget the conversation".into(),
        )),
        Answer::Refused(why) if why.contains(STILL_FORKED) => Err(Error::Failed(HAS_FORKS.into())),
        Answer::Refused(why) | Answer::Gone(why) => Err(Error::Failed(format!(
            "Codex did not forget the conversation: {why}"
        ))),
    }
}

/// What Codex says where a thread it is asked to delete has forks, whose
/// history it still holds.
const STILL_FORKED: &str = "forked history still references it";

/// Why a Codex conversation with forks is not deleted: Codex keeps it for
/// them, and Chord deletes none of them on its own.
pub(crate) const HAS_FORKS: &str =
    "Codex keeps a conversation while it has forks, so it was not forgotten. Delete its forks first.";

pub(crate) fn place(
    ctx: &CarryCtx,
    carried: &Carried,
    from: &Origin,
    to: &Target,
    record: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
    register: &dyn Register,
) -> Result<Placed, Error> {
    let _guard = carry_files::lock();
    let id = handle(&carried.conversation)?;
    let conversation = conversation_of(id)?;
    let (files, leaf, ids) = target_files(carried, from, to)?;
    std::fs::create_dir_all(ctx.account_dir).map_err(|e| Error::io("create Codex's home", e))?;

    // A changed file left by recovery is judged by the comparisons below.
    match carry_files::recover::<Codex>(ctx, &conversation) {
        Ok(()) | Err(Error::Conflict(_)) => {}
        Err(e) => return Err(e),
    }
    // An index naming a file that is gone, with no rollout of the thread
    // here, is left by a placing undone after Codex indexed it.
    if crate::codex::rollout_path(ctx.account_dir, id).is_some_and(|indexed| !indexed.exists()) {
        forget_if_gone(ctx, id, register)?;
    }
    check_here(ctx.account_dir, id, &ids, &files, &leaf)?;
    let incoming = &files
        .iter()
        .find(|(path, _)| path == &leaf)
        .expect("the leaf is among the files")
        .1;
    carry_files::compare_primary(ctx.account_dir, &leaf, incoming)?;
    let new_here = matches!(
        read_regular_under(ctx.account_dir, &leaf),
        Err(Error::NotFound(_))
    );

    let registering = Cell::new(false);
    let placed =
        carry_files::place_files::<Codex>(ctx, &conversation, files, &leaf, record, &mut || {
            registering.set(true);
            register.register(ctx, id, &to.folder)
        });
    match placed {
        Ok(receipt) => Ok(Placed {
            conversation,
            session: id.to_string(),
            receipt,
        }),
        Err(error) => {
            // A read that failed partway may still have entered the thread.
            if registering.get() && new_here {
                let _ = forget_if_gone(ctx, id, register);
            }
            Err(error)
        }
    }
}

/// Undoes a placing that was not resumed, as the shared placing does, then
/// has Codex forget a thread the placing brought here once none of its
/// rollouts is left.
pub(crate) fn unplace(
    ctx: &CarryCtx,
    receipt: &Receipt,
    register: &dyn Register,
) -> Result<(), Error> {
    let _guard = carry_files::lock();
    let placing = carry_files::checked::<Codex>(receipt)?;
    carry_files::unplace::<Codex>(ctx, receipt)?;
    let id = handle(&placing.conversation)?;
    if brought(&placing)? && ctx.account_dir.exists() {
        forget_if_gone(ctx, id, register)?;
    }
    Ok(())
}

/// Whether the placing created the thread's newest rollout, so the thread
/// came here with it.
fn brought(placing: &carry_files::Placing) -> Result<bool, Error> {
    let paths: Vec<_> = placing.files.iter().map(Change::path).collect();
    let leaf = <Codex as Layout>::primary(&placing.conversation, &paths)?;
    Ok(placing.files.iter().any(
        |change| matches!(change, Change::Created { path, .. } if Some(path) == leaf.as_ref()),
    ))
}

/// Has Codex forget the thread when its index holds it and no rollout of it
/// is left here.
fn forget_if_gone(ctx: &CarryCtx, id: &str, register: &dyn Register) -> Result<(), Error> {
    if !rollouts_of(ctx.account_dir, &HashSet::from([id]))?.is_empty()
        || crate::codex::rollout_path(ctx.account_dir, id).is_none()
    {
        return Ok(());
    }
    register.forget(ctx, id)
}

/// The carried rollouts as they go here, each in the dated folder Codex
/// files it in or in its archive, with its paths rewritten; the thread's newest rollout's
/// path; and the threads the conversation's history reaches. Refuses a
/// path that is not a rollout of one of those threads, a history that
/// reaches a thread with no rollout carried or does not line up with it,
/// and a history kept in a form Codex does not know, before anything is
/// written.
fn target_files(
    carried: &Carried,
    from: &Origin,
    to: &Target,
) -> Result<(Vec<Placeable>, RelativePath, HashSet<String>), Error> {
    carried.check_unique_paths()?;
    let id = handle(&carried.conversation)?;
    if carried.files.len() > MAX_ROLLOUTS {
        return Err(Error::Failed("Too many conversation files".into()));
    }
    let parsed = carried
        .files
        .iter()
        .map(|file| {
            let rollout = rollout_at(&file.path).ok_or_else(|| Error::InvalidPath {
                path: file.path.to_string(),
                reason: "not a Codex rollout".into(),
            })?;
            Ok((rollout, file))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let leaf_name = parsed
        .iter()
        .filter(|(rollout, _)| rollout.id == id)
        .max_by(|(a, _), (b, _)| a.order().cmp(&b.order()))
        .map(|(rollout, _)| rollout.name)
        .ok_or_else(|| Error::Failed("The conversation is incomplete".into()))?;
    let mut rollouts: BTreeMap<RelativePath, (Rollout<'_>, &CarriedFile)> = BTreeMap::new();
    let mut names = HashSet::new();
    for (rollout, file) in parsed {
        if !names.insert(rollout.name.to_lowercase()) {
            return Err(Error::InvalidPath {
                path: file.path.to_string(),
                reason: "carried twice, archived and not".into(),
            });
        }
        // The thread's newest rollout goes where Codex resumes threads from;
        // the rest stay archived or not as they were.
        let target =
            if rollout.name != leaf_name && file.path.as_str().starts_with("archived_sessions/") {
                file.path.clone()
            } else {
                rollout.path()?
            };
        rollouts.insert(target, (rollout, file));
    }
    let leaf = rollouts
        .iter()
        .find(|(_, (rollout, _))| rollout.name == leaf_name)
        .map(|(path, _)| path.clone())
        .expect("the leaf is among the rollouts");

    // Each rollout's first line names its thread and where its history
    // starts; the threads reached from the newest rollout are the
    // conversation's.
    let mut metas = BTreeMap::new();
    for (path, (rollout, file)) in &rollouts {
        let meta = meta(&file.bytes).ok_or_else(|| {
            Error::Incompatible(format!("{} does not start as a Codex rollout", file.path))
        })?;
        if meta.id.as_deref() != Some(rollout.id) {
            return Err(Error::InvalidPath {
                path: file.path.to_string(),
                reason: "the rollout names another thread".into(),
            });
        }
        if let Some(mode) = meta
            .history_mode
            .as_deref()
            .filter(|mode| !matches!(*mode, "legacy" | "paginated"))
        {
            return Err(Error::Incompatible(format!(
                "This conversation keeps its history in a form this Codex does not know ({mode})."
            )));
        }
        metas.insert(path.clone(), (rollout.id, meta));
    }
    let mut ids: HashSet<String> = HashSet::from([id.to_string()]);
    let mut grew = true;
    while grew {
        grew = false;
        for (thread, meta) in metas.values() {
            if let (true, Some(base)) = (ids.contains(*thread), &meta.base) {
                grew |= ids.insert(base.clone());
            }
        }
    }
    for (path, (thread, _)) in &metas {
        if !ids.contains(*thread) {
            return Err(Error::InvalidPath {
                path: path.to_string(),
                reason: "file does not belong to this conversation".into(),
            });
        }
    }
    for base in metas
        .values()
        .filter_map(|(_, meta)| meta.base.as_ref())
        .chain(std::iter::once(&id.to_string()))
    {
        if !metas.values().any(|(thread, _)| thread == base) {
            return Err(Error::Incompatible(
                "Part of this conversation's history did not come with it.".into(),
            ));
        }
    }

    let map = PathMap::new(from, to);
    if from.platform.is_windows() != to.platform.is_windows() {
        let (_, file) = &rollouts[&leaf];
        if let Some(root) = unmapped_root(&file.bytes, &map) {
            return Err(Error::Incompatible(format!(
                "This conversation also works in {root}, which has no place on this machine, so Codex here could not resume it."
            )));
        }
    }
    let mut files: BTreeMap<RelativePath, Vec<u8>> = rollouts
        .iter()
        .map(|(path, (_, file))| (path.clone(), rewrite(&file.bytes, &map)))
        .collect();
    settle_bases(&rollouts, &metas, &mut files)?;
    let files = files.into_iter().collect();
    Ok((files, leaf, ids))
}

/// Points each rewritten rollout's history at the byte its base's rewritten
/// rollout ends the same lines at: a rewritten path changes a rollout's
/// length, and Codex reads the start of a history up to that byte. A
/// rollout waits only on the base rollouts whose original bytes end its
/// history's lines at its byte, and is settled after them, since its own
/// first line changes with them. Refuses a history whose lines and byte
/// match no carried rollout of its base, or match two that now differ.
fn settle_bases(
    rollouts: &BTreeMap<RelativePath, (Rollout<'_>, &CarriedFile)>,
    metas: &BTreeMap<RelativePath, (&str, crate::codex_carry::Meta)>,
    files: &mut BTreeMap<RelativePath, Vec<u8>>,
) -> Result<(), Error> {
    let misaligned = || {
        Error::Incompatible(
            "Part of this conversation's history does not line up with the rollout it starts from."
                .into(),
        )
    };
    let mut pending: BTreeSet<&RelativePath> = metas
        .iter()
        .filter(|(_, (_, meta))| meta.base.is_some())
        .map(|(path, _)| path)
        .collect();
    while !pending.is_empty() {
        let sources_of = |path: &RelativePath| -> Vec<&RelativePath> {
            let base = metas[path].1.base.as_deref();
            let Some((lines, end)) = metas[path].1.base_end else {
                return Vec::new();
            };
            metas
                .iter()
                .filter(|(source, (thread, _))| *source != path && Some(*thread) == base)
                .filter(|(source, _)| line_end(&rollouts[*source].1.bytes, lines) == Some(end))
                .map(|(source, _)| source)
                .collect()
        };
        let ready: Vec<&RelativePath> = pending
            .iter()
            .copied()
            .filter(|path| !sources_of(path).iter().any(|s| pending.contains(s)))
            .collect();
        if ready.is_empty() {
            return Err(misaligned());
        }
        for path in ready {
            pending.remove(path);
            let (lines, end) = metas[path].1.base_end.ok_or_else(misaligned)?;
            let mut ends = BTreeSet::new();
            for source in sources_of(path) {
                ends.insert(line_end(&files[source], lines).ok_or_else(misaligned)?);
            }
            let [settled] = ends.into_iter().collect::<Vec<_>>()[..] else {
                return Err(misaligned());
            };
            if settled != end {
                let bytes = &files[path];
                let first = line_end(bytes, 1).unwrap_or(bytes.len() as u64) as usize;
                let line = carry_files::set_at(
                    &bytes[..first],
                    &["payload", "history_base", "end_byte_offset"],
                    &settled.to_string(),
                )
                .ok_or_else(misaligned)?;
                let settled_bytes = [line, bytes[first..].to_vec()].concat();
                files.insert(path.clone(), settled_bytes);
            }
        }
    }
    Ok(())
}

/// A workspace root the thread resumes with that the map leaves as it is:
/// one in the rollout's first line or in the last settings Codex applied.
/// Codex refuses to resume a thread with a root that is no path on its
/// platform.
fn unmapped_root(bytes: &[u8], map: &PathMap) -> Option<String> {
    let mut first = None;
    let mut last_settings = None;
    for line in bytes.split(|b| *b == b'\n') {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        match (value["type"].as_str(), value["payload"]["type"].as_str()) {
            (Some("session_meta"), _) if first.is_none() => {
                first = Some(value["payload"]["runtime_workspace_roots"].clone());
            }
            (Some("event_msg"), Some("thread_settings_applied")) => {
                last_settings =
                    Some(value["payload"]["thread_settings"]["runtime_workspace_roots"].clone());
            }
            _ => {}
        }
    }
    [first, last_settings]
        .iter()
        .flatten()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
        .find(|root| map.rewrite_path(root).is_none())
        .map(str::to_string)
}

/// The byte the first `lines` whole lines of a rollout end at, if it has
/// that many.
fn line_end(bytes: &[u8], lines: u64) -> Option<u64> {
    if lines == 0 {
        return Some(0);
    }
    bytes
        .iter()
        .enumerate()
        .filter(|(_, b)| **b == b'\n')
        .nth(usize::try_from(lines - 1).ok()?)
        .map(|(at, _)| at as u64 + 1)
}

/// Refuses when Codex here holds a rollout of the conversation's threads
/// that does not go in the same place, archived or not, or indexes the
/// thread in another file than the one it goes in, which after a take-back
/// on the other machine is an older carried rollout of the thread.
fn check_here(
    root: &Path,
    id: &str,
    ids: &HashSet<String>,
    files: &[Placeable],
    leaf: &RelativePath,
) -> Result<(), Error> {
    let threads: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let coming: HashSet<String> = files
        .iter()
        .map(|(path, _)| path.as_str().to_lowercase())
        .collect();
    for here in rollouts_of(root, &threads)? {
        if coming.contains(&here.as_str().to_lowercase()) {
            continue;
        }
        if here.as_str().starts_with("archived_sessions/") {
            return Err(Error::Conflict(format!(
                "Codex has archived part of this conversation here: {here}. Unarchive it in Codex first."
            )));
        }
        let name = here.as_str().rsplit('/').next().unwrap_or_default();
        if coming.contains(&format!("archived_sessions/{name}").to_lowercase()) {
            return Err(Error::Conflict(format!(
                "Codex has archived an earlier part of this conversation on the other machine: {name}. Unarchive it in Codex there first."
            )));
        }
        return Err(Error::Conflict(format!(
            "The copy here has a part this conversation lacks: {here}"
        )));
    }
    if let Some(indexed) = crate::codex::rollout_path(root, id) {
        if !same_file(root, leaf, &indexed) {
            // Every other carried rollout of the thread is older than the
            // leaf: Codex here resumes from before a take-back made there.
            let taken_back = files.iter().any(|(path, _)| {
                rollout_at(path).is_some_and(|r| r.id == id) && same_file(root, path, &indexed)
            });
            if taken_back {
                return Err(Error::Conflict(
                    "A message was taken back in this conversation on the other machine, which Codex here cannot follow yet. Fork it in Codex there and continue the fork."
                        .into(),
                ));
            }
            return Err(Error::Conflict(
                "Codex here keeps this conversation in another file".into(),
            ));
        }
    }
    Ok(())
}

/// Whether the path Codex's index names is `relative` under the home,
/// whether or not either is written with its links resolved.
fn same_file(root: &Path, relative: &RelativePath, indexed: &Path) -> bool {
    let plain = relative.join_under(root);
    let resolved = dunce::canonicalize(root)
        .map(|root| relative.join_under(&root))
        .unwrap_or_else(|_| plain.clone());
    let indexed_resolved = dunce::canonicalize(indexed).unwrap_or_else(|_| indexed.to_path_buf());
    [plain, resolved]
        .iter()
        .any(|path| path == indexed || *path == indexed_resolved)
}

/// Rewrites, in a rollout, the paths Codex restores a thread's folder,
/// workspace and permissions from, and the folders and files of the
/// commands and views it shows. What the model was told and what tools
/// said stay as they were; `world_state` stays too, so Codex tells the
/// model of the new folder by its own comparison on the next turn.
fn rewrite(bytes: &[u8], map: &PathMap) -> Vec<u8> {
    rewrite_lines(bytes, map, &eligible)
}

const ENTRY: [&str; 2] = ["path", "path"];

fn eligible(value: &Value, steps: &[Step]) -> bool {
    let [payload, rest @ ..] = steps else {
        return false;
    };
    if !payload.is("payload") {
        return false;
    }
    let entries = |prefix: &[&str]| {
        let mut keys = prefix.to_vec();
        keys.extend(["entries", "[]"]);
        keys.extend(ENTRY);
        at(rest, &keys)
    };
    let kind = value["type"].as_str().unwrap_or_default();
    let event = value["payload"]["type"].as_str().unwrap_or_default();
    match (kind, event) {
        ("session_meta", _) => {
            at(rest, &["cwd"])
                || at(rest, &["runtime_workspace_roots", "[]"])
                || at(
                    rest,
                    &["selected_capability_roots", "[]", "location", "path"],
                )
        }
        ("turn_context", _) => {
            at(rest, &["cwd"])
                || at(rest, &["sandbox_policy", "writable_roots", "[]"])
                || entries(&["file_system_sandbox_policy"])
                || entries(&["permission_profile", "file_system"])
        }
        ("event_msg", "thread_settings_applied") => {
            at(rest, &["thread_settings", "cwd"])
                || at(rest, &["thread_settings", "runtime_workspace_roots", "[]"])
                || entries(&["thread_settings", "permission_profile", "file_system"])
        }
        ("event_msg", "item_completed") => {
            at(rest, &["item", "cwd"]) || at(rest, &["item", "path"])
        }
        ("response_item", "local_shell_call") => at(rest, &["action", "working_directory"]),
        _ => false,
    }
}

#[cfg(test)]
#[path = "codex_place_tests.rs"]
mod tests;
