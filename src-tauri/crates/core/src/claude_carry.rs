//! Claude Code's conversation files, scoped to one id in one cwd folder.

use std::path::Path;

use serde_json::json;

use crate::adapter::{ClaudeCode, Harness};
use crate::carry::*;

const MAX_FILES: usize = 10_000;

fn handle(conversation: &Conversation) -> Result<(&str, RelativePath), Error> {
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
        || folder.contains('/')
        || folder.contains('\\')
    {
        return Err(Error::InvalidPath {
            path: id.into(),
            reason: "invalid Claude Code conversation".into(),
        });
    }
    Ok((
        id,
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
        let conversation = Conversation::new(
            1,
            json!({"id": session, "folder": crate::transcripts::folder_name(folder)}),
        );
        let (_, path) = handle(&conversation)?;
        open_regular_under(ctx.account_dir, &path).map_err(|e| match e {
            Error::Io(_) => Error::NotFound("Claude Code conversation is not available".into()),
            other => other,
        })?;
        Ok(conversation)
    }

    fn version(&self, ctx: &CarryCtx) -> Result<Version, Error> {
        let binary = self
            .detect(ctx.vars)
            .ok_or_else(|| Error::Unavailable("Claude Code is not installed".into()))?;
        cached_version(&binary, ctx)
            .ok_or_else(|| Error::Unavailable("Claude Code's version could not be read".into()))
    }

    fn can_place(&self, _from: &Version, _here: &Version) -> CanPlace {
        CanPlace::No("Continuing a conversation here is not available yet".into())
    }

    fn take_out(&self, ctx: &CarryCtx, conversation: &Conversation) -> Result<TakenOut, Error> {
        let (id, primary) = handle(conversation)?;
        open_regular_under(ctx.account_dir, &primary)?;
        let mut entries = vec![Entry {
            path: primary,
            growth: Growth::Append,
            content: Content::File,
        }];
        let folder = conversation.data()["folder"].as_str().unwrap();
        let base = RelativePath::new(format!("projects/{folder}/{id}"))?;
        match std::fs::symlink_metadata(base.join_under(ctx.account_dir)) {
            Ok(_) => collect(ctx.account_dir, &base, 0, &mut entries, &mut 0)?,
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
        _ctx: &CarryCtx,
        _carried: &Carried,
        _from: &Origin,
        _to: &Target,
        _record_receipt: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
    ) -> Result<Placed, Error> {
        Err(Error::Unavailable(
            "Continuing a conversation here is not available yet".into(),
        ))
    }

    fn unplace(&self, _ctx: &CarryCtx, _receipt: &Receipt) -> Result<(), Error> {
        Err(Error::Unavailable(
            "Continuing a conversation here is not available yet".into(),
        ))
    }
}

struct CachedVersion {
    modified: Option<std::time::SystemTime>,
    length: u64,
    read_at: std::time::Instant,
    version: Option<Version>,
}

fn cached_version(binary: &Path, ctx: &CarryCtx) -> Option<Version> {
    use std::collections::BTreeMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    static CACHE: OnceLock<Mutex<BTreeMap<std::path::PathBuf, CachedVersion>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    let meta = std::fs::metadata(binary).ok()?;
    let mut held = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cached) = held.get(binary).filter(|c| {
        c.modified == meta.modified().ok()
            && c.length == meta.len()
            && c.read_at.elapsed() < Duration::from_secs(180)
    }) {
        return cached.version.clone();
    }
    let version = crate::setup::version_of(binary, ctx.account_dir, ctx.vars).map(Version::new);
    held.insert(
        binary.to_path_buf(),
        CachedVersion {
            modified: meta.modified().ok(),
            length: meta.len(),
            read_at: Instant::now(),
            version: version.clone(),
        },
    );
    version
}

fn collect(
    root: &Path,
    path: &RelativePath,
    depth: usize,
    entries: &mut Vec<Entry>,
    scanned: &mut usize,
) -> Result<(), Error> {
    if depth > 64 || entries.len() >= MAX_FILES {
        return Err(Error::Failed("Too many conversation files".into()));
    }
    let _directory = crate::carry::open_directory_under(root, path)?;
    for child in std::fs::read_dir(path.join_under(root)).map_err(|e| Error::io(path, e))? {
        *scanned += 1;
        if *scanned > MAX_FILES {
            return Err(Error::Failed("Too many conversation files".into()));
        }
        let child = child.map_err(|e| Error::io(path, e))?;
        let name = child
            .file_name()
            .into_string()
            .map_err(|_| Error::Failed("Conversation filename is not Unicode".into()))?;
        let relative = RelativePath::new(format!("{path}/{name}"))?;
        let meta = std::fs::symlink_metadata(relative.join_under(root))
            .map_err(|e| Error::io(&relative, e))?;
        if meta.is_dir() {
            collect(root, &relative, depth + 1, entries, scanned)?;
        } else {
            open_regular_under(root, &relative)?;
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

    #[test]
    fn exports_only_the_conversations_own_files_and_validates_the_handle() {
        let root = Scratch::new("claude-carry");
        let vars = HashMap::new();
        let ctx = CarryCtx {
            account_dir: &root,
            vars: &vars,
        };
        let dir = crate::transcripts::directory_for(&root, Path::new("/repo"));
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
            vars: &vars,
        };
        let dir = crate::transcripts::directory_for(&root, Path::new("/repo"));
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
