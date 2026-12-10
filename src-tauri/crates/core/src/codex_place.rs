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
//! are gone, which drops its index entry; Codex keeps nothing else of a
//! thread it never resumed.
//!
//! A thread already here with a rollout the carried conversation lacks, or
//! one Codex's index places in another file that is here and not among the
//! carried rollouts, is refused untouched.
//!
//! A thread whose message was taken back on the other machine comes with a
//! newer rollout than the one Codex's index here names, and Codex never
//! moves an existing entry to another file; an entry naming a rollout that
//! is gone while others of the thread are here is mended the same way.
//! Placing such a thread first has Codex delete it here, which removes its
//! rollouts, its entry and what Codex keeps of it apart from them, such as
//! its name, pins and logs; Chord writes the rollouts back as they were,
//! then places the conversation as usual, and Codex reads the thread
//! afresh from its newest rollout, so it lists only the turns that rollout
//! holds. Every check runs before the delete, and it is done only when the
//! user went on past [`costs`]'s warning of it. An undone placing does the
//! same once its own files are gone, so Codex's index names the rollout it
//! named before; what Codex kept apart from the rollouts stays lost.
//!
//! An entry naming a rollout that is gone, with no rollout of the thread
//! here, is a thread Codex cannot open; placing drops it, its name and pins
//! with it, without a warning.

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
        let mut server = Self::start(ctx, &std::env::temp_dir())?;
        let deleted = delete_in(&mut server, thread);
        // Codex may still be deleting after a late answer; once it has
        // ended, it removes nothing more.
        if deleted.is_err() {
            server.end();
        }
        deleted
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
    let cost = let_go_cost(
        ctx.account_dir,
        id,
        files.iter().map(|(path, _)| path),
        &leaf,
    );
    if cost.is_some_and(|cost| !to.agreed.iter().any(|agreed| agreed == cost)) {
        return Err(Error::Conflict(CHANGED.into()));
    }
    let let_go = cost.is_some();
    let forget_first = !let_go
        && crate::codex::rollout_path(ctx.account_dir, id).is_some_and(|indexed| !indexed.exists());
    check_here(
        ctx.account_dir,
        id,
        &ids,
        &files,
        &leaf,
        let_go || forget_first,
    )?;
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
    if let_go {
        // Every rollout of the thread here goes back as it was, and the
        // placing only appends to it.
        for (path, bytes) in &files {
            match read_regular_under(ctx.account_dir, path) {
                Ok(here) if !bytes.starts_with(&here) => {
                    return Err(Error::Conflict(format!(
                        "A different file is already here: {path}"
                    )))
                }
                Ok(_) | Err(Error::NotFound(_)) => {}
                Err(e) => return Err(e),
            }
        }
        let_go_of(ctx, id, register)?;
    } else if forget_first {
        register.forget(ctx, id)?;
    }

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
            if let_go {
                let _ = settle_index(ctx, id, register, &to.folder);
                if crate::codex::rollout_path(ctx.account_dir, id).is_none() {
                    let _ = register.register(ctx, id, &to.folder);
                }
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
        // Codex takes the thread's folder from its rollout; the folder it
        // runs in matters only for a project's own settings.
        settle_index(ctx, id, register, &std::env::temp_dir())?;
    }
    Ok(())
}

/// What placing a conversation here costs: a thread whose message was
/// taken back on the other machine, or whose entry in Codex's index names
/// a rollout that is gone, is let go of in Codex first.
pub(crate) fn costs(ctx: &CarryCtx, carried: &Carried) -> CanPlace {
    let Ok(id) = handle(&carried.conversation) else {
        return CanPlace::Yes;
    };
    let Ok((rollouts, leaf)) = targets(carried, id) else {
        return CanPlace::Yes;
    };
    match let_go_cost(ctx.account_dir, id, rollouts.keys(), &leaf) {
        Some(cost) => CanPlace::Warn(cost.into()),
        None => CanPlace::Yes,
    }
}

/// What the user is told before a thread taken back on the other machine
/// is let go of in Codex here.
pub(crate) const LET_GO: &str = "A message was taken back on the other machine. To continue here, Codex deletes its copy and reads the conversation again: what it kept for it here, such as its name, pins and logs, is lost, even if you undo, and it lists only the turns since the message taken back.";

/// What the user is told before a thread whose entry in Codex's index
/// names a rollout that is gone is let go of in Codex here.
pub(crate) const STALE: &str = "Codex here no longer finds the file it keeps this conversation in. To continue here, Codex deletes its copy and reads the conversation again: what it kept for it here, such as its name, pins and logs, is lost, even if you undo.";

/// Why a placing that would let go of the thread is refused when the user
/// was not told so before.
const CHANGED: &str = "Codex's copy of this conversation here is not as the card read it. Nothing was done; continue again to see what it costs now.";

/// What letting go of the thread in Codex costs, as the user is told it,
/// when placing these rollouts needs it.
fn let_go_cost<'a>(
    root: &Path,
    id: &str,
    paths: impl Iterator<Item = &'a RelativePath>,
    leaf: &RelativePath,
) -> Option<&'static str> {
    if taken_back(root, id, paths, leaf) {
        Some(LET_GO)
    } else if stale(root, id) {
        Some(STALE)
    } else {
        None
    }
}

/// Whether Codex here keeps the thread in one of the rollouts that come
/// with it other than its newest: a message was taken back in it on the
/// other machine since it left here.
fn taken_back<'a>(
    root: &Path,
    id: &str,
    mut paths: impl Iterator<Item = &'a RelativePath>,
    leaf: &RelativePath,
) -> bool {
    let Some(indexed) = crate::codex::rollout_path(root, id) else {
        return false;
    };
    indexed.is_file()
        && !same_file(root, leaf, &indexed)
        && paths.any(|path| {
            rollout_at(path).is_some_and(|r| r.id == id) && same_file(root, path, &indexed)
        })
}

/// Whether Codex's index names a rollout of the thread that is gone while
/// others of it are here, which letting go of the thread mends.
fn stale(root: &Path, id: &str) -> bool {
    crate::codex::rollout_path(root, id).is_some_and(|indexed| !indexed.exists())
        && rollouts_of(root, &HashSet::from([id])).is_ok_and(|here| !here.is_empty())
}

/// Has Codex delete the thread here, then writes its rollouts back as they
/// were, so Codex's index holds no entry for it until it is read again.
/// What Codex keeps of the thread apart from its rollouts goes with it.
fn let_go_of(ctx: &CarryCtx, id: &str, register: &dyn Register) -> Result<(), Error> {
    let root = ctx.account_dir;
    let kept = rollouts_of(root, &HashSet::from([id]))?
        .into_iter()
        .map(|path| Ok((read_regular_under(root, &path)?, path)))
        .collect::<Result<Vec<_>, Error>>()?;
    // Codex may have removed some rollouts before refusing.
    let forgotten = register.forget(ctx, id).map_err(|e| match e {
        // Codex 0.174.0 refuses with "forked history" when another thread
        // forks from this one.
        Error::Failed(why) if why.contains("forked history") => Error::Failed(
            "Codex here will not let go of its copy of this conversation, since another conversation here forks from it. Fork it in Codex on the other machine and continue the fork instead.".into(),
        ),
        e => e,
    });
    let written = write_back(root, &kept);
    match (forgotten, written) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), Ok(())) => Err(e),
        (_, Err(e)) => Err(Error::Failed(format!(
            "Codex deleted its copy of this conversation, and Chord could not write it back: {e}"
        ))),
    }
}

/// Writes each kept rollout that is not here back as it was.
fn write_back(root: &Path, kept: &[(Vec<u8>, RelativePath)]) -> Result<(), Error> {
    for (bytes, path) in kept {
        match read_regular_under(root, path) {
            Ok(_) => continue,
            Err(Error::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
        let (parent, name) = carry_files::parent(root, path, true)?;
        if let Err(e) = parent.create_file(&name, bytes) {
            let _ = parent.remove_file(&name);
            return Err(e);
        }
        parent.sync()?;
    }
    Ok(())
}

/// Mends an index entry naming a rollout of the thread that is gone: with
/// no rollout of the thread here, Codex forgets it; with some, Codex lets
/// go of the thread and reads it again from its newest rollout. An undone
/// placing leaves such an entry. Codex runs in `folder` to read it.
fn settle_index(
    ctx: &CarryCtx,
    id: &str,
    register: &dyn Register,
    folder: &Path,
) -> Result<(), Error> {
    if !crate::codex::rollout_path(ctx.account_dir, id).is_some_and(|indexed| !indexed.exists()) {
        return Ok(());
    }
    if rollouts_of(ctx.account_dir, &HashSet::from([id]))?.is_empty() {
        return register.forget(ctx, id);
    }
    let_go_of(ctx, id, register)?;
    register.register(ctx, id, folder)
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
    let (rollouts, leaf) = targets(carried, id)?;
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

/// Carried rollouts by where each goes here.
type Targets<'a> = BTreeMap<RelativePath, (Rollout<'a>, &'a CarriedFile)>;

/// The carried rollouts by where each goes here, in the dated folder Codex
/// files it in or in its archive, and where the thread's newest goes.
fn targets<'a>(carried: &'a Carried, id: &str) -> Result<(Targets<'a>, RelativePath), Error> {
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
    let mut rollouts: Targets<'_> = BTreeMap::new();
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
    Ok((rollouts, leaf))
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
/// that does not go in the same place, archived or not, or, unless the
/// placing mends Codex's index first, indexes the thread in another file
/// than the one it goes in.
fn check_here(
    root: &Path,
    id: &str,
    ids: &HashSet<String>,
    files: &[Placeable],
    leaf: &RelativePath,
    mended: bool,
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
    match crate::codex::rollout_path(root, id) {
        Some(indexed) if !mended && !same_file(root, leaf, &indexed) => Err(Error::Conflict(
            "Codex here keeps this conversation in another file".into(),
        )),
        _ => Ok(()),
    }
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
