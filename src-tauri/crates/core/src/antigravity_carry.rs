//! Antigravity CLI's conversations, carried to another machine and placed
//! there.
//!
//! A conversation is its database, `conversations/<id>.db`, and its brain
//! folder, `brain/<id>/`, under Antigravity CLI's own folder in the home.
//! The database is a SQLite file in WAL mode that Antigravity CLI rewrites
//! in pages, so it is taken out as a closed snapshot made from a read of
//! it and is replaced whole when it changes. The brain folder's transcripts
//! only grow; its other files are replaced when they change. Its notes,
//! settings saved with it, and any conversation of a subagent it started
//! are not carried.
//!
//! Placing writes the brain files first and publishes the database last,
//! by a rename from a staging folder, while Antigravity CLI is not running
//! under that home. Antigravity CLI then enters the conversation in its
//! index by itself, under the same id and with its history, the next time
//! it starts there; Chord writes nothing into its index.
//!
//! Antigravity CLI keeps a conversation bound to the folder it was started
//! in, and its shell runs there whatever folder it is resumed in. So a
//! conversation is placed only where it goes on in that same folder: the
//! handle carries the folder, and [`Carry::goes_on_in`] and placing both
//! refuse any other.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::{json, Value};

use crate::adapter::Harness;
use crate::antigravity::{Antigravity, ANTIGRAVITY_HARNESS};
use crate::antigravity_index::{binding, Binding, CLI_DIR};
use crate::carry::*;
use crate::carry_files::{self, Layout, Placeable, MAX_FILES};
use crate::transcripts::forms;

/// The version of the conversation database's layout Chord has placed:
/// its `user_version`.
pub(crate) const CONVERSATION_LAYOUT: i64 = 1;
/// The deepest a brain folder is walked.
const MAX_DEPTH: usize = 32;
/// The names a running Antigravity CLI has among the processes: its
/// executable, and the command that starts it.
const PROCESS_NAMES: [&str; 2] = ["antigravity", "agy"];

/// The conversation id and the folder it is bound to, which an Antigravity
/// CLI conversation handle holds, checked: its ids are UUIDs, written lower
/// case.
pub(crate) fn handle(conversation: &Conversation) -> Result<(&str, Option<&str>), Error> {
    let id = conversation
        .data()
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if conversation.version() != 1 || !is_id(id) {
        return Err(Error::InvalidPath {
            path: id.into(),
            reason: "invalid Antigravity CLI conversation".into(),
        });
    }
    let folder = conversation.data().get("folder").and_then(Value::as_str);
    Ok((id, folder))
}

/// The handle of the conversation `id`, bound to `folder`, kept as
/// Antigravity CLI recorded it. Its links are resolved only where it is
/// compared, on the machine comparing it, since a link on one machine says
/// nothing of the folder on another.
pub(crate) fn conversation_of(id: &str, folder: Option<&Path>) -> Result<Conversation, Error> {
    let folder = folder.map(|folder| folder.to_string_lossy().into_owned());
    let conversation = Conversation::new(1, json!({ "id": id, "folder": folder }));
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

/// The conversation's database, under the harness's folder.
fn database(id: &str) -> Result<RelativePath, Error> {
    RelativePath::new(format!("{CLI_DIR}/conversations/{id}.db"))
}

/// The start every path of the conversation's brain folder has.
fn brain(id: &str) -> String {
    format!("{CLI_DIR}/brain/{id}/")
}

/// Why a conversation does not go on in `here`, in the words the card uses
/// for a harness that cannot carry one.
fn not_here(bound: Option<&str>, here: &Path) -> String {
    let name = &ANTIGRAVITY_HARNESS.name;
    match bound {
        Some(bound) => format!(
            "{name} cannot carry this conversation to another machine: it keeps working in {bound}, and here it would go on in {}. Go on from its notes instead.",
            here.display()
        ),
        None => format!(
            "{name} cannot carry this conversation to another machine: it is bound to no folder. Go on from its notes instead."
        ),
    }
}

/// Whether the folder the conversation is bound to is `here`, links
/// resolved on this machine either way round.
fn same_folder(bound: &str, here: &Path) -> bool {
    let bound = forms(Path::new(bound));
    forms(here).iter().any(|form| bound.contains(form))
}

/// Where Antigravity CLI keeps a conversation's files.
pub(crate) struct Agy;

impl Layout for Agy {
    const NAME: &'static str = "Antigravity CLI";

    /// The conversation's database, published last.
    fn primary(
        conversation: &Conversation,
        paths: &[&RelativePath],
    ) -> Result<Option<RelativePath>, Error> {
        let database = database(handle(conversation)?.0)?;
        Ok(paths
            .iter()
            .find(|path| ***path == database)
            .cloned()
            .cloned())
    }

    /// Inside Antigravity CLI's own folder, beside the folders it reads
    /// conversations from.
    fn stage(conversation: &Conversation) -> Result<(Option<RelativePath>, String), Error> {
        Ok((
            Some(RelativePath::new(CLI_DIR)?),
            format!(".chord-place-{}", handle(conversation)?.0),
        ))
    }

    fn owns(conversation: &Conversation, path: &RelativePath) -> bool {
        let Ok((id, _)) = handle(conversation) else {
            return false;
        };
        database(id).is_ok_and(|database| *path == database)
            || path.as_str().starts_with(&brain(id))
    }

    fn replaces(path: &RelativePath) -> bool {
        let path = path.as_str();
        path.starts_with(&format!("{CLI_DIR}/conversations/"))
            || path.starts_with(&format!("{CLI_DIR}/brain/"))
    }
}

/// Why this machine is not ready to have the conversation `id` placed, read
/// without writing anything: Antigravity CLI runs under this home, a copy
/// here was not closed or cannot be read as this conversation, or, with
/// `carried_steps` known, a copy here is as new as the carried one or
/// newer. `carried_steps` is the carried conversation's last step, None
/// where it has none.
fn not_ready(
    ctx: &CarryCtx,
    id: &str,
    carried_steps: Option<Option<i64>>,
    running: &dyn Running,
) -> Result<(), Error> {
    let product = &ANTIGRAVITY_HARNESS.product;
    if running.under(home_of(ctx.account_dir)) {
        return Err(Error::Failed(format!(
            "Quit {product} on this machine first, its sessions in Chord included. Chord places a conversation only while {product} is not running here."
        )));
    }
    let database = database(id)?;
    let here = database.join_under(ctx.account_dir);
    for sidecar in ["-wal", "-shm"] {
        let mut path = here.clone().into_os_string();
        path.push(sidecar);
        if Path::new(&path).exists() {
            return Err(Error::Conflict(format!(
                "{product} did not close this conversation cleanly here. Resume it once in {product} and quit, then continue."
            )));
        }
    }
    match open_regular_under(ctx.account_dir, &database) {
        Ok(_) => {
            let local = crate::foreign_db::open_read_only(&here)
                .ok_or_else(|| Error::Failed("The conversation here could not be read".into()))?;
            let local = read_database(&local, id).map_err(|_| {
                Error::Conflict(format!(
                    "This machine has a copy of this conversation that has gone its own way. Remove it from {product} here to continue."
                ))
            })?;
            if carried_steps.is_some_and(|carried| local.last_step >= carried) {
                return Err(Error::Conflict(format!(
                    "This machine has a copy of this conversation as new as the one carried, or newer. Resume it here in {product} instead."
                )));
            }
            Ok(())
        }
        Err(Error::NotFound(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Whether Antigravity CLI runs under a home, as placing asks before it
/// writes anything.
pub(crate) trait Running {
    fn under(&self, home: &Path) -> bool;
}

/// The processes of this machine, read when asked.
pub(crate) struct Processes;

impl Running for Processes {
    /// A process of this user named as Antigravity CLI runs is taken to run
    /// under `home` unless its environment names another home. One whose
    /// environment cannot be read is taken to run under it.
    fn under(&self, home: &Path) -> bool {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let Ok(mut system) = System::new() else {
            return true;
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_environ(UpdateKind::Always)
                .with_user(UpdateKind::Always),
        );
        let me = sysinfo::get_current_pid()
            .ok()
            .and_then(|pid| system.process(pid))
            .and_then(|me| me.user_id().cloned());
        system.processes().values().any(|process| {
            (me.is_none() || process.user_id() == me.as_ref())
                && runs_under(&process.name().to_string_lossy(), process.environ(), home)
        })
    }
}

/// Whether a process of this name and environment is Antigravity CLI
/// running under `home`: it is taken to, unless its environment names
/// another home.
fn runs_under(name: &str, environ: &[std::ffi::OsString], home: &Path) -> bool {
    let name = name.strip_suffix(".exe").unwrap_or(name);
    if !PROCESS_NAMES
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
    {
        return false;
    }
    let home_key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let named = environ.iter().find_map(|entry| {
        let entry = entry.to_string_lossy();
        let (key, value) = entry.split_once('=')?;
        key.eq_ignore_ascii_case(home_key)
            .then(|| PathBuf::from(value))
    });
    let homes = forms(home);
    named.is_none_or(|named| forms(&named).iter().any(|form| homes.contains(form)))
}

/// The home Antigravity CLI runs under for the account whose folder is
/// `account_dir`, its `.gemini` folder.
fn home_of(account_dir: &Path) -> &Path {
    account_dir.parent().unwrap_or(account_dir)
}

/// A scratch folder of the core's own for snapshots of databases, outside
/// the harness's folders, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(state_dir: &Path) -> Result<Self, Error> {
        let path = state_dir
            .join("carry")
            .join(format!(".agy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).map_err(|e| Error::io("make a scratch folder", e))?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a conversation database says of itself once checked: its last
/// step, None where it has none.
struct Database {
    last_step: Option<i64>,
}

/// Reads a conversation database, refusing a layout Chord has not placed
/// or one that holds another conversation.
fn read_database(connection: &Connection, id: &str) -> Result<Database, Error> {
    let layout: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| Error::Failed(format!("The conversation could not be read: {e}")))?;
    if layout != CONVERSATION_LAYOUT {
        return Err(Error::Incompatible(format!(
            "Antigravity CLI keeps this conversation in a form Chord does not know yet (layout {layout}). Update Chord to continue it."
        )));
    }
    let holds: Option<String> = connection
        .query_row(
            "SELECT cascade_id FROM trajectory_meta LIMIT 1",
            [],
            |row| row.get(0),
        )
        .map_err(|_| Error::Failed("The conversation's database names no conversation".into()))?;
    if holds.as_deref() != Some(id) {
        return Err(Error::Failed(
            "The conversation's database holds another conversation".into(),
        ));
    }
    let last_step = connection
        .query_row("SELECT max(idx) FROM steps", [], |row| row.get(0))
        .map_err(|e| Error::Failed(format!("The conversation could not be read: {e}")))?;
    Ok(Database { last_step })
}

/// A closed copy of the database at `path`, made from one read of it, in
/// WAL mode as Antigravity CLI keeps it.
fn snapshot(path: &Path, id: &str, state_dir: &Path) -> Result<Vec<u8>, Error> {
    let connection = crate::foreign_db::open_read_only(path)
        .ok_or_else(|| Error::NotFound(format!("Antigravity CLI has no conversation {id} here")))?;
    connection
        .busy_timeout(std::time::Duration::from_secs(2))
        .map_err(|e| Error::Failed(e.to_string()))?;
    read_database(&connection, id)?;
    let scratch = Scratch::new(state_dir)?;
    let copy = scratch.0.join("conversation.db");
    connection
        .execute("VACUUM INTO ?1", [copy.to_string_lossy()])
        .map_err(|e| Error::Failed(format!("The conversation could not be copied: {e}")))?;
    drop(connection);
    let copied = Connection::open(&copy).map_err(|e| Error::Failed(e.to_string()))?;
    copied
        .query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
        .map_err(|e| Error::Failed(e.to_string()))?;
    copied
        .close()
        .map_err(|(_, e)| Error::Failed(e.to_string()))?;
    std::fs::read(&copy).map_err(|e| Error::io("read the conversation's copy", e))
}

/// Reads a carried database's bytes, from a copy in a scratch folder.
fn carried_database(bytes: &[u8], id: &str, state_dir: &Path) -> Result<Database, Error> {
    let scratch = Scratch::new(state_dir)?;
    let copy = scratch.0.join("carried.db");
    std::fs::write(&copy, bytes).map_err(|e| Error::io("copy the carried conversation", e))?;
    let connection = Connection::open(&copy).map_err(|e| {
        Error::Malformed(format!("The carried conversation could not be read: {e}"))
    })?;
    let checked: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|e| {
            Error::Malformed(format!("The carried conversation could not be read: {e}"))
        })?;
    if checked != "ok" {
        return Err(Error::Malformed(
            "The carried conversation's database is damaged".into(),
        ));
    }
    read_database(&connection, id).map_err(|error| match error {
        Error::Failed(why) => Error::Malformed(why),
        error => error,
    })
}

/// The brain folder's files, by their paths under the harness's folder,
/// never through a link. Links, other special files and names that cannot
/// be carried are left out.
fn brain_files(root: &Path, id: &str) -> Result<Vec<RelativePath>, Error> {
    let mut found = Vec::new();
    let mut next = vec![(root.join(CLI_DIR).join("brain").join(id), brain(id), 0)];
    while let Some((folder, relative, depth)) = next.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(Error::io("list the conversation's files", e)),
        };
        for entry in entries {
            let entry = entry.map_err(|e| Error::io("list the conversation's files", e))?;
            let kind = entry
                .file_type()
                .map_err(|e| Error::io("list the conversation's files", e))?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Ok(path) = RelativePath::new(format!("{relative}{name}")) else {
                continue;
            };
            if kind.is_dir() {
                next.push((entry.path(), format!("{path}/"), depth + 1));
            } else if kind.is_file() {
                if found.len() >= MAX_FILES {
                    return Err(Error::Failed(
                        "This conversation has too many files to carry".into(),
                    ));
                }
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Whether a brain file only grows: a transcript under its logs.
fn grows(path: &RelativePath) -> bool {
    path.as_str().contains("/.system_generated/logs/") && path.as_str().ends_with(".jsonl")
}

impl Carry for Antigravity {
    /// The folder the conversation is bound to is the first its row in the
    /// index names, or, before Antigravity CLI has indexed it, the folder
    /// it ran in.
    fn conversation(
        &self,
        ctx: &CarryCtx,
        session: &str,
        folder: &Path,
    ) -> Result<Conversation, Error> {
        conversation_of(session, None)?;
        open_regular_under(ctx.account_dir, &database(session)?)?;
        if crate::antigravity_index::conversations_kept(ctx.account_dir)
            && crate::antigravity_index::transcript_path(ctx.account_dir, session)
                .is_some_and(|path| !path.is_file())
        {
            return Err(Error::NotFound(
                "The conversation has no readable log.".into(),
            ));
        }
        match binding(ctx.account_dir, session).map_err(Error::Failed)? {
            Binding::Folder(bound) => conversation_of(session, Some(&bound)),
            Binding::Unindexed => conversation_of(session, Some(folder)),
            Binding::Unbound => conversation_of(session, None),
        }
    }

    fn version(&self, ctx: &CarryCtx) -> Result<Version, Error> {
        let binary = self
            .detect(ctx.vars)
            .ok_or_else(|| Error::Unavailable("Antigravity CLI is not installed".into()))?;
        ctx.version_of(&binary)
            .ok_or_else(|| Error::Unavailable("Antigravity CLI's version could not be read".into()))
    }

    /// Placing has been seen to work only between equal versions, so any
    /// other warns. A version below the oldest Chord runs, or one that
    /// cannot be read, is refused.
    fn can_place(&self, from: &Version, here: &Version) -> CanPlace {
        use crate::version::numbers;
        let product = &ANTIGRAVITY_HARNESS.product;
        let (Some(from_numbers), Some(here_numbers)) =
            (numbers(&from.release), numbers(&here.release))
        else {
            if from == here {
                return CanPlace::Yes;
            }
            return CanPlace::No(format!(
                "Chord cannot tell whether {product} {here} here reads a conversation from {product} {from}."
            ));
        };
        if let Some(oldest) = ANTIGRAVITY_HARNESS.setup.oldest {
            if here_numbers < oldest {
                return CanPlace::No(format!(
                    "{product} here is {}. Update it to {}.{}.{} or later to continue this conversation.",
                    here.release, oldest.0, oldest.1, oldest.2
                ));
            }
        }
        if from_numbers > here_numbers {
            return CanPlace::Warn(format!(
                "This conversation last ran under {product} {}, and this machine has {}. Update {product} here if it does not resume cleanly.",
                from.release, here.release
            ));
        }
        if from_numbers < here_numbers {
            return CanPlace::Warn(format!(
                "This conversation last ran under {product} {}, and this machine has {}. It may not resume cleanly.",
                from.release, here.release
            ));
        }
        CanPlace::Yes
    }

    fn goes_on_in(&self, conversation: &Conversation, folder: &Path) -> Result<(), String> {
        let (_, bound) = handle(conversation).map_err(|e| e.to_string())?;
        match bound {
            Some(bound) if same_folder(bound, folder) => Ok(()),
            bound => Err(not_here(bound, folder)),
        }
    }

    /// Weighs a copy here against the carried one only where no earlier
    /// placing of it waits to be undone, since placing undoes that first.
    fn ready_here(
        &self,
        ctx: &CarryCtx,
        conversation: &Conversation,
        carried: Option<&Carried>,
    ) -> Result<(), String> {
        ready_here(ctx, conversation, carried, &Processes)
    }

    fn take_out(&self, ctx: &CarryCtx, conversation: &Conversation) -> Result<TakenOut, Error> {
        let (id, _) = handle(conversation)?;
        let database = database(id)?;
        open_regular_under(ctx.account_dir, &database)?;
        let bytes = snapshot(&database.join_under(ctx.account_dir), id, ctx.state_dir)?;
        let mut entries = vec![Entry {
            path: database,
            growth: Growth::Replace,
            content: Content::Bytes(bytes),
        }];
        for path in brain_files(ctx.account_dir, id)? {
            entries.push(Entry {
                growth: if grows(&path) {
                    Growth::Append
                } else {
                    Growth::Replace
                },
                path,
                content: Content::File,
            });
        }
        Ok(TakenOut {
            root: ctx.account_dir.to_path_buf(),
            entries,
        })
    }

    fn place(
        &self,
        ctx: &CarryCtx,
        carried: &Carried,
        from: &Origin,
        to: &Target,
        record_receipt: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
    ) -> Result<Placed, Error> {
        place(ctx, carried, from, to, record_receipt, &Processes)
    }

    fn unplace(&self, ctx: &CarryCtx, receipt: &Receipt) -> Result<(), Error> {
        let _guard = carry_files::lock();
        carry_files::unplace::<Agy>(ctx, receipt)
    }

    fn keep(&self, ctx: &CarryCtx, placed: &Placed) -> Result<(), Error> {
        let _guard = carry_files::lock();
        carry_files::keep::<Agy>(ctx, placed)
    }

    /// The same conversation bound to the same folder, its links resolved
    /// on this machine: the folder may be spelt one way where it was
    /// carried from and another here.
    fn same_conversation(&self, one: &Conversation, other: &Conversation) -> bool {
        match (handle(one), handle(other)) {
            (Ok((id, Some(a))), Ok((other_id, Some(b)))) => {
                id == other_id && same_folder(a, Path::new(b))
            }
            _ => one == other,
        }
    }
}

/// [`Carry::ready_here`] for Antigravity CLI, with the running processes
/// read through `running`.
pub(crate) fn ready_here(
    ctx: &CarryCtx,
    conversation: &Conversation,
    carried: Option<&Carried>,
    running: &dyn Running,
) -> Result<(), String> {
    let (id, _) = handle(conversation).map_err(|e| e.to_string())?;
    // With no account folder here, no placing into it waits to be undone.
    let held = ctx.account_dir.exists()
        && carry_files::read_journal::<Agy>(ctx, conversation)
            .map_err(|e| e.to_string())?
            .is_some();
    let carried_steps = match carried.filter(|_| !held) {
        None => None,
        Some(carried) => {
            let database = database(id).map_err(|e| e.to_string())?;
            let incoming = carried
                .files
                .iter()
                .find(|file| file.path == database)
                .ok_or_else(|| format!("The conversation {id} came without its database"))?;
            Some(
                carried_database(&incoming.bytes, id, ctx.state_dir)
                    .map_err(|e| e.to_string())?
                    .last_step,
            )
        }
    };
    not_ready(ctx, id, carried_steps, running).map_err(|e| e.to_string())
}

/// Places a carried conversation, refusing before anything is written when
/// it would go on in another folder than the one it is bound to, when
/// Antigravity CLI runs under this home, and when the conversation here is
/// newer than the carried one or not closed cleanly.
pub(crate) fn place(
    ctx: &CarryCtx,
    carried: &Carried,
    _from: &Origin,
    to: &Target,
    record: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
    running: &dyn Running,
) -> Result<Placed, Error> {
    let _guard = carry_files::lock();
    let (id, bound) = handle(&carried.conversation)?;
    if !bound.is_some_and(|bound| same_folder(bound, &to.folder)) {
        return Err(Error::NotHere(not_here(bound, &to.folder)));
    }
    let conversation = carried.conversation.clone();
    let database = database(id)?;
    let files = target_files(carried, id, &database)?;
    let incoming = &files
        .iter()
        .find(|(path, _)| *path == database)
        .expect("the database is among the files")
        .1;
    let carried_steps = carried_database(incoming, id, ctx.state_dir)?.last_step;

    // Asked before recovery, which writes, so a running Antigravity CLI is
    // refused untouched; asked again after it, of what it left.
    not_ready(ctx, id, None, running)?;
    std::fs::create_dir_all(ctx.account_dir.join(CLI_DIR))
        .map_err(|e| Error::io("create Antigravity CLI's folder", e))?;
    // A changed file left by recovery is judged by the comparisons below.
    match carry_files::recover::<Agy>(ctx, &conversation) {
        Ok(()) | Err(Error::Conflict(_)) => {}
        Err(e) => return Err(e),
    }
    not_ready(ctx, id, Some(carried_steps), running)?;
    let receipt =
        carry_files::place_files::<Agy>(ctx, &conversation, files, &database, record, &mut || {
            Ok(())
        })?;
    Ok(Placed {
        conversation,
        session: id.to_string(),
        receipt,
    })
}

/// The carried files as they go here, unchanged: the database's paths are
/// inside its own serialised state, and the conversation goes on in the
/// folder it was bound to, so no path differs. Refuses a path that is not
/// this conversation's, and a conversation with no database, before
/// anything is written.
fn target_files(
    carried: &Carried,
    id: &str,
    database: &RelativePath,
) -> Result<Vec<Placeable>, Error> {
    carried.check_unique_paths()?;
    if carried.files.len() > MAX_FILES {
        return Err(Error::Failed("Too many conversation files".into()));
    }
    let mut files = Vec::with_capacity(carried.files.len());
    for file in &carried.files {
        if !<Agy as Layout>::owns(&carried.conversation, &file.path) {
            return Err(Error::InvalidPath {
                path: file.path.to_string(),
                reason: "not a file of this Antigravity CLI conversation".into(),
            });
        }
        files.push((file.path.clone(), file.bytes.clone()));
    }
    if !files.iter().any(|(path, _)| path == database) {
        return Err(Error::Malformed(format!(
            "The conversation {id} came without its database"
        )));
    }
    Ok(files)
}

#[cfg(test)]
#[path = "antigravity_carry_tests.rs"]
pub(crate) mod tests;
