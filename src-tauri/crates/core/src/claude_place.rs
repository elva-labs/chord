//! Placing a carried Claude Code conversation on this machine, and undoing
//! that placing.
//!
//! Claude Code transcripts only grow, so a placing only creates files or
//! appends to them through the shared placing of files that only grow. When
//! the conversation is already here, its primary transcript must be an
//! exact prefix of the carried one: the missing tail is appended and new
//! auxiliary files are created. An equal or longer local copy places
//! nothing, and any other local copy is refused as diverged.
//!
//! Created files are staged in a dot-named folder beside the transcript
//! inside Claude's own `projects/<folder>/`, the primary transcript moved in
//! last.
//!
//! New records use the resolved target folder, with the original drive spelling
//! retained on Windows when resolution yields an extended UNC path. A copy in
//! another project folder is refused, including one under an alias's name;
//! the caller must resolve that conflict before placing.

use std::collections::BTreeSet;
use std::path::Path;

use crate::carry::*;
use crate::carry_files::{self, rewrite_lines, Layout, Placeable, Step, MAX_FILES};
use crate::claude_carry::handle;

const MAX_DEPTH: usize = 64;

/// Where Claude Code keeps a conversation's files.
pub(crate) struct Claude;

impl Layout for Claude {
    const NAME: &'static str = "Claude Code";

    fn primary(
        conversation: &Conversation,
        _: &[&RelativePath],
    ) -> Result<Option<RelativePath>, Error> {
        Ok(Some(handle(conversation)?.2))
    }

    fn stage(conversation: &Conversation) -> Result<(Option<RelativePath>, String), Error> {
        let (id, folder, _) = handle(conversation)?;
        Ok((
            Some(RelativePath::new(format!("projects/{folder}"))?),
            format!(".chord-place-{id}"),
        ))
    }

    fn owns(conversation: &Conversation, path: &RelativePath) -> bool {
        handle(conversation).is_ok_and(|(id, folder, primary)| {
            path == &primary
                || path
                    .as_str()
                    .starts_with(&format!("projects/{folder}/{id}/"))
        })
    }
}

pub(crate) fn place(
    ctx: &CarryCtx,
    carried: &Carried,
    from: &Origin,
    to: &Target,
    record: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
) -> Result<Placed, Error> {
    let _guard = carry_files::lock();
    let (conversation, files) = target_files(carried, from, to)?;
    let (id, target_folder, primary) = handle(&conversation)?;
    std::fs::create_dir_all(ctx.account_dir)
        .map_err(|e| Error::io("create Claude Code's folder", e))?;
    check_other_folders(ctx.account_dir, id, target_folder)?;
    let names: BTreeSet<String> = files
        .iter()
        .map(|(path, _)| path.as_str().to_lowercase())
        .collect();

    // A changed file left by recovery is judged by the comparison below.
    match carry_files::recover::<Claude>(ctx, &conversation) {
        Ok(()) | Err(Error::Conflict(_)) => {}
        Err(e) => return Err(e),
    }

    let incoming = &files
        .iter()
        .find(|(path, _)| path == &primary)
        .expect("checked by target_files")
        .1;
    carry_files::compare_primary(ctx.account_dir, &primary, incoming)?;
    let auxiliary = RelativePath::new(format!("projects/{target_folder}/{id}"))?;
    match open_directory_under(ctx.account_dir, &auxiliary) {
        Ok(directory) => check_auxiliary(&directory, &auxiliary, &names, 0)?,
        Err(Error::NotFound(_)) => {}
        Err(e) => return Err(e),
    }

    let receipt = carry_files::place_files::<Claude>(
        ctx,
        &conversation,
        files,
        &primary,
        record,
        &mut || Ok(()),
    )?;
    let session = id.to_string();
    Ok(Placed {
        conversation,
        session,
        receipt,
    })
}

/// Undoes a placing that was not resumed. Only the receipt kept in the
/// state folder is acted on: once it is discarded after resuming, or when
/// another placing's receipt is kept, this undoes nothing, so a resumed
/// conversation is never unplaced.
pub(crate) fn unplace(ctx: &CarryCtx, receipt: &Receipt) -> Result<(), Error> {
    let _guard = carry_files::lock();
    carry_files::unplace::<Claude>(ctx, receipt)
}

#[cfg(test)]
fn checked(receipt: &Receipt) -> Result<carry_files::Placing, Error> {
    carry_files::checked::<Claude>(receipt)
}

/// The carried files mapped to this machine's folder for `to`, with their
/// paths rewritten, after checking every path belongs to the conversation.
fn target_files(
    carried: &Carried,
    from: &Origin,
    to: &Target,
) -> Result<(Conversation, Vec<Placeable>), Error> {
    carried.check_unique_paths()?;
    let (id, folder, primary) = handle(&carried.conversation)?;
    if carried.files.len() > MAX_FILES || !carried.files.iter().any(|f| f.path == primary) {
        return Err(Error::Failed("The conversation is incomplete".into()));
    }
    let target_folder = crate::claude_records::writing_name(&to.folder);
    let conversation = Conversation::new(1, serde_json::json!({"id": id, "folder": target_folder}));
    handle(&conversation)?;
    let map = PathMap::new(from, to);
    let prefix = format!("projects/{folder}/");
    let transcript = format!("{id}.jsonl");
    let auxiliary = format!("{id}/");
    let mut files = Vec::with_capacity(carried.files.len());
    for file in &carried.files {
        let name = file
            .path
            .as_str()
            .strip_prefix(&prefix)
            .filter(|name| *name == transcript || name.starts_with(&auxiliary))
            .ok_or_else(|| Error::InvalidPath {
                path: file.path.to_string(),
                reason: "file does not belong to this conversation".into(),
            })?;
        let path = RelativePath::new(format!("projects/{target_folder}/{name}"))?;
        let bytes = if name.ends_with(".jsonl") {
            rewrite(&file.bytes, &map)
        } else {
            file.bytes.clone()
        };
        files.push((path, bytes));
    }
    // A file cannot also be a parent directory, including on volumes that
    // fold case.
    let names: BTreeSet<String> = files
        .iter()
        .map(|(path, _)| path.as_str().to_lowercase())
        .collect();
    for name in &names {
        for (index, _) in name.match_indices('/') {
            if names.contains(&name[..index]) {
                return Err(Error::InvalidPath {
                    path: name.clone(),
                    reason: "a file is also a parent directory".into(),
                });
            }
        }
    }
    Ok((conversation, files))
}

/// Refuses when a transcript with this id is in another project folder here:
/// the conversation is already on this machine, and the caller places it
/// into the folder it is in.
fn check_other_folders(root: &Path, id: &str, target_folder: &str) -> Result<(), Error> {
    let projects = match std::fs::read_dir(root.join("projects")) {
        Ok(projects) => projects,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Error::io("list Claude Code's projects", e)),
    };
    for entry in projects.take(MAX_FILES) {
        let entry = entry.map_err(|e| Error::io("list Claude Code's projects", e))?;
        let Some(folder) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if same_folder(root, &folder, target_folder) {
            continue;
        }
        // Only looked at, never written, so a linked folder or transcript is
        // followed: a copy reached through a link is still a copy here.
        if std::fs::metadata(
            root.join("projects")
                .join(&folder)
                .join(format!("{id}.jsonl")),
        )
        .is_ok_and(|meta| meta.is_file())
        {
            return Err(Error::Conflict(format!(
                "This conversation is already here in another folder: projects/{folder}"
            )));
        }
    }
    Ok(())
}

/// Whether two names in `projects` are the same folder. On Unix the folders'
/// identities are compared, which holds on volumes that fold case and on
/// those that do not; Windows folds case.
fn same_folder(root: &Path, name: &str, target: &str) -> bool {
    if name == target {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let projects = root.join("projects");
        match (
            std::fs::metadata(projects.join(name)),
            std::fs::metadata(projects.join(target)),
        ) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        name.eq_ignore_ascii_case(target)
    }
}

/// Refuses when the conversation's auxiliary folder here holds a file the
/// carried conversation lacks.
fn check_auxiliary(
    directory: &Directory,
    path: &RelativePath,
    incoming: &BTreeSet<String>,
    depth: usize,
) -> Result<(), Error> {
    if depth > MAX_DEPTH {
        return Err(Error::Failed("The conversation folder is too deep".into()));
    }
    for (name, is_dir) in directory.entries(MAX_FILES)? {
        // Claude Code writes no dot-named files; Finder's `.DS_Store` is not
        // part of the conversation.
        if name.starts_with('.') {
            continue;
        }
        let child = RelativePath::new(format!("{path}/{name}"))?;
        if is_dir {
            check_auxiliary(&directory.child(&name)?, &child, incoming, depth + 1)?;
        } else if !incoming.contains(&child.as_str().to_lowercase()) {
            return Err(Error::Conflict(format!(
                "The copy here has a file this conversation lacks: {child}"
            )));
        }
    }
    Ok(())
}

/// Rewrites the paths in each entry's `cwd` and the inputs of each
/// `tool_use` block of `message.content` from the origin's to this
/// machine's.
fn rewrite(bytes: &[u8], map: &PathMap) -> Vec<u8> {
    rewrite_lines(bytes, map, &|value, steps| match steps {
        [cwd] => cwd.is("cwd"),
        [message, content, Step::Index(index), input, ..] => {
            message.is("message")
                && content.is("content")
                && input.is("input")
                && value["message"]["content"][*index]["type"] == "tool_use"
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write;

    use crate::carry_files::Change;
    use std::path::PathBuf;

    use super::*;
    use crate::scratch::Scratch;

    const ID: &str = "00000000-0000-4000-8000-000000000001";
    const FIRST: &str =
        "{\"type\":\"user\",\"cwd\":\"/Users/a/repo\",\"message\":{\"content\":\"hi\"}}\n";
    const SECOND: &str = "{\"message\":{\"content\":[{\"type\":\"tool_use\",\"input\":{\"file_path\":\"/Users/a/repo/src/x.rs\",\"note\":\"/Users/a/repo\"}}]},\"cwd\":\"/Users/a/repo\"}\n";
    const THIRD: &str =
        "{\"type\":\"user\",\"cwd\":\"/Users/a/repo\",\"message\":{\"content\":\"more\"}}\n";

    struct Machine {
        account: Scratch,
        state: Scratch,
        vars: HashMap<String, String>,
    }

    impl Machine {
        fn new() -> Self {
            Self {
                account: Scratch::new("claude-place-account"),
                state: Scratch::new("claude-place-state"),
                vars: HashMap::new(),
            }
        }

        fn ctx(&self) -> CarryCtx<'_> {
            CarryCtx {
                account_dir: &self.account,
                state_dir: &self.state,
                vars: &self.vars,
            }
        }

        fn folder(&self) -> PathBuf {
            self.account.join("projects").join("-work-repo")
        }

        fn primary(&self) -> PathBuf {
            self.folder().join(format!("{ID}.jsonl"))
        }

        fn subagent(&self) -> PathBuf {
            self.folder().join(ID).join("subagents/agent-one.jsonl")
        }

        fn stage(&self) -> PathBuf {
            self.folder().join(format!(".chord-place-{ID}"))
        }

        fn read(&self, path: PathBuf) -> String {
            std::fs::read_to_string(path).unwrap()
        }

        fn journal(&self) -> bool {
            self.state
                .join("carry")
                .read_dir()
                .is_ok_and(|mut d| d.next().is_some())
        }

        fn place(&self, carried: &Carried) -> Result<Placed, Error> {
            let mut recorded = Vec::new();
            let placed = place(&self.ctx(), carried, &origin(), &target(), &mut |r| {
                recorded.push(r.clone());
                Ok(())
            });
            if let Ok(placed) = &placed {
                assert_eq!(recorded, std::slice::from_ref(&placed.receipt));
            }
            placed
        }
    }

    #[cfg(unix)]
    #[test]
    fn review_placing_resolves_a_symlink_target() {
        let machine = Machine::new();
        let real = machine.state.join("real");
        let link = machine.state.join("link");
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mut to = target();
        to.folder = link;
        let (_, files) = target_files(&carried(FIRST, None), &origin(), &to).unwrap();
        let name = crate::claude_records::folder_name(&dunce::canonicalize(real).unwrap());
        assert!(files
            .iter()
            .all(|(path, _)| path.as_str().starts_with(&format!("projects/{name}/"))));
    }

    fn origin() -> Origin {
        Origin {
            project_root: "/Users/a/repo".into(),
            folder: "/Users/a/repo".into(),
            home: "/Users/a".into(),
            platform: Platform::Linux,
        }
    }

    fn target() -> Target {
        Target {
            project_root: "/work/repo".into(),
            folder: "/work/repo".into(),
            home: "/home/b".into(),
            platform: Platform::Linux,
            agreed: Vec::new(),
        }
    }

    fn carried(transcript: &str, subagent: Option<&str>) -> Carried {
        let folder = "projects/-Users-a-repo";
        let mut files = vec![CarriedFile {
            path: RelativePath::new(format!("{folder}/{ID}.jsonl")).unwrap(),
            bytes: transcript.into(),
        }];
        if let Some(subagent) = subagent {
            files.push(CarriedFile {
                path: RelativePath::new(format!("{folder}/{ID}/subagents/agent-one.jsonl"))
                    .unwrap(),
                bytes: subagent.into(),
            });
        }
        Carried {
            conversation: Conversation::new(
                1,
                serde_json::json!({"id": ID, "folder": "-Users-a-repo"}),
            ),
            version: Version::new("2.1.0"),
            files,
        }
    }

    /// The text as placed on the target machine.
    fn here(text: &str) -> String {
        text.replace("/Users/a/repo", "/work/repo")
    }

    #[test]
    fn places_a_new_conversation_with_its_paths_rewritten_and_unplaces_it() {
        let machine = Machine::new();
        let incoming = format!("{FIRST}{SECOND}");
        let placed = machine.place(&carried(&incoming, Some(SECOND))).unwrap();
        assert_eq!(placed.session, ID);
        assert_eq!(
            placed.conversation.data(),
            &serde_json::json!({"id": ID, "folder": "-work-repo"})
        );
        // Only path values change; key order and every other byte stay.
        assert_eq!(machine.read(machine.primary()), here(&incoming));
        assert_eq!(machine.read(machine.subagent()), here(SECOND));
        assert!(!machine.stage().exists());
        assert!(machine.journal());
        let receipt = serde_json::to_string(&placed.receipt).unwrap();
        assert!(receipt.contains("created") && !receipt.contains("tool_use"));

        unplace(&machine.ctx(), &placed.receipt).unwrap();
        assert!(!machine.primary().exists());
        assert!(!machine.subagent().exists());
        assert!(!machine.journal());
        // Undoing again finds nothing to undo.
        unplace(&machine.ctx(), &placed.receipt).unwrap();
    }

    #[test]
    fn appends_the_missing_tail_to_a_prefix_copy_and_unplace_truncates_it() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        std::fs::write(machine.primary(), here(FIRST)).unwrap();
        let placed = machine
            .place(&carried(&format!("{FIRST}{SECOND}"), Some(THIRD)))
            .unwrap();
        assert_eq!(
            machine.read(machine.primary()),
            here(&format!("{FIRST}{SECOND}"))
        );
        assert_eq!(machine.read(machine.subagent()), here(THIRD));
        let data = placed.receipt.data().to_string();
        assert!(data.contains("appended"), "{data}");

        unplace(&machine.ctx(), &placed.receipt).unwrap();
        assert_eq!(machine.read(machine.primary()), here(FIRST));
        assert!(!machine.subagent().exists());
    }

    #[test]
    fn a_conversation_carried_there_and_back_extends_the_copy_it_came_from() {
        let home = Machine::new();
        let folder = home.account.join("projects/-Users-a-repo");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{ID}.jsonl")), FIRST).unwrap();
        let back = Carried {
            conversation: Conversation::new(
                1,
                serde_json::json!({"id": ID, "folder": "-work-repo"}),
            ),
            version: Version::new("2.1.0"),
            files: vec![CarriedFile {
                path: RelativePath::new(format!("projects/-work-repo/{ID}.jsonl")).unwrap(),
                bytes: here(&format!("{FIRST}{SECOND}")).into(),
            }],
        };
        let from = Origin {
            project_root: "/work/repo".into(),
            folder: "/work/repo".into(),
            home: "/home/b".into(),
            platform: Platform::Linux,
        };
        let to = Target {
            project_root: "/Users/a/repo".into(),
            folder: "/Users/a/repo".into(),
            home: "/Users/a".into(),
            platform: Platform::Linux,
            agreed: Vec::new(),
        };
        let placed = place(&home.ctx(), &back, &from, &to, &mut |_| Ok(())).unwrap();
        assert!(placed.receipt.data().to_string().contains("appended"));
        assert_eq!(
            std::fs::read_to_string(folder.join(format!("{ID}.jsonl"))).unwrap(),
            format!("{FIRST}{SECOND}")
        );
    }

    #[test]
    fn an_equal_or_newer_copy_here_places_nothing() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        for local in [here(FIRST), here(&format!("{FIRST}{SECOND}"))] {
            std::fs::write(machine.primary(), &local).unwrap();
            let error = machine.place(&carried(FIRST, Some(SECOND))).unwrap_err();
            assert_eq!(
                error,
                Error::Conflict("A newer or equal copy is here".into())
            );
            assert_eq!(machine.read(machine.primary()), local);
            assert!(!machine.subagent().exists());
            assert!(!machine.stage().exists());
            assert!(!machine.journal());
        }
    }

    #[test]
    fn a_diverged_copy_here_is_refused() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        std::fs::write(machine.primary(), here(THIRD)).unwrap();
        let error = machine
            .place(&carried(&format!("{FIRST}{SECOND}"), None))
            .unwrap_err();
        assert!(
            matches!(error, Error::Conflict(ref m) if m.contains("diverged")),
            "{error}"
        );
        assert_eq!(machine.read(machine.primary()), here(THIRD));
    }

    #[test]
    fn an_existing_different_file_at_a_target_is_refused_untouched() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.subagent().parent().unwrap()).unwrap();
        std::fs::write(machine.subagent(), "local\n").unwrap();
        let error = machine.place(&carried(FIRST, Some(SECOND))).unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error}");
        assert_eq!(machine.read(machine.subagent()), "local\n");
        assert!(!machine.primary().exists());
        assert!(!machine.stage().exists());
        assert!(!machine.journal());

        // A file the carried conversation lacks is refused the same way.
        std::fs::remove_file(machine.subagent()).unwrap();
        std::fs::write(machine.subagent().with_file_name("agent-two.jsonl"), "x\n").unwrap();
        assert!(matches!(
            machine.place(&carried(FIRST, Some(SECOND))),
            Err(Error::Conflict(_))
        ));
        assert!(!machine.primary().exists());
    }

    #[test]
    fn unplace_leaves_what_changed_since_placing() {
        let machine = Machine::new();
        let placed = machine.place(&carried(FIRST, Some(SECOND))).unwrap();
        std::fs::write(machine.subagent(), "edited\n").unwrap();
        let error = unplace(&machine.ctx(), &placed.receipt).unwrap_err();
        assert!(
            matches!(error, Error::Conflict(ref m) if m.contains("agent-one")),
            "{error}"
        );
        assert!(!machine.primary().exists());
        assert_eq!(machine.read(machine.subagent()), "edited\n");
        assert!(!machine.journal());

        // A primary transcript that grew means the conversation moved on:
        // nothing is removed, not even unchanged files beside it.
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        std::fs::write(machine.primary(), here(FIRST)).unwrap();
        let placed = machine
            .place(&carried(&format!("{FIRST}{SECOND}"), Some(SECOND)))
            .unwrap();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(machine.primary())
            .unwrap();
        file.write_all(here(THIRD).as_bytes()).unwrap();
        drop(file);
        let error = unplace(&machine.ctx(), &placed.receipt).unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error}");
        assert_eq!(
            machine.read(machine.primary()),
            here(&format!("{FIRST}{SECOND}{THIRD}"))
        );
        assert_eq!(machine.read(machine.subagent()), here(SECOND));
    }

    #[test]
    fn the_next_placing_recovers_a_leftover_staging_folder_and_receipt() {
        let machine = Machine::new();
        let placed = machine.place(&carried(FIRST, Some(SECOND))).unwrap();
        // As if interrupted before the primary transcript was moved in: its
        // staged copy is still there and the auxiliary file is in place.
        let index = checked(&placed.receipt)
            .unwrap()
            .files
            .iter()
            .position(|c| {
                c.path().as_str().ends_with(".jsonl") && !c.path().as_str().contains("subagents")
            })
            .unwrap();
        std::fs::create_dir_all(machine.stage()).unwrap();
        std::fs::rename(machine.primary(), machine.stage().join(index.to_string())).unwrap();
        assert!(machine.journal());

        let again = machine
            .place(&carried(&format!("{FIRST}{SECOND}"), Some(SECOND)))
            .unwrap();
        assert_eq!(
            machine.read(machine.primary()),
            here(&format!("{FIRST}{SECOND}"))
        );
        assert_eq!(machine.read(machine.subagent()), here(SECOND));
        assert!(!machine.stage().exists());
        assert!(checked(&again.receipt)
            .unwrap()
            .files
            .iter()
            .all(|c| matches!(c, Change::Created { .. })));

        // Unplacing with a leftover staging folder removes it too.
        std::fs::create_dir_all(machine.stage().join("deep")).unwrap();
        std::fs::write(machine.stage().join("deep/0"), "x").unwrap();
        unplace(&machine.ctx(), &again.receipt).unwrap();
        assert!(!machine.stage().exists());
        assert!(!machine.primary().exists());
        assert!(!machine.subagent().exists());
        assert!(!machine.journal());
    }

    #[test]
    fn a_resumed_placing_forgets_only_its_own_receipt() {
        let machine = Machine::new();
        let placed = machine.place(&carried(FIRST, None)).unwrap();
        let other = Placed {
            receipt: Receipt::new(1, serde_json::json!({})),
            ..placed.clone()
        };
        assert!(matches!(
            machine.ctx().discard_receipt(&other),
            Err(Error::Conflict(_))
        ));
        assert!(machine.journal());
        machine.ctx().discard_receipt(&placed).unwrap();
        assert!(!machine.journal());
        assert_eq!(machine.read(machine.primary()), here(FIRST));
    }

    #[test]
    fn a_failed_record_leaves_nothing_behind() {
        let machine = Machine::new();
        let error = place(
            &machine.ctx(),
            &carried(FIRST, Some(SECOND)),
            &origin(),
            &target(),
            &mut |_| Err(Error::Failed("no".into())),
        )
        .unwrap_err();
        assert_eq!(error, Error::Failed("no".into()));
        assert!(!machine.primary().exists());
        assert!(!machine.subagent().exists());
        assert!(!machine.stage().exists());
        assert!(!machine.journal());
    }

    #[test]
    fn foreign_paths_and_receipts_are_refused() {
        let machine = Machine::new();
        let mut foreign = carried(FIRST, None);
        foreign.files.push(CarriedFile {
            path: RelativePath::new("projects/-Users-a-repo/other.jsonl").unwrap(),
            bytes: b"{}\n".to_vec(),
        });
        assert!(matches!(
            machine.place(&foreign),
            Err(Error::InvalidPath { .. })
        ));
        assert!(!machine.folder().exists());
        let forged = Receipt::new(
            1,
            serde_json::json!({
                "conversation": {"version": 1, "data": {"id": ID, "folder": "-work-repo"}},
                "files": [{"kind": "created", "path": "projects/-work-repo/other.jsonl",
                           "size": 1, "sha256": "0".repeat(64)}],
            }),
        );
        assert!(unplace(&machine.ctx(), &forged).is_err());
    }

    fn place_recording(
        machine: &Machine,
        carried: &Carried,
        record: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
    ) -> Result<Placed, Error> {
        place(&machine.ctx(), carried, &origin(), &target(), record)
    }

    fn with_file(mut carried: Carried, name: &str, text: &str) -> Carried {
        carried.files.push(CarriedFile {
            path: RelativePath::new(format!("projects/-Users-a-repo/{ID}/subagents/{name}"))
                .unwrap(),
            bytes: text.into(),
        });
        carried
    }

    fn append(path: PathBuf, text: &str) {
        let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn a_placing_that_fails_at_the_primary_undoes_what_it_made() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.subagent().parent().unwrap()).unwrap();
        std::fs::write(machine.primary(), here(FIRST)).unwrap();
        std::fs::write(machine.subagent(), here(FIRST)).unwrap();
        let incoming = with_file(
            carried(
                &format!("{FIRST}{SECOND}"),
                Some(&format!("{FIRST}{SECOND}")),
            ),
            "agent-two.jsonl",
            SECOND,
        );
        // The session here goes on while the placing runs.
        let primary = machine.primary();
        let error = place_recording(&machine, &incoming, &mut |_| {
            append(primary.clone(), &here(THIRD));
            Ok(())
        })
        .unwrap_err();
        assert!(
            matches!(error, Error::Conflict(ref m) if m.contains("changed while placing")),
            "{error}"
        );
        assert_eq!(
            machine.read(machine.primary()),
            here(&format!("{FIRST}{THIRD}"))
        );
        assert_eq!(machine.read(machine.subagent()), here(FIRST));
        assert!(!machine
            .subagent()
            .with_file_name("agent-two.jsonl")
            .exists());
        assert!(!machine.stage().exists());
        assert!(!machine.journal());
    }

    #[test]
    fn a_target_that_appears_while_placing_is_never_replaced() {
        // The auxiliary file goes in before the primary transcript, so the
        // primary is never placed when the auxiliary file collides.
        let machine = Machine::new();
        let subagent = machine.subagent();
        let error = place_recording(&machine, &carried(FIRST, Some(SECOND)), &mut |_| {
            std::fs::create_dir_all(subagent.parent().unwrap()).unwrap();
            std::fs::write(&subagent, "theirs\n").unwrap();
            Ok(())
        })
        .unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error}");
        assert_eq!(machine.read(machine.subagent()), "theirs\n");
        assert!(!machine.primary().exists());
        assert!(!machine.stage().exists());
        assert!(!machine.journal());

        // A primary transcript that appears is kept, and the files placed
        // before it are taken out again.
        let machine = Machine::new();
        let primary = machine.primary();
        let error = place_recording(&machine, &carried(FIRST, Some(SECOND)), &mut |_| {
            std::fs::write(&primary, "theirs\n").unwrap();
            Ok(())
        })
        .unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error}");
        assert_eq!(machine.read(machine.primary()), "theirs\n");
        assert!(!machine.subagent().exists());
        assert!(!machine.stage().exists());
        assert!(!machine.journal());
    }

    #[cfg(unix)]
    #[test]
    fn linked_folders_and_files_are_refused_without_writing_through_them() {
        let link = |to: &Path, at: PathBuf| {
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(to, at).unwrap();
        };
        type Setup<'a> = &'a dyn Fn(&Machine, &Path);
        let setups: [Setup; 4] = [
            &|m, outside| link(outside, m.folder()),
            &|m, outside| link(outside, m.folder().join(ID)),
            &|m, outside| {
                std::fs::write(outside.join("file"), "outside\n").unwrap();
                link(&outside.join("file"), m.subagent());
            },
            &|m, outside| link(outside, m.stage()),
        ];
        for setup in setups {
            let machine = Machine::new();
            let outside = Scratch::new("claude-place-outside");
            setup(&machine, &outside);
            let before: Vec<_> = std::fs::read_dir(&outside)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect();
            assert!(machine.place(&carried(FIRST, Some(SECOND))).is_err());
            let after: Vec<_> = std::fs::read_dir(&outside)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect();
            assert_eq!(before, after);
            if let Some(file) = after.first() {
                assert_eq!(std::fs::read_to_string(file).unwrap(), "outside\n");
            }
            assert!(!machine.journal());
        }
    }

    #[test]
    fn unplace_leaves_an_appended_tail_of_the_same_length_that_differs() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        std::fs::write(machine.primary(), here(FIRST)).unwrap();
        let placed = machine
            .place(&carried(&format!("{FIRST}{THIRD}"), None))
            .unwrap();
        let changed = here(&format!("{FIRST}{}", THIRD.replace("more", "MORE")));
        std::fs::write(machine.primary(), &changed).unwrap();
        let error = unplace(&machine.ctx(), &placed.receipt).unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error}");
        assert_eq!(machine.read(machine.primary()), changed);
    }

    #[test]
    fn the_next_placing_recovers_an_interrupted_append_whole_or_partial() {
        // Whole: the leftover append is truncated and the new one made.
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        std::fs::write(machine.primary(), here(FIRST)).unwrap();
        machine
            .place(&carried(&format!("{FIRST}{SECOND}"), None))
            .unwrap();
        let all = format!("{FIRST}{SECOND}{THIRD}");
        let again = machine.place(&carried(&all, None)).unwrap();
        assert_eq!(machine.read(machine.primary()), here(&all));
        assert!(matches!(
            checked(&again.receipt).unwrap().files[..],
            [Change::Appended { before, .. }] if before == here(FIRST).len() as u64
        ));

        // Partial: the torn tail is left, and as a prefix of the carried
        // transcript it is completed.
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        std::fs::write(machine.primary(), here(FIRST)).unwrap();
        machine
            .place(&carried(&format!("{FIRST}{SECOND}"), None))
            .unwrap();
        let torn = here(FIRST).len() as u64 + 5;
        std::fs::OpenOptions::new()
            .write(true)
            .open(machine.primary())
            .unwrap()
            .set_len(torn)
            .unwrap();
        machine
            .place(&carried(&format!("{FIRST}{SECOND}"), None))
            .unwrap();
        assert_eq!(
            machine.read(machine.primary()),
            here(&format!("{FIRST}{SECOND}"))
        );
    }

    #[test]
    fn lines_that_do_not_parse_and_strings_outside_paths_are_copied_unchanged() {
        let machine = Machine::new();
        let surrogate = "{\"cwd\":\"/Users/a/repo\",\"text\":\"x\\ud83d\"}\n";
        let padding = "\0\0\0\0\n";
        let prose = "{\"cwd\":\"/Users/a/repo\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"/Users/a/repo\"},{\"type\":\"tool_use\",\"input\":{\"p\":\"/Users/a/repo\"}},{\"type\":\"tool_result\",\"content\":\"/Users/a/repo\"}]}}\n";
        let incoming = format!("{FIRST}{surrogate}{padding}{prose}{SECOND}");
        machine.place(&carried(&incoming, None)).unwrap();
        let placed_prose = "{\"cwd\":\"/work/repo\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"/Users/a/repo\"},{\"type\":\"tool_use\",\"input\":{\"p\":\"/work/repo\"}},{\"type\":\"tool_result\",\"content\":\"/Users/a/repo\"}]}}\n";
        assert_eq!(
            machine.read(machine.primary()),
            format!(
                "{}{surrogate}{padding}{placed_prose}{}",
                here(FIRST),
                here(SECOND)
            )
        );
    }

    #[test]
    fn the_same_conversation_in_another_project_folder_is_refused() {
        let machine = Machine::new();
        let elsewhere = machine.account.join("projects/-Users-a-repo");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join(format!("{ID}.jsonl")), FIRST).unwrap();
        let error = machine.place(&carried(FIRST, None)).unwrap_err();
        assert!(
            matches!(error, Error::Conflict(ref m) if m.contains("another folder")),
            "{error}"
        );
        assert!(!machine.folder().exists());
    }

    #[test]
    fn unplace_acts_only_on_the_receipt_kept_here() {
        // Discarded after resuming: nothing is undone.
        let machine = Machine::new();
        let placed = machine.place(&carried(FIRST, None)).unwrap();
        machine.ctx().discard_receipt(&placed).unwrap();
        unplace(&machine.ctx(), &placed.receipt).unwrap();
        assert_eq!(machine.read(machine.primary()), here(FIRST));

        // Another placing's receipt is kept: refused, nothing undone.
        let machine = Machine::new();
        let placed = machine.place(&carried(FIRST, None)).unwrap();
        let stale = Receipt::new(
            1,
            serde_json::json!({
                "conversation": placed.conversation,
                "files": [],
            }),
        );
        assert!(matches!(
            unplace(&machine.ctx(), &stale),
            Err(Error::Conflict(_))
        ));
        assert_eq!(machine.read(machine.primary()), here(FIRST));
        assert!(machine.journal());
    }

    #[test]
    fn a_file_moved_in_before_its_folder_sync_fails_is_undone() {
        struct Refusing;
        impl Drop for Refusing {
            fn drop(&mut self) {
                crate::carry::FAIL_SYNC.with(|fail| fail.set(false));
            }
        }
        let machine = Machine::new();
        let _refusing = Refusing;
        crate::carry::FAIL_SYNC.with(|fail| fail.set(true));
        let error = machine.place(&carried(FIRST, None)).unwrap_err();
        assert_eq!(error, Error::Io("sync refused for a test".into()));
        assert!(!machine.primary().exists());
        assert!(!machine.stage().exists());
        assert!(!machine.journal());
    }

    #[test]
    fn the_target_folder_named_in_another_case_is_not_another_folder() {
        let machine = Machine::new();
        let other_case = machine.account.join("projects/-WORK-REPO");
        std::fs::create_dir_all(&other_case).unwrap();
        std::fs::write(other_case.join(format!("{ID}.jsonl")), here(FIRST)).unwrap();
        let folds_case = machine.folder().exists();
        let placed = machine.place(&carried(&format!("{FIRST}{SECOND}"), None));
        if folds_case {
            placed.unwrap();
            assert_eq!(
                std::fs::read_to_string(other_case.join(format!("{ID}.jsonl"))).unwrap(),
                here(&format!("{FIRST}{SECOND}"))
            );
        } else {
            assert!(
                matches!(placed, Err(Error::Conflict(ref m)) if m.contains("another folder")),
                "{placed:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_reached_through_a_linked_project_folder_is_seen() {
        let machine = Machine::new();
        let outside = Scratch::new("claude-place-linked-project");
        std::fs::write(outside.join(format!("{ID}.jsonl")), FIRST).unwrap();
        std::fs::create_dir_all(machine.account.join("projects")).unwrap();
        std::os::unix::fs::symlink(&outside, machine.account.join("projects/-linked")).unwrap();
        let error = machine.place(&carried(FIRST, None)).unwrap_err();
        assert!(
            matches!(error, Error::Conflict(ref m) if m.contains("projects/-linked")),
            "{error}"
        );
        assert!(!machine.primary().exists());
    }
}
