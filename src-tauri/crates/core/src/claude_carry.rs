//! Claude Code's conversation files, scoped to one id in one cwd folder.

use std::path::Path;

use serde_json::json;

use crate::adapter::{ClaudeCode, Harness};
use crate::carry::*;

const MAX_FILES: usize = 10_000;

pub(crate) fn handle(conversation: &Conversation) -> Result<(&str, &str, RelativePath), Error> {
    let id = conversation
        .data()
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let folder = conversation
        .data()
        .get("folder")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if conversation.version() != 1
        || uuid::Uuid::parse_str(id).is_err()
        || id.len() != 36
        || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        || folder.is_empty()
        || !folder
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(Error::InvalidPath {
            path: id.into(),
            reason: "invalid Claude Code conversation".into(),
        });
    }
    Ok((
        id,
        folder,
        RelativePath::new(format!("projects/{folder}/{id}.jsonl"))?,
    ))
}

impl Carry for ClaudeCode {
    fn conversation(
        &self,
        ctx: &CarryCtx,
        session: &str,
        folder: &Path,
    ) -> Result<Conversation, Error> {
        let mut newest: Option<(
            Option<std::time::SystemTime>,
            std::path::PathBuf,
            Conversation,
        )> = None;
        for name in crate::claude_records::folder_names(folder) {
            let conversation = Conversation::new(1, json!({"id": session, "folder": name}));
            let (_, _, path) = handle(&conversation)?;
            let file = match open_regular_under(ctx.account_dir, &path) {
                Ok(file) => file,
                Err(Error::NotFound(_)) => continue,
                Err(error) => return Err(error),
            };
            let time = file
                .metadata()
                .map_err(|error| Error::io("read transcript metadata", error))?
                .modified()
                .ok();
            let path = path.join_under(ctx.account_dir);
            if newest.as_ref().is_none_or(|(newer, newer_path, _)| {
                crate::claude_records::copy_order(time, &path)
                    > crate::claude_records::copy_order(*newer, newer_path)
            }) {
                newest = Some((time, path, conversation));
            }
        }
        newest
            .map(|(_, _, conversation)| conversation)
            .ok_or_else(|| Error::NotFound(session.into()))
    }

    fn version(&self, ctx: &CarryCtx) -> Result<Version, Error> {
        let binary = self
            .detect(ctx.vars)
            .ok_or_else(|| Error::Unavailable("Claude Code is not installed".into()))?;
        ctx.version_of(&binary)
            .ok_or_else(|| Error::Unavailable("Claude Code's version could not be read".into()))
    }

    /// Claude Code reads the transcripts its older versions wrote, so only a
    /// conversation from a newer version, or a version that cannot be read,
    /// warns.
    fn can_place(&self, from: &Version, here: &Version) -> CanPlace {
        use crate::version::numbers;
        match (numbers(&from.release), numbers(&here.release)) {
            (Some(from), Some(here)) if from <= here => CanPlace::Yes,
            _ if from.release == here.release => CanPlace::Yes,
            _ => CanPlace::Warn(format!(
                "This conversation last ran under Claude Code {from}, and this machine has {here}. Update Claude Code here if it does not resume cleanly."
            )),
        }
    }

    fn take_out(&self, ctx: &CarryCtx, conversation: &Conversation) -> Result<TakenOut, Error> {
        let (id, folder, primary) = handle(conversation)?;
        open_regular_under(ctx.account_dir, &primary)?;
        let mut entries = vec![Entry {
            path: primary,
            growth: Growth::Append,
            content: Content::File,
        }];
        let base = RelativePath::new(format!("projects/{folder}/{id}"))?;
        match std::fs::symlink_metadata(base.join_under(ctx.account_dir)) {
            Ok(_) => collect(
                &crate::carry::open_directory_under(ctx.account_dir, &base)?,
                &base,
                0,
                &mut entries,
                &mut 0,
            )?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io("could not list conversation files", e)),
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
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
        crate::claude_place::place(ctx, carried, from, to, record_receipt)
    }

    fn unplace(&self, ctx: &CarryCtx, receipt: &Receipt) -> Result<(), Error> {
        crate::claude_place::unplace(ctx, receipt)
    }
}

fn collect(
    directory: &crate::carry::Directory,
    path: &RelativePath,
    depth: usize,
    entries: &mut Vec<Entry>,
    scanned: &mut usize,
) -> Result<(), Error> {
    if depth > 64 || entries.len() >= MAX_FILES {
        return Err(Error::Failed("Too many conversation files".into()));
    }
    for (name, is_dir) in directory.entries(MAX_FILES.saturating_sub(*scanned))? {
        *scanned += 1;
        let relative = RelativePath::new(format!("{path}/{name}"))?;
        if is_dir {
            collect(
                &directory.child(&name)?,
                &relative,
                depth + 1,
                entries,
                scanned,
            )?;
        } else {
            if entries.len() >= MAX_FILES {
                return Err(Error::Failed("Too many conversation files".into()));
            }
            entries.push(Entry {
                growth: if relative.as_str().ends_with(".jsonl") {
                    Growth::Append
                } else {
                    Growth::Replace
                },
                path: relative,
                content: Content::File,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::collections::HashMap;

    const ID: &str = "00000000-0000-4000-8000-000000000001";

    fn export_context(root: &Path) -> CarryCtx<'_> {
        static VARS: std::sync::LazyLock<HashMap<String, String>> =
            std::sync::LazyLock::new(HashMap::new);
        CarryCtx {
            account_dir: root,
            state_dir: root,
            vars: &VARS,
        }
    }

    fn export_copy(root: &Path, folder: &Path, seconds: u64) {
        let dir = crate::claude_records::directory_for(root, folder);
        std::fs::create_dir_all(&dir).unwrap();
        let file = std::fs::File::create(dir.join(format!("{ID}.jsonl"))).unwrap();
        file.set_times(
            std::fs::FileTimes::new()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds)),
        )
        .unwrap();
    }

    #[test]
    fn export_ignores_a_newer_sibling_copy() {
        let root = Scratch::new("export-sibling-newer");
        let folder = root.join("repo");
        export_copy(&root, &folder, 100);
        export_copy(&root, &root.join("repo-other"), 200);
        let conversation = ClaudeCode
            .conversation(&export_context(&root), ID, &folder)
            .unwrap();
        assert_eq!(
            conversation.data()["folder"],
            crate::claude_records::folder_names(&folder)[0]
        );
    }

    #[test]
    fn export_with_only_a_sibling_copy_is_not_found() {
        let root = Scratch::new("export-only-sibling");
        export_copy(&root, &root.join("repo-other"), 200);
        assert!(matches!(
            ClaudeCode.conversation(&export_context(&root), ID, &root.join("repo")),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn export_without_projects_is_not_found() {
        let root = Scratch::new("export-no-projects");
        assert!(matches!(
            ClaudeCode.conversation(&export_context(&root), ID, &root.join("repo")),
            Err(Error::NotFound(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_folder_exports_resolved_and_original_transcripts() {
        let root = Scratch::new("claude-carry-symlink");
        let real = root.join("real").join("deep".repeat(45));
        let link = root.join("link");
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let real = dunce::canonicalize(real).unwrap();
        let vars = HashMap::new();
        let ctx = CarryCtx {
            account_dir: &root,
            state_dir: &root,
            vars: &vars,
        };
        for folder in [&real, &link] {
            let name = crate::claude_records::folder_name(folder);
            let dir = root.join("projects").join(&name);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("{ID}.jsonl"));
            std::fs::write(&path, "{}\n").unwrap();
            let conversation = ClaudeCode.conversation(&ctx, ID, &link).unwrap();
            assert_eq!(conversation.data()["folder"], name);
            assert_eq!(
                ClaudeCode
                    .take_out(&ctx, &conversation)
                    .unwrap()
                    .entries
                    .len(),
                1
            );
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn exports_only_the_conversations_own_files_and_validates_the_handle() {
        let root = Scratch::new("claude-carry");
        let vars = HashMap::new();
        let ctx = CarryCtx {
            account_dir: &root,
            state_dir: &crate::scratch::Scratch::new("carry-state"),
            vars: &vars,
        };
        let dir = crate::claude_records::directory_for(&root, Path::new("/repo"));
        std::fs::create_dir_all(dir.join(ID).join("subagents")).unwrap();
        std::fs::write(dir.join(format!("{ID}.jsonl")), b"{}\n").unwrap();
        std::fs::write(dir.join("other.jsonl"), b"private\n").unwrap();
        std::fs::write(root.join("credentials.json"), b"private").unwrap();
        std::fs::write(dir.join(ID).join("subagents/agent-one.jsonl"), b"{}\n").unwrap();
        let conversation = ClaudeCode
            .conversation(&ctx, ID, Path::new("/repo"))
            .unwrap();
        let taken = ClaudeCode.take_out(&ctx, &conversation).unwrap();
        assert_eq!(taken.entries.len(), 2);
        assert!(taken.entries.iter().all(|e| e.growth == Growth::Append));
        for id in ["../credentials", "", "--resume", "a/b"] {
            assert!(ClaudeCode
                .conversation(&ctx, id, Path::new("/repo"))
                .is_err());
        }
        let forged = Conversation::new(1, json!({"id": ID, "folder": "../other"}));
        assert!(ClaudeCode.take_out(&ctx, &forged).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_linked_transcripts_and_auxiliary_folders() {
        let root = Scratch::new("claude-carry-links");
        let vars = HashMap::new();
        let ctx = CarryCtx {
            account_dir: &root,
            state_dir: &crate::scratch::Scratch::new("carry-state"),
            vars: &vars,
        };
        let dir = crate::claude_records::directory_for(&root, Path::new("/repo"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(root.join("private"), b"private").unwrap();
        let primary = dir.join(format!("{ID}.jsonl"));
        std::os::unix::fs::symlink(root.join("private"), &primary).unwrap();
        assert!(ClaudeCode
            .conversation(&ctx, ID, Path::new("/repo"))
            .is_err());
        std::fs::remove_file(&primary).unwrap();
        std::fs::write(&primary, b"{}\n").unwrap();
        let conversation = ClaudeCode
            .conversation(&ctx, ID, Path::new("/repo"))
            .unwrap();
        std::os::unix::fs::symlink(&*root, dir.join(ID)).unwrap();
        assert!(ClaudeCode.take_out(&ctx, &conversation).is_err());
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::collections::HashMap;
    const ID: &str = "00000000-0000-4000-8000-000000000003";

    #[test]
    fn a_fresh_id_in_a_named_account_leaves_the_previous_transcript_for_a_move() {
        let home = Scratch::new("move-claude");
        let account = home.join("work");
        let vars = HashMap::new();
        let ctx = CarryCtx {
            account_dir: &account,
            state_dir: &home,
            vars: &vars,
        };
        let cwd = home.join("project");
        let dir = account
            .join("projects")
            .join(crate::claude_records::folder_name(&cwd));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{ID}.jsonl")), b"{}\n").unwrap();
        assert!(matches!(
            ClaudeCode.conversation(&ctx, &uuid::Uuid::new_v4().to_string(), &cwd),
            Err(Error::NotFound(_))
        ));
        assert!(ClaudeCode.conversation(&ctx, ID, &cwd).is_ok());
    }

    #[test]
    fn long_cwd_uses_claudes_folder_name_and_missing_files_are_not_found() {
        let root = Scratch::new("carry-long-cwd");
        let vars = HashMap::new();
        let ctx = CarryCtx {
            account_dir: &root,
            state_dir: &crate::scratch::Scratch::new("carry-state"),
            vars: &vars,
        };
        let cwd = std::path::PathBuf::from(format!("/repo/{}", "folder".repeat(50)));
        let directory = root
            .join("projects")
            .join(crate::claude_records::folder_name(&cwd));
        std::fs::create_dir_all(&directory).unwrap();
        let transcript = directory.join(format!("{ID}.jsonl"));
        std::fs::write(&transcript, b"{}\n").unwrap();
        let handle = ClaudeCode.conversation(&ctx, ID, &cwd).unwrap();
        assert_eq!(ClaudeCode.take_out(&ctx, &handle).unwrap().entries.len(), 1);
        std::fs::remove_file(transcript).unwrap();
        assert!(matches!(
            ClaudeCode.take_out(&ctx, &handle),
            Err(Error::NotFound(_))
        ));
        assert!(matches!(
            ClaudeCode.conversation(&ctx, ID, &cwd),
            Err(Error::NotFound(_))
        ));
        let forged = Conversation::new(1, json!({"id":ID,"folder":"odd.folder"}));
        assert!(matches!(
            ClaudeCode.take_out(&ctx, &forged),
            Err(Error::InvalidPath { .. })
        ));
    }

    #[test]
    fn export_enforces_enumeration_and_depth_bounds() {
        let root = Scratch::new("carry-enumeration-bounds");
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/one"), b"x").unwrap();
        let path = RelativePath::new("sub").unwrap();
        let directory = crate::carry::open_directory_under(&root, &path).unwrap();
        assert!(collect(&directory, &path, 65, &mut Vec::new(), &mut 0).is_err());
        let mut scanned = MAX_FILES;
        assert!(collect(&directory, &path, 0, &mut Vec::new(), &mut scanned).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn linked_account_root_is_allowed_but_nested_links_are_refused() {
        let root = Scratch::new("carry-linked-account");
        std::fs::create_dir(root.join("account")).unwrap();
        std::os::unix::fs::symlink(root.join("account"), root.join("alias")).unwrap();
        let account = root.join("alias");
        let vars = HashMap::new();
        let ctx = CarryCtx {
            account_dir: &account,
            state_dir: &crate::scratch::Scratch::new("carry-state"),
            vars: &vars,
        };
        let directory = account
            .join("projects")
            .join(crate::claude_records::folder_name(Path::new("/repo")));
        std::fs::create_dir_all(directory.join(ID).join("subagents")).unwrap();
        std::fs::write(directory.join(format!("{ID}.jsonl")), b"{}\n").unwrap();
        let handle = ClaudeCode
            .conversation(&ctx, ID, Path::new("/repo"))
            .unwrap();
        assert_eq!(ClaudeCode.take_out(&ctx, &handle).unwrap().entries.len(), 1);
        std::os::unix::fs::symlink(
            root.join("account"),
            directory.join(ID).join("subagents/escape"),
        )
        .unwrap();
        assert!(ClaudeCode.take_out(&ctx, &handle).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn version_does_not_require_an_existing_account_directory() {
        let root = Scratch::new("carry-version-missing-account");
        crate::executable::write(
            root.join("claude"),
            "#!/bin/sh\nprintf '2.1.0 (Claude Code)\\n'\n",
        )
        .unwrap();
        let vars = HashMap::from([("PATH".into(), root.to_string_lossy().to_string())]);
        let missing = root.join("missing");
        assert_eq!(
            Carry::version(
                &ClaudeCode,
                &CarryCtx {
                    account_dir: &missing,
                    state_dir: &crate::scratch::Scratch::new("carry-state"),
                    vars: &vars
                }
            )
            .unwrap(),
            Version::new("2.1.0")
        );
        assert!(!missing.exists());
    }

    #[test]
    fn only_a_conversation_from_a_newer_or_unreadable_version_warns() {
        let place =
            |from: &str, here: &str| ClaudeCode.can_place(&Version::new(from), &Version::new(here));
        assert_eq!(place("2.1.0", "2.1.0"), CanPlace::Yes);
        assert_eq!(place("2.0.9", "2.1.0"), CanPlace::Yes);
        assert_eq!(place("nightly", "nightly"), CanPlace::Yes);
        assert!(matches!(place("2.1.1", "2.1.0"), CanPlace::Warn(_)));
        assert!(matches!(place("2.1.x", "2.1.0"), CanPlace::Warn(_)));
    }
}
