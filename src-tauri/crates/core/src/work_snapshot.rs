//! Taking and bounding a work snapshot of a checkout as one git bundle.
//!
//! A snapshot captures commits not pushed (`HEAD --not --remotes`), the
//! working tree as a commit on top of `HEAD`, and the staged index as a
//! second commit on top of `HEAD`. Everything is written into a temporary
//! bare repository with the checkout's objects as an alternate, so the
//! checkout's own index, refs, objects and hooks are never touched.
//!
//! Before building a bundle, the unpushed commit range is scanned for files
//! matching the fixed never-carry list ([`FIXED_NEVER_CARRY`]) or the
//! project's own `never` patterns. If any unpushed commit introduces or
//! modifies a matching path, nothing is carried for that checkout and the
//! offending paths are named with [`LeftOutReason::InCommit`].
//!
//! Files git ignores (`.gitignore` at every level, `.git/info/exclude` and
//! global excludes) never enter a snapshot, including force-staged ignored
//! files not already in `HEAD` ([`LeftOutReason::Ignored`]). Untracked or
//! changed files over [`DEFAULT_MAX_FILE_BYTES`] are held back and named
//! with their size; submodules travel only as their gitlink commit; nested
//! repositories are held back and named; Git LFS files travel as pointer
//! files with unpushed objects named; relative symlinks travel as their
//! link text only while absolute symlinks and special or unreadable files
//! are held back and named.
//!
//! After streaming zstd compression, a snapshot is held to
//! [`DEFAULT_MAX_SNAPSHOT_BYTES`]. Above that, the largest untracked files
//! are dropped one at a time until it fits, each named. When the commits not
//! pushed and changed tracked files alone exceed the cap (or the raw bundle
//! exceeds 4x the cap), no snapshot is produced and
//! [`SnapshotOutcome::TooLarge`] is returned.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use git2::{
    AttrCheckFlags, AttrValue, Index, IndexEntry, IndexTime, ObjectType, Oid, Repository,
    Signature, Status, StatusOptions, Tree,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::account_crypto::envelope::{MAX_ARCHIVE, SEGMENT_ZSTD_LEVEL};

/// Default per-file limit for untracked or changed files: 10 MiB.
pub const DEFAULT_MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// Default total compressed snapshot limit: 64 MiB.
pub const DEFAULT_MAX_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;

/// Default maximum ciphertext envelope size of one uploaded segment: 16 MiB.
pub const DEFAULT_SEGMENT_BYTES: u64 = 16 * 1024 * 1024;

/// Default cap on untracked files included in one snapshot before truncating.
pub const DEFAULT_MAX_UNTRACKED_FILES: usize = 5_000;

/// Most left-out files named in the `work` record; the rest are counted.
pub const LEFT_OUT_MOST: usize = 50;

/// Envelope overhead in bytes: version (1) + epoch (4) + nonce (24) + tag (16).
const ENVELOPE_OVERHEAD: u64 = 1 + 4 + 24 + 16;

/// Multiplier on `max_snapshot_bytes` above which a raw git bundle is rejected
/// as [`SnapshotOutcome::TooLarge`] before reading or compressing it.
const RAW_BUNDLE_CAP_MULTIPLIER: u64 = 4;

/// Default cap on distinct unpushed trees scanned for never-carry files before
/// failing closed and holding the checkout back.
pub const DEFAULT_MAX_SCAN_TREES: usize = 100_000;

/// Patterns never carried in a work snapshot, matched case-insensitively on
/// the file's basename (and `.env` directory components) at any depth.
pub const FIXED_NEVER_CARRY: &[&str] = &[".env", ".env.*", "*.pem", "*.key", "id_rsa*", "*.p12"];

/// Suffixes exempted from the fixed `.env.*` pattern (tracked or untracked).
const TEMPLATE_SUFFIXES: &[&str] = &[".example", ".sample", ".template"];

/// Ref written inside the bundle for the branch tip, when commits exist.
pub const REF_HEAD: &str = "refs/chord/head";
/// Ref written inside the bundle for the staged index commit.
pub const REF_STAGED: &str = "refs/chord/staged";
/// Ref written inside the bundle for the working tree commit.
pub const REF_WORKTREE: &str = "refs/chord/worktree";

const LFS_POINTER_PREFIX: &[u8] = b"version https://git-lfs.github.com/spec/v1\n";
const LFS_POINTER_MAX_BYTES: u64 = 1024;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

/// Configurable size bounds for taking a work snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotLimits {
    /// Maximum size of one untracked or changed file, in bytes.
    pub max_file_bytes: u64,
    /// Maximum total compressed size of the bundle, in bytes.
    pub max_snapshot_bytes: u64,
    /// Maximum ciphertext envelope size of one uploaded segment, in bytes.
    pub segment_bytes: u64,
    /// Maximum number of untracked files read per snapshot.
    pub max_untracked_files: usize,
    /// Maximum number of distinct unpushed trees scanned before failing closed.
    pub max_scan_trees: usize,
}

impl Default for SnapshotLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_snapshot_bytes: DEFAULT_MAX_SNAPSHOT_BYTES,
            segment_bytes: DEFAULT_SEGMENT_BYTES,
            max_untracked_files: DEFAULT_MAX_UNTRACKED_FILES,
            max_scan_trees: DEFAULT_MAX_SCAN_TREES,
        }
    }
}

/// Failure while inspecting or bundling a checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// The directory is not a usable non-bare git checkout; retrying without
    /// a filesystem or session change will not help.
    NotARepo(String),
    /// A transient IO, git, or compression failure that may succeed later.
    Transient(String),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotARepo(msg) | Self::Transient(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for BuildError {}

/// Why a file was held back from a work snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LeftOutReason {
    /// Matched the fixed never-carry secret list.
    NeverCarry,
    /// Matched one of the project's own `never` patterns.
    ProjectNever,
    /// Matched a never-carry pattern inside an unpushed commit; nothing carried.
    InCommit,
    /// Ignored by git and force-staged (not already in `HEAD`).
    Ignored,
    /// Single untracked or changed file exceeded the per-file size limit.
    TooLarge,
    /// Untracked file dropped to stay under the total snapshot size or file cap.
    SnapshotLimit,
    /// Git LFS object whose pointer travelled while its content stayed behind.
    Lfs,
    /// Special file (socket, pipe, device), absolute symlink, or unreadable file.
    Unreadable,
    /// Nested git repository inside the checkout.
    NestedRepo,
    /// Unpushed range exceeded the tree scan bound; checkout held back fail-closed.
    ScanLimit,
}

impl LeftOutReason {
    fn tag(self) -> u8 {
        match self {
            Self::NeverCarry => 1,
            Self::ProjectNever => 2,
            Self::InCommit => 3,
            Self::Ignored => 4,
            Self::TooLarge => 5,
            Self::SnapshotLimit => 6,
            Self::Lfs => 7,
            Self::Unreadable => 8,
            Self::NestedRepo => 9,
            Self::ScanLimit => 10,
        }
    }
}

/// One file held back from a work snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftOutFile {
    pub path: String,
    pub reason: LeftOutReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

/// Metadata stored in the `work` record's `snapshot` field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkSnapshot {
    /// Transcript stream id (base64url `Id`), none when `too_large` or held back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    /// Hex-encoded SHA-256 `transcript_head` of the latest base, none when not uploaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// When the snapshot was taken, in milliseconds since the Unix epoch.
    pub at: u64,
    /// Ciphertext bytes stored in the account, or bundle size when `too_large`.
    pub size: u64,
    /// True when commits not pushed and changed tracked files alone exceeded the cap.
    #[serde(default)]
    pub too_large: bool,
    /// Named files held back from this snapshot, capped at [`LEFT_OUT_MOST`].
    #[serde(default)]
    pub left_out: Vec<LeftOutFile>,
    /// Count of additional left-out files beyond `left_out`.
    #[serde(default)]
    pub left_out_more: u64,
}

/// Identity of a checkout's snapshotable state: equal keys mean the branch
/// tip, working tree, staged index, remote boundary, `never` patterns and
/// held-back set are identical, so no new bundle needs to be built or uploaded.
#[derive(Debug, Clone, Eq)]
pub struct SnapshotKey {
    pub head: Option<String>,
    pub work_tree: String,
    pub staged_tree: String,
    pub remote_boundary: [u8; 32],
    pub never_digest: [u8; 32],
    pub left_out_digest: [u8; 32],
    /// Fast metadata fingerprint `(head, remotes, never, statuses + mtime/size)`
    /// allowing triggers to return `Unchanged` without reading file contents.
    pub fast_state: Option<[u8; 32]>,
}

impl PartialEq for SnapshotKey {
    fn eq(&self, other: &Self) -> bool {
        self.head == other.head
            && self.work_tree == other.work_tree
            && self.staged_tree == other.staged_tree
            && self.remote_boundary == other.remote_boundary
            && self.never_digest == other.never_digest
            && self.left_out_digest == other.left_out_digest
    }
}

/// A built, compressed snapshot ready to seal and upload as one base.
#[derive(Debug, Clone)]
pub struct BuiltSnapshot {
    /// Valid zstd frames, each fitting within `segment_bytes - ENVELOPE_OVERHEAD`.
    /// Concatenating their decompressed bytes yields the git bundle.
    pub segments: Vec<Vec<u8>>,
    /// Total compressed bytes across `segments`.
    pub compressed_size: u64,
    pub key: SnapshotKey,
    pub left_out: Vec<LeftOutFile>,
    pub left_out_more: u64,
}

/// Result of attempting to build a work snapshot of a checkout.
#[derive(Debug)]
pub enum SnapshotOutcome {
    /// Everything is committed, pushed and clean with no held-back files.
    NothingToCarry,
    /// The tree, branch tip, remote boundary and held-back set match `previous`.
    Unchanged,
    /// An unpushed commit contains a never-carry match; nothing is carried.
    HeldBack {
        key: SnapshotKey,
        left_out: Vec<LeftOutFile>,
        left_out_more: u64,
    },
    /// Commits not pushed and changed tracked files alone exceed the cap.
    TooLarge {
        compressed_size: u64,
        key: SnapshotKey,
        left_out: Vec<LeftOutFile>,
        left_out_more: u64,
    },
    /// Ready to seal and upload.
    Ready(BuiltSnapshot),
}

/// Removes the temporary bare git directory on drop.
struct TempGit(PathBuf);

impl TempGit {
    fn new() -> Result<Self, BuildError> {
        let parent = std::env::temp_dir();
        fs::create_dir_all(&parent)
            .map_err(|e| BuildError::Transient(format!("could not ensure temp dir exists: {e}")))?;
        let dir = parent.join(format!("chord-snap-{}", uuid::Uuid::new_v4()));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder.create(&dir).map_err(|e| {
            BuildError::Transient(format!("could not create snapshot temp dir: {e}"))
        })?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempGit {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Builds a bounded, zstd-compressed work snapshot for the checkout at `dir`.
///
/// `never` holds the project's own never-carry patterns in addition to
/// [`FIXED_NEVER_CARRY`]. When `previous` matches the checkout's current
/// state, returns [`SnapshotOutcome::Unchanged`] without creating a bundle.
pub fn build(
    dir: &Path,
    never: &[String],
    limits: SnapshotLimits,
    previous: Option<&SnapshotKey>,
) -> Result<SnapshotOutcome, BuildError> {
    let repo = Repository::discover(dir)
        .map_err(|e| BuildError::NotARepo(format!("not a git repository: {}", e.message())))?;
    if repo.is_bare() {
        return Err(BuildError::NotARepo(
            "a bare repository has no working tree".into(),
        ));
    }
    let workdir = repo
        .workdir()
        .ok_or_else(|| BuildError::NotARepo("a bare repository has no working tree".into()))?
        .to_path_buf();

    let head_commit = repo
        .head()
        .ok()
        .and_then(|reference| reference.peel_to_commit().ok());
    let head_oid = head_commit.as_ref().map(|commit| commit.id());
    let head_tree = head_commit.as_ref().and_then(|commit| commit.tree().ok());

    let remote_tips = collect_remote_tips(&repo);
    let remote_boundary = hash_oids(&remote_tips);
    let never_digest = hash_strings(never);

    let real_index = repo
        .index()
        .map_err(|e| BuildError::Transient(format!("could not read index: {}", e.message())))?;

    let mut status_opts = StatusOptions::new();
    status_opts
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false)
        .exclude_submodules(true);
    let statuses = repo
        .statuses(Some(&mut status_opts))
        .map_err(|e| BuildError::Transient(format!("could not read status: {}", e.message())))?;

    // Fast path: if HEAD, remote tips, never patterns, limits and every
    // status entry's path/status/index-oid/mtime/size match the previous run,
    // return Unchanged without touching disk contents or creating a temp repo.
    let fast_hash = compute_fast_state(
        &workdir,
        head_oid,
        &remote_boundary,
        &never_digest,
        limits,
        &real_index,
        &statuses,
    );
    if previous
        .and_then(|prev| prev.fast_state)
        .is_some_and(|prev_fast| prev_fast == fast_hash)
    {
        return Ok(SnapshotOutcome::Unchanged);
    }

    let compiled_never: Vec<ProjectPattern> = never
        .iter()
        .filter_map(|raw| ProjectPattern::parse(raw))
        .collect();

    let has_unpushed = match head_oid {
        Some(_) if remote_tips.is_empty() => true,
        Some(oid) => has_unpushed_commits(&repo, oid, &remote_tips),
        None => false,
    };

    // Scan unpushed commits for fixed and project never-carry matches before
    // building anything: a bundle cannot omit one file from a commit, so a
    // matching file (or an unpushed range too large to scan) holds back the
    // whole checkout fail-closed.
    if has_unpushed {
        if let Some(oid) = head_oid {
            let held = match scan_unpushed_never(
                &repo,
                oid,
                &remote_tips,
                &compiled_never,
                limits.max_scan_trees,
            )? {
                UnpushedScan::Clean => None,
                UnpushedScan::Matched(in_commit) => Some(in_commit),
                UnpushedScan::ExceededLimit => {
                    let folder_name = workdir
                        .file_name()
                        .and_then(|name| name.to_str())
                        .filter(|name| !name.is_empty())
                        .unwrap_or("checkout")
                        .to_string();
                    let pattern = remote_tips.is_empty().then(|| "noRemote".to_string());
                    let mut map = BTreeMap::new();
                    map.insert(
                        folder_name.clone(),
                        LeftOutFile {
                            path: folder_name,
                            reason: LeftOutReason::ScanLimit,
                            size: None,
                            pattern,
                        },
                    );
                    Some(map)
                }
            };
            if let Some(in_commit) = held {
                let left_out_digest = hash_left_out(&in_commit, 0);
                let key = SnapshotKey {
                    head: Some(oid.to_string()),
                    work_tree: String::new(),
                    staged_tree: String::new(),
                    remote_boundary,
                    never_digest,
                    left_out_digest,
                    fast_state: Some(fast_hash),
                };
                if previous == Some(&key) {
                    return Ok(SnapshotOutcome::Unchanged);
                }
                let (named, more) = cap_left_out(in_commit, 0);
                return Ok(SnapshotOutcome::HeldBack {
                    key,
                    left_out: named,
                    left_out_more: more,
                });
            }
        }
    }

    let common_objects = dunce::canonicalize(repo.commondir().join("objects"))
        .unwrap_or_else(|_| repo.commondir().join("objects"));

    let temp = TempGit::new()?;
    let tmp_git = temp.path().join("repo.git");
    let _init_repo = Repository::init_bare(&tmp_git).map_err(|e| {
        BuildError::Transient(format!(
            "could not initialize snapshot repo: {}",
            e.message()
        ))
    })?;
    let alternates_dir = tmp_git.join("objects").join("info");
    fs::create_dir_all(&alternates_dir)
        .map_err(|e| BuildError::Transient(format!("could not create alternates dir: {e}")))?;
    let alt_line = format!("{}\n", common_objects.to_string_lossy().replace('\\', "/"));
    fs::write(alternates_dir.join("alternates"), alt_line)
        .map_err(|e| BuildError::Transient(format!("could not write alternates: {e}")))?;
    // Re-open so libgit2 loads the newly written alternates file into its ODB.
    let tmp_repo = Repository::open_bare(&tmp_git).map_err(|e| {
        BuildError::Transient(format!("could not reopen snapshot repo: {}", e.message()))
    })?;

    // Copy the real index into two in-memory indexes: staged and working tree.
    let mut staged_index = copy_clean_index(&real_index)?;
    let mut work_index = copy_clean_index(&real_index)?;

    let mut left_out: BTreeMap<String, LeftOutFile> = BTreeMap::new();
    let mut extra_left_out: u64 = 0;
    let mut included_untracked: Vec<(String, u64)> = Vec::new();
    let mut untracked_seen: usize = 0;
    let tmp_odb = tmp_repo.odb().map_err(|e| {
        BuildError::Transient(format!("could not open snapshot odb: {}", e.message()))
    })?;

    for entry in statuses.iter() {
        let status = entry.status();
        if status == Status::CURRENT {
            continue;
        }
        let path_str = String::from_utf8_lossy(entry.path_bytes()).into_owned();
        // Git reports a nested repository directory with a trailing slash.
        if path_str.ends_with('/') {
            let clean = path_str.trim_end_matches('/').to_string();
            left_out.insert(
                clean.clone(),
                LeftOutFile {
                    path: clean,
                    reason: LeftOutReason::NestedRepo,
                    size: None,
                    pattern: None,
                },
            );
            continue;
        }
        let rel = Path::new(&path_str);
        let abs = workdir.join(rel);
        let in_head = head_tree
            .as_ref()
            .is_some_and(|tree| tree.get_path(rel).is_ok());

        // 1. Fixed never-carry list and project `never` patterns.
        if let Some((reason, pattern)) = match_never(&path_str, &compiled_never) {
            reset_to_head(&mut staged_index, head_tree.as_ref(), rel);
            reset_to_head(&mut work_index, head_tree.as_ref(), rel);
            left_out.insert(
                path_str.clone(),
                LeftOutFile {
                    path: path_str,
                    reason,
                    size: None,
                    pattern: Some(pattern),
                },
            );
            continue;
        }

        // 2. Git-ignored files never travel, even when force-staged (`git add -f`).
        if !in_head && repo.status_should_ignore(rel).unwrap_or(false) {
            reset_to_head(&mut staged_index, head_tree.as_ref(), rel);
            reset_to_head(&mut work_index, head_tree.as_ref(), rel);
            left_out.insert(
                path_str.clone(),
                LeftOutFile {
                    path: path_str,
                    reason: LeftOutReason::Ignored,
                    size: None,
                    pattern: None,
                },
            );
            continue;
        }

        // Cap the number of untracked files read so a huge unignored build
        // folder cannot burn CPU and IO on every trigger.
        if status == Status::WT_NEW {
            if untracked_seen >= limits.max_untracked_files {
                extra_left_out = extra_left_out.saturating_add(1);
                continue;
            }
            untracked_seen += 1;
        }

        let is_lfs = is_lfs_path(&repo, rel);

        // 3. Guard staged blobs against oversized files, absolute symlinks and raw LFS content.
        let index_changed = status.intersects(
            Status::INDEX_NEW
                | Status::INDEX_MODIFIED
                | Status::INDEX_RENAMED
                | Status::INDEX_TYPECHANGE,
        );
        if index_changed {
            if let Some(staged_entry) = staged_index.get_path(rel, 0) {
                if staged_entry.mode == 0o120000 {
                    if let Ok(blob) = repo.find_blob(staged_entry.id) {
                        let target = String::from_utf8_lossy(blob.content());
                        if is_absolute_link_target(&target) {
                            reset_to_head(&mut staged_index, head_tree.as_ref(), rel);
                            left_out.entry(path_str.clone()).or_insert(LeftOutFile {
                                path: path_str.clone(),
                                reason: LeftOutReason::Unreadable,
                                size: None,
                                pattern: None,
                            });
                        }
                    }
                } else if staged_entry.mode != 0o160000 {
                    if let Ok(blob) = repo.find_blob(staged_entry.id) {
                        let content = blob.content();
                        if is_lfs {
                            if !is_lfs_pointer(content) {
                                let pointer = make_lfs_pointer_bytes(content);
                                let ptr_oid =
                                    tmp_odb.write(ObjectType::Blob, &pointer).map_err(|e| {
                                        BuildError::Transient(format!(
                                            "could not write lfs pointer: {e}"
                                        ))
                                    })?;
                                put_index_entry(
                                    &mut staged_index,
                                    rel,
                                    ptr_oid,
                                    staged_entry.mode,
                                    pointer.len() as u32,
                                )?;
                                left_out.entry(path_str.clone()).or_insert(LeftOutFile {
                                    path: path_str.clone(),
                                    reason: LeftOutReason::Lfs,
                                    size: Some(content.len() as u64),
                                    pattern: None,
                                });
                            } else {
                                left_out.entry(path_str.clone()).or_insert(LeftOutFile {
                                    path: path_str.clone(),
                                    reason: LeftOutReason::Lfs,
                                    size: lfs_pointer_size(content),
                                    pattern: None,
                                });
                            }
                        } else if content.len() as u64 > limits.max_file_bytes {
                            reset_to_head(&mut staged_index, head_tree.as_ref(), rel);
                            left_out.entry(path_str.clone()).or_insert(LeftOutFile {
                                path: path_str.clone(),
                                reason: LeftOutReason::TooLarge,
                                size: Some(content.len() as u64),
                                pattern: None,
                            });
                        }
                    }
                }
            }
        }

        // 4. Apply working-tree state to `work_index`.
        if status.contains(Status::WT_DELETED) {
            let _ = work_index.remove_path(rel);
            continue;
        }

        let wt_changed = status.intersects(
            Status::WT_NEW | Status::WT_MODIFIED | Status::WT_RENAMED | Status::WT_TYPECHANGE,
        );
        if !wt_changed {
            // Staged-only change: keep work_index aligned with staged_index
            // (which already reflects any reset or LFS pointer rewrite above).
            match staged_index.get_path(rel, 0) {
                Some(entry) => {
                    let _ = work_index.add(&entry);
                }
                None => {
                    let _ = work_index.remove_path(rel);
                }
            }
            continue;
        }

        let meta = match fs::symlink_metadata(&abs) {
            Ok(meta) => meta,
            Err(_) => {
                reset_to_head(&mut work_index, head_tree.as_ref(), rel);
                left_out.insert(
                    path_str.clone(),
                    LeftOutFile {
                        path: path_str,
                        reason: LeftOutReason::Unreadable,
                        size: None,
                        pattern: None,
                    },
                );
                continue;
            }
        };

        let ft = meta.file_type();
        if is_symlink_or_reparse(&meta) {
            match fs::read_link(&abs) {
                Ok(target) => {
                    let target_str = target.to_string_lossy().into_owned();
                    if is_absolute_link_target(&target_str) {
                        reset_to_head(&mut work_index, head_tree.as_ref(), rel);
                        left_out.insert(
                            path_str.clone(),
                            LeftOutFile {
                                path: path_str,
                                reason: LeftOutReason::Unreadable,
                                size: None,
                                pattern: None,
                            },
                        );
                        continue;
                    }
                    let target_bytes = target_str.into_bytes();
                    let oid = tmp_odb
                        .write(ObjectType::Blob, &target_bytes)
                        .map_err(|e| {
                            BuildError::Transient(format!("could not write symlink blob: {e}"))
                        })?;
                    put_index_entry(
                        &mut work_index,
                        rel,
                        oid,
                        0o120000,
                        target_bytes.len() as u32,
                    )?;
                    if status == Status::WT_NEW {
                        included_untracked.push((path_str, target_bytes.len() as u64));
                    }
                }
                Err(_) => {
                    reset_to_head(&mut work_index, head_tree.as_ref(), rel);
                    left_out.insert(
                        path_str.clone(),
                        LeftOutFile {
                            path: path_str,
                            reason: LeftOutReason::Unreadable,
                            size: None,
                            pattern: None,
                        },
                    );
                }
            }
            continue;
        }

        if ft.is_dir() {
            // Submodule gitlinks travel as their index entry; other nested
            // repositories are held back and named.
            let is_gitlink = staged_index
                .get_path(rel, 0)
                .is_some_and(|e| e.mode == 0o160000);
            if !is_gitlink {
                left_out.insert(
                    path_str.clone(),
                    LeftOutFile {
                        path: path_str,
                        reason: LeftOutReason::NestedRepo,
                        size: None,
                        pattern: None,
                    },
                );
            }
            continue;
        }

        if !ft.is_file() {
            // Socket, FIFO, block or char device: git cannot add it.
            reset_to_head(&mut work_index, head_tree.as_ref(), rel);
            left_out.insert(
                path_str.clone(),
                LeftOutFile {
                    path: path_str,
                    reason: LeftOutReason::Unreadable,
                    size: None,
                    pattern: None,
                },
            );
            continue;
        }

        let file_len = meta.len();
        let mode = file_mode(&meta);

        if is_lfs {
            match read_lfs_pointer(&abs, file_len) {
                Ok((pointer, real_size)) => {
                    let oid = tmp_odb.write(ObjectType::Blob, &pointer).map_err(|e| {
                        BuildError::Transient(format!("could not write lfs pointer blob: {e}"))
                    })?;
                    put_index_entry(&mut work_index, rel, oid, mode, pointer.len() as u32)?;
                    left_out.insert(
                        path_str.clone(),
                        LeftOutFile {
                            path: path_str,
                            reason: LeftOutReason::Lfs,
                            size: real_size,
                            pattern: None,
                        },
                    );
                }
                Err(_) => {
                    reset_to_head(&mut work_index, head_tree.as_ref(), rel);
                    left_out.insert(
                        path_str.clone(),
                        LeftOutFile {
                            path: path_str,
                            reason: LeftOutReason::Unreadable,
                            size: None,
                            pattern: None,
                        },
                    );
                }
            }
            continue;
        }

        if file_len > limits.max_file_bytes {
            reset_to_head(&mut work_index, head_tree.as_ref(), rel);
            left_out.insert(
                path_str.clone(),
                LeftOutFile {
                    path: path_str,
                    reason: LeftOutReason::TooLarge,
                    size: Some(file_len),
                    pattern: None,
                },
            );
            continue;
        }

        let bytes = match fs::read(&abs) {
            Ok(bytes) => bytes,
            Err(_) => {
                reset_to_head(&mut work_index, head_tree.as_ref(), rel);
                left_out.insert(
                    path_str.clone(),
                    LeftOutFile {
                        path: path_str,
                        reason: LeftOutReason::Unreadable,
                        size: None,
                        pattern: None,
                    },
                );
                continue;
            }
        };

        if bytes.len() as u64 > limits.max_file_bytes {
            reset_to_head(&mut work_index, head_tree.as_ref(), rel);
            left_out.insert(
                path_str.clone(),
                LeftOutFile {
                    path: path_str,
                    reason: LeftOutReason::TooLarge,
                    size: Some(bytes.len() as u64),
                    pattern: None,
                },
            );
            continue;
        }

        let oid = tmp_odb
            .write(ObjectType::Blob, &bytes)
            .map_err(|e| BuildError::Transient(format!("could not write file blob: {e}")))?;
        put_index_entry(&mut work_index, rel, oid, mode, bytes.len() as u32)?;
        if status == Status::WT_NEW {
            included_untracked.push((path_str, bytes.len() as u64));
        }
    }

    let staged_tree_oid = staged_index.write_tree_to(&tmp_repo).map_err(|e| {
        BuildError::Transient(format!("could not write staged tree: {}", e.message()))
    })?;
    let initial_work_tree_oid = work_index.write_tree_to(&tmp_repo).map_err(|e| {
        BuildError::Transient(format!("could not write worktree tree: {}", e.message()))
    })?;

    let head_tree_oid = head_tree.as_ref().map(|tree| tree.id());
    let staged_differs = match head_tree_oid {
        Some(oid) => staged_tree_oid != oid,
        None => !staged_index.is_empty(),
    };
    let work_differs = match head_tree_oid {
        Some(oid) => initial_work_tree_oid != oid,
        None => !work_index.is_empty(),
    };

    if !has_unpushed
        && !staged_differs
        && !work_differs
        && left_out.is_empty()
        && extra_left_out == 0
    {
        return Ok(SnapshotOutcome::NothingToCarry);
    }

    let left_out_digest = hash_left_out(&left_out, extra_left_out);
    let key = SnapshotKey {
        head: head_oid.map(|oid| oid.to_string()),
        work_tree: initial_work_tree_oid.to_string(),
        staged_tree: staged_tree_oid.to_string(),
        remote_boundary,
        never_digest,
        left_out_digest,
        fast_state: Some(fast_hash),
    };
    if previous == Some(&key) {
        return Ok(SnapshotOutcome::Unchanged);
    }

    // Write remote boundary refs into the temporary repo so `git bundle create`
    // excludes commits already on any remote-tracking branch.
    for (idx, tip) in remote_tips.iter().enumerate() {
        tmp_repo
            .reference(
                &format!("refs/remotes-boundary/{idx}"),
                *tip,
                true,
                "remote boundary",
            )
            .map_err(|e| {
                BuildError::Transient(format!("could not write boundary ref: {}", e.message()))
            })?;
    }
    if let Some(oid) = head_oid {
        tmp_repo
            .reference(REF_HEAD, oid, true, "snapshot head")
            .map_err(|e| {
                BuildError::Transient(format!("could not write head ref: {}", e.message()))
            })?;
    }

    let parents: Vec<git2::Commit<'_>> = match head_oid {
        Some(oid) => vec![tmp_repo.find_commit(oid).map_err(|e| {
            BuildError::Transient(format!("could not load head commit: {}", e.message()))
        })?],
        None => Vec::new(),
    };
    let parent_refs: Vec<&git2::Commit<'_>> = parents.iter().collect();
    // Fixed epoch-0 timestamp keeps commit ids deterministic for identical
    // trees, which makes Unchanged detection work across runs.
    let sig = Signature::new(
        "Chord Snapshot",
        "snapshot@chord.local",
        &git2::Time::new(0, 0),
    )
    .map_err(|e| BuildError::Transient(format!("could not make signature: {}", e.message())))?;

    let staged_tree = tmp_repo.find_tree(staged_tree_oid).map_err(|e| {
        BuildError::Transient(format!("could not load staged tree: {}", e.message()))
    })?;
    tmp_repo
        .commit(
            Some(REF_STAGED),
            &sig,
            &sig,
            "chord staged snapshot",
            &staged_tree,
            &parent_refs,
        )
        .map_err(|e| {
            BuildError::Transient(format!("could not commit staged tree: {}", e.message()))
        })?;

    // Sort untracked files largest first for deterministic eviction if over the cap.
    included_untracked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let bundle_path = temp.path().join("snapshot.bundle");
    let raw_hard_cap = limits
        .max_snapshot_bytes
        .saturating_mul(RAW_BUNDLE_CAP_MULTIPLIER);
    let mut current_work_tree_oid = initial_work_tree_oid;
    let mut dropped_any = false;

    loop {
        if dropped_any {
            current_work_tree_oid = work_index.write_tree_to(&tmp_repo).map_err(|e| {
                BuildError::Transient(format!(
                    "could not write pruned worktree tree: {}",
                    e.message()
                ))
            })?;
        }
        let work_tree = tmp_repo.find_tree(current_work_tree_oid).map_err(|e| {
            BuildError::Transient(format!("could not load worktree tree: {}", e.message()))
        })?;
        let work_commit_oid = tmp_repo
            .commit(
                None,
                &sig,
                &sig,
                "chord worktree snapshot",
                &work_tree,
                &parent_refs,
            )
            .map_err(|e| {
                BuildError::Transient(format!("could not commit worktree tree: {}", e.message()))
            })?;
        tmp_repo
            .reference(REF_WORKTREE, work_commit_oid, true, "snapshot worktree")
            .map_err(|e| {
                BuildError::Transient(format!("could not update worktree ref: {}", e.message()))
            })?;

        let untracked_total: u64 = included_untracked
            .iter()
            .fold(0u64, |acc, (_, sz)| acc.saturating_add(*sz));
        let watchdog_cap = if included_untracked.is_empty() {
            raw_hard_cap
        } else {
            raw_hard_cap.saturating_add(untracked_total)
        };

        let bundle_len = match create_bundle_file(
            &tmp_git,
            &bundle_path,
            head_oid.is_some(),
            !remote_tips.is_empty(),
            watchdog_cap,
        )? {
            BundleCreated::Ok(len) => len,
            BundleCreated::OverWatchdog(len) => {
                if included_untracked.is_empty() {
                    let (named, more) = cap_left_out(left_out, extra_left_out);
                    return Ok(SnapshotOutcome::TooLarge {
                        compressed_size: len,
                        key,
                        left_out: named,
                        left_out_more: more,
                    });
                }
                drop_untracked_for_excess(
                    &mut included_untracked,
                    &mut work_index,
                    &mut left_out,
                    len.saturating_sub(limits.max_snapshot_bytes).max(1),
                );
                dropped_any = true;
                continue;
            }
        };

        // Stat before reading: reject raw bundles far above the cap without
        // loading or compressing gigabytes of history.
        if bundle_len > raw_hard_cap {
            if included_untracked.is_empty() {
                let (named, more) = cap_left_out(left_out, extra_left_out);
                return Ok(SnapshotOutcome::TooLarge {
                    compressed_size: bundle_len,
                    key,
                    left_out: named,
                    left_out_more: more,
                });
            }
            drop_untracked_for_excess(
                &mut included_untracked,
                &mut work_index,
                &mut left_out,
                bundle_len.saturating_sub(limits.max_snapshot_bytes),
            );
            dropped_any = true;
            continue;
        }

        match compress_file_into_segments(
            &bundle_path,
            bundle_len,
            limits.segment_bytes,
            limits.max_snapshot_bytes,
        )? {
            StreamCompressed::Fit {
                segments,
                compressed_size,
            } => {
                let (named, more) = cap_left_out(left_out, extra_left_out);
                return Ok(SnapshotOutcome::Ready(BuiltSnapshot {
                    segments,
                    compressed_size,
                    key,
                    left_out: named,
                    left_out_more: more,
                }));
            }
            StreamCompressed::OverLimit(estimated_compressed) => {
                if included_untracked.is_empty() {
                    let (named, more) = cap_left_out(left_out, extra_left_out);
                    return Ok(SnapshotOutcome::TooLarge {
                        compressed_size: estimated_compressed,
                        key,
                        left_out: named,
                        left_out_more: more,
                    });
                }
                let excess = estimated_compressed
                    .saturating_sub(limits.max_snapshot_bytes)
                    .max(1);
                drop_untracked_for_excess(
                    &mut included_untracked,
                    &mut work_index,
                    &mut left_out,
                    excess,
                );
                dropped_any = true;
            }
        }
    }
}

fn drop_untracked_for_excess(
    included_untracked: &mut Vec<(String, u64)>,
    work_index: &mut Index,
    left_out: &mut BTreeMap<String, LeftOutFile>,
    excess: u64,
) {
    let mut dropped_raw = 0u64;
    while !included_untracked.is_empty() && (dropped_raw == 0 || dropped_raw < excess) {
        let (path_str, size) = included_untracked.remove(0);
        let _ = work_index.remove_path(Path::new(&path_str));
        left_out.insert(
            path_str.clone(),
            LeftOutFile {
                path: path_str,
                reason: LeftOutReason::SnapshotLimit,
                size: Some(size),
                pattern: None,
            },
        );
        dropped_raw = dropped_raw.saturating_add(size);
    }
}

fn cap_left_out(left_out: BTreeMap<String, LeftOutFile>, extra: u64) -> (Vec<LeftOutFile>, u64) {
    let total = left_out.len();
    let named: Vec<LeftOutFile> = left_out.into_values().take(LEFT_OUT_MOST).collect();
    let more = (total.saturating_sub(named.len()) as u64).saturating_add(extra);
    (named, more)
}

enum BundleCreated {
    Ok(u64),
    OverWatchdog(u64),
}

/// Runs `git bundle create` at low priority inside the isolated bare repo,
/// killing it early if `<bundle_path>.lock` or `bundle_path` exceeds
/// `watchdog_cap`.
fn create_bundle_file(
    tmp_git: &Path,
    bundle_path: &Path,
    has_head: bool,
    has_remote_tips: bool,
    watchdog_cap: u64,
) -> Result<BundleCreated, BuildError> {
    let mut lock_os = bundle_path.as_os_str().to_os_string();
    lock_os.push(".lock");
    let lock_path = PathBuf::from(lock_os);
    let _ = fs::remove_file(bundle_path);
    let _ = fs::remove_file(&lock_path);
    let mut cmd = crate::git::command(tmp_git);
    cmd.env("GIT_DIR", tmp_git)
        .args(["bundle", "create"])
        .arg(bundle_path)
        .arg(REF_WORKTREE)
        .arg(REF_STAGED)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    if has_head {
        cmd.arg(REF_HEAD);
    }
    if has_remote_tips {
        cmd.args(["--not", "--glob=refs/remotes-boundary/*"]);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Run git packing at lower CPU priority so background snapshots do not
        // compete with interactive agent turns.
        unsafe {
            cmd.pre_exec(|| {
                libc::setpriority(libc::PRIO_PROCESS, 0, 10);
                Ok(())
            });
        }
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| BuildError::Transient(format!("could not run git bundle create: {e}")))?;

    loop {
        // `git bundle create` streams pack data into `<bundle_path>.lock` and
        // renames it into place only when finished, so watch both paths.
        let observed = fs::metadata(&lock_path)
            .or_else(|_| fs::metadata(bundle_path))
            .map(|m| m.len())
            .unwrap_or(0);
        if observed > watchdog_cap {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&lock_path);
            let _ = fs::remove_file(bundle_path);
            return Ok(BundleCreated::OverWatchdog(observed));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    let _ = fs::remove_file(&lock_path);
                    let mut stderr = String::new();
                    if let Some(mut pipe) = child.stderr.take() {
                        let _ = pipe.read_to_string(&mut stderr);
                    }
                    return Err(BuildError::Transient(format!(
                        "git bundle create failed: {}",
                        stderr.trim()
                    )));
                }
                let len = fs::metadata(bundle_path)
                    .map_err(|e| BuildError::Transient(format!("could not stat bundle: {e}")))?
                    .len();
                return Ok(BundleCreated::Ok(len));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&lock_path);
                return Err(BuildError::Transient(format!(
                    "could not wait for git bundle create: {e}"
                )));
            }
        }
    }
}

enum StreamCompressed {
    Fit {
        segments: Vec<Vec<u8>>,
        compressed_size: u64,
    },
    OverLimit(u64),
}

/// Streams `bundle_path` into one or more zstd frames whose sealed envelopes
/// each fit within `segment_bytes`, stopping early if total compressed bytes
/// exceed `max_snapshot_bytes`.
fn compress_file_into_segments(
    bundle_path: &Path,
    bundle_len: u64,
    segment_bytes: u64,
    max_snapshot_bytes: u64,
) -> Result<StreamCompressed, BuildError> {
    if bundle_len == 0 {
        return Err(BuildError::Transient("bundle is empty".into()));
    }
    let max_compressed = segment_bytes.saturating_sub(ENVELOPE_OVERHEAD).max(1024) as usize;
    let mut file = File::open(bundle_path)
        .map_err(|e| BuildError::Transient(format!("could not open bundle: {e}")))?;
    let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
    let mut segments = Vec::new();
    let mut offset = 0u64;
    let mut total_compressed = 0u64;

    while offset < bundle_len {
        let remaining = bundle_len - offset;
        let mut take = remaining.min(MAX_ARCHIVE as u64) as usize;
        let compressed = loop {
            file.seek(SeekFrom::Start(offset))
                .map_err(|e| BuildError::Transient(format!("could not seek bundle: {e}")))?;
            let frame = compress_stream_range(&mut file, take, &mut buf)?;
            if frame.len() <= max_compressed || take <= 1024 {
                break frame;
            }
            let ratio_take = ((take as u128
                * (max_compressed.saturating_sub(4096).max(512)) as u128)
                / frame.len().max(1) as u128) as usize;
            take = ratio_take.min(take - 1).max(1024);
        };
        if compressed.len() > max_compressed {
            return Err(BuildError::Transient(
                "snapshot segment exceeds transfer limit".into(),
            ));
        }
        total_compressed = total_compressed.saturating_add(compressed.len() as u64);
        offset = offset.saturating_add(take as u64);
        if total_compressed > max_snapshot_bytes {
            let estimated =
                ((total_compressed as u128 * bundle_len as u128) / offset.max(1) as u128) as u64;
            return Ok(StreamCompressed::OverLimit(estimated.max(total_compressed)));
        }
        segments.push(compressed);
    }

    Ok(StreamCompressed::Fit {
        segments,
        compressed_size: total_compressed,
    })
}

fn compress_stream_range(
    file: &mut File,
    mut remaining: usize,
    buf: &mut [u8],
) -> Result<Vec<u8>, BuildError> {
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), SEGMENT_ZSTD_LEVEL)
        .map_err(|e| BuildError::Transient(format!("could not start zstd encoder: {e}")))?;
    while remaining > 0 {
        let to_read = remaining.min(buf.len());
        let n = file
            .read(&mut buf[..to_read])
            .map_err(|e| BuildError::Transient(format!("could not read bundle: {e}")))?;
        if n == 0 {
            break;
        }
        encoder
            .write_all(&buf[..n])
            .map_err(|e| BuildError::Transient(format!("could not compress segment: {e}")))?;
        remaining -= n;
    }
    encoder
        .finish()
        .map_err(|e| BuildError::Transient(format!("could not finish zstd segment: {e}")))
}

enum UnpushedScan {
    Clean,
    Matched(BTreeMap<String, LeftOutFile>),
    ExceededLimit,
}

/// Scans every commit in `head --not remote_tips` for files matching the fixed
/// never-carry list or project `never` patterns by walking changed subtrees
/// deduplicated by `(parent_tree_oid, child_tree_oid, path_prefix)`. Fails
/// closed with [`UnpushedScan::ExceededLimit`] if more than `max_scan_trees`
/// distinct subtree transitions would be visited.
fn scan_unpushed_never(
    repo: &Repository,
    head: Oid,
    remote_tips: &[Oid],
    compiled_never: &[ProjectPattern],
    max_scan_trees: usize,
) -> Result<UnpushedScan, BuildError> {
    let mut walk = repo
        .revwalk()
        .map_err(|e| BuildError::Transient(format!("could not create revwalk: {}", e.message())))?;
    walk.push(head)
        .map_err(|e| BuildError::Transient(format!("could not push head: {}", e.message())))?;
    for tip in remote_tips {
        let _ = walk.hide(*tip);
    }

    let mut seen_pairs: HashSet<(Option<Oid>, Oid, String)> = HashSet::new();
    let mut trees_visited: usize = 0;
    let mut matches: BTreeMap<String, LeftOutFile> = BTreeMap::new();

    for step in walk {
        let oid = step.map_err(|e| {
            BuildError::Transient(format!("could not walk unpushed commit: {}", e.message()))
        })?;
        let commit = repo.find_commit(oid).map_err(|e| {
            BuildError::Transient(format!("could not load unpushed commit: {}", e.message()))
        })?;
        let commit_tree_oid = commit.tree_id();

        if commit.parent_count() == 0 {
            if !scan_tree_pair(
                repo,
                None,
                commit_tree_oid,
                "",
                &mut seen_pairs,
                &mut trees_visited,
                max_scan_trees,
                compiled_never,
                &mut matches,
            )? {
                return Ok(UnpushedScan::ExceededLimit);
            }
        } else {
            for idx in 0..commit.parent_count() {
                let parent = commit.parent(idx).map_err(|e| {
                    BuildError::Transient(format!("could not load parent commit: {}", e.message()))
                })?;
                if !scan_tree_pair(
                    repo,
                    Some(parent.tree_id()),
                    commit_tree_oid,
                    "",
                    &mut seen_pairs,
                    &mut trees_visited,
                    max_scan_trees,
                    compiled_never,
                    &mut matches,
                )? {
                    return Ok(UnpushedScan::ExceededLimit);
                }
            }
        }
    }

    if matches.is_empty() {
        Ok(UnpushedScan::Clean)
    } else {
        Ok(UnpushedScan::Matched(matches))
    }
}

/// Recursively inspects entries added or modified between `parent_oid` and
/// `child_oid`, skipping identical subtrees and already-seen pairs. Returns
/// `Ok(false)` when `max_scan_trees` is exceeded so the caller fails closed.
#[allow(clippy::too_many_arguments)]
fn scan_tree_pair(
    repo: &Repository,
    parent_oid: Option<Oid>,
    child_oid: Oid,
    prefix: &str,
    seen_pairs: &mut HashSet<(Option<Oid>, Oid, String)>,
    trees_visited: &mut usize,
    max_scan_trees: usize,
    compiled_never: &[ProjectPattern],
    matches: &mut BTreeMap<String, LeftOutFile>,
) -> Result<bool, BuildError> {
    if parent_oid == Some(child_oid) {
        return Ok(true);
    }
    if !seen_pairs.insert((parent_oid, child_oid, prefix.to_string())) {
        return Ok(true);
    }
    *trees_visited += 1;
    if *trees_visited > max_scan_trees {
        return Ok(false);
    }

    let child_tree = repo.find_tree(child_oid).map_err(|e| {
        BuildError::Transient(format!("could not load commit tree: {}", e.message()))
    })?;
    let parent_tree = match parent_oid {
        Some(oid) => Some(repo.find_tree(oid).map_err(|e| {
            BuildError::Transient(format!("could not load parent tree: {}", e.message()))
        })?),
        None => None,
    };

    for entry in child_tree.iter() {
        let name = String::from_utf8_lossy(entry.name_bytes());
        let parent_entry = parent_tree.as_ref().and_then(|t| t.get_name(&name));
        if parent_entry
            .as_ref()
            .is_some_and(|p| p.id() == entry.id() && p.kind() == entry.kind())
        {
            continue;
        }
        let path_str = if prefix.is_empty() {
            name.into_owned()
        } else {
            format!("{prefix}/{name}")
        };
        if entry.kind() == Some(ObjectType::Tree) {
            let parent_sub = parent_entry
                .filter(|p| p.kind() == Some(ObjectType::Tree))
                .map(|p| p.id());
            if !scan_tree_pair(
                repo,
                parent_sub,
                entry.id(),
                &path_str,
                seen_pairs,
                trees_visited,
                max_scan_trees,
                compiled_never,
                matches,
            )? {
                return Ok(false);
            }
        } else if let Some((_, pattern)) = match_never(&path_str, compiled_never) {
            matches.entry(path_str.clone()).or_insert(LeftOutFile {
                path: path_str,
                reason: LeftOutReason::InCommit,
                size: None,
                pattern: Some(pattern),
            });
        }
    }
    Ok(true)
}

fn compute_fast_state(
    workdir: &Path,
    head_oid: Option<Oid>,
    remote_boundary: &[u8; 32],
    never_digest: &[u8; 32],
    limits: SnapshotLimits,
    real_index: &Index,
    statuses: &git2::Statuses<'_>,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    match head_oid {
        Some(oid) => {
            hasher.update([1u8]);
            hasher.update(oid.as_bytes());
        }
        None => hasher.update([0u8]),
    }
    hasher.update(remote_boundary);
    hasher.update(never_digest);
    hasher.update(limits.max_file_bytes.to_be_bytes());
    hasher.update(limits.max_snapshot_bytes.to_be_bytes());
    hasher.update(limits.segment_bytes.to_be_bytes());
    hasher.update((limits.max_untracked_files as u64).to_be_bytes());
    hasher.update((limits.max_scan_trees as u64).to_be_bytes());

    for entry in statuses.iter() {
        let status = entry.status();
        if status == Status::CURRENT {
            continue;
        }
        let path_bytes = entry.path_bytes();
        hasher.update((path_bytes.len() as u32).to_be_bytes());
        hasher.update(path_bytes);
        hasher.update(status.bits().to_be_bytes());

        let path_str = String::from_utf8_lossy(path_bytes);
        let rel = Path::new(path_str.as_ref());
        if let Some(idx_entry) = real_index.get_path(rel, 0) {
            hasher.update([1u8]);
            hasher.update(idx_entry.id.as_bytes());
            hasher.update(idx_entry.mode.to_be_bytes());
        } else {
            hasher.update([0u8]);
        }

        if let Ok(meta) = fs::symlink_metadata(workdir.join(rel)) {
            hasher.update([1u8]);
            hasher.update(meta.len().to_be_bytes());
            hasher.update(file_mode(&meta).to_be_bytes());
            let kind: u8 = if is_symlink_or_reparse(&meta) {
                2
            } else if meta.is_dir() {
                3
            } else if meta.is_file() {
                1
            } else {
                4
            };
            hasher.update([kind]);
            if let Ok(modified) = meta.modified() {
                if let Ok(dur) = modified.duration_since(UNIX_EPOCH) {
                    hasher.update(dur.as_secs().to_be_bytes());
                    hasher.update(dur.subsec_nanos().to_be_bytes());
                }
            }
        } else {
            hasher.update([0u8]);
        }
    }
    hasher.finalize().into()
}

fn collect_remote_tips(repo: &Repository) -> Vec<Oid> {
    let mut tips = BTreeSet::new();
    if let Ok(references) = repo.references_glob("refs/remotes/*") {
        for reference in references.flatten() {
            if let Ok(commit) = reference.peel_to_commit() {
                tips.insert(commit.id());
            }
        }
    }
    tips.into_iter().collect()
}

fn has_unpushed_commits(repo: &Repository, head: Oid, remote_tips: &[Oid]) -> bool {
    let Ok(mut walk) = repo.revwalk() else {
        return false;
    };
    if walk.push(head).is_err() {
        return false;
    }
    for tip in remote_tips {
        let _ = walk.hide(*tip);
    }
    walk.next().is_some_and(|step| step.is_ok())
}

fn copy_clean_index(real: &Index) -> Result<Index, BuildError> {
    let mut copy = Index::new()
        .map_err(|e| BuildError::Transient(format!("could not create index: {}", e.message())))?;
    for entry in real.iter() {
        let stage = (entry.flags & 0x3000) >> 12;
        if stage == 0 {
            copy.add(&entry).map_err(|e| {
                BuildError::Transient(format!("could not copy index entry: {}", e.message()))
            })?;
        } else if stage == 2 {
            // Keep "ours" normalized to stage 0 so write_tree succeeds mid-conflict.
            let mut normalized = entry;
            normalized.flags &= !0x3000;
            copy.add(&normalized).map_err(|e| {
                BuildError::Transient(format!("could not copy conflicted entry: {}", e.message()))
            })?;
        }
    }
    Ok(copy)
}

fn reset_to_head(index: &mut Index, head_tree: Option<&Tree<'_>>, rel: &Path) {
    let _ = index.remove_path(rel);
    if let Some(tree) = head_tree {
        if let Ok(entry) = tree.get_path(rel) {
            let _ = put_index_entry(index, rel, entry.id(), entry.filemode() as u32, 0);
        }
    }
}

fn put_index_entry(
    index: &mut Index,
    rel: &Path,
    oid: Oid,
    mode: u32,
    file_size: u32,
) -> Result<(), BuildError> {
    let path_bytes = rel.to_string_lossy().replace('\\', "/").into_bytes();
    let entry = IndexEntry {
        ctime: IndexTime::new(0, 0),
        mtime: IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode,
        uid: 0,
        gid: 0,
        file_size,
        id: oid,
        flags: 0,
        flags_extended: 0,
        path: path_bytes,
    };
    index.add(&entry).map_err(|e| {
        BuildError::Transient(format!("could not update snapshot index: {}", e.message()))
    })
}

#[cfg(unix)]
fn file_mode(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    if meta.permissions().mode() & 0o111 != 0 {
        0o100755
    } else {
        0o100644
    }
}

#[cfg(not(unix))]
fn file_mode(_meta: &fs::Metadata) -> u32 {
    0o100644
}

#[cfg(windows)]
fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    meta.file_type().is_symlink() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

fn is_absolute_link_target(target: &str) -> bool {
    let bytes = target.as_bytes();
    Path::new(target).is_absolute()
        || target.starts_with('/')
        || target.starts_with('\\')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

fn is_lfs_path(repo: &Repository, rel: &Path) -> bool {
    matches!(
        repo.get_attr(rel, "filter", AttrCheckFlags::FILE_THEN_INDEX)
            .map(AttrValue::from_string),
        Ok(AttrValue::String("lfs"))
    )
}

fn is_lfs_pointer(bytes: &[u8]) -> bool {
    bytes.len() as u64 <= LFS_POINTER_MAX_BYTES && bytes.starts_with(LFS_POINTER_PREFIX)
}

fn lfs_pointer_size(bytes: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(bytes).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("size ") {
            return rest.trim().parse::<u64>().ok();
        }
    }
    None
}

fn make_lfs_pointer_bytes(content: &[u8]) -> Vec<u8> {
    let digest = Sha256::digest(content);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{hex}\nsize {}\n",
        content.len()
    )
    .into_bytes()
}

/// Reads an LFS file on disk as a canonical LFS pointer without loading the
/// whole file into memory, returning `(pointer_bytes, object_size)`.
fn read_lfs_pointer(abs: &Path, file_len: u64) -> std::io::Result<(Vec<u8>, Option<u64>)> {
    if file_len <= LFS_POINTER_MAX_BYTES {
        let bytes = fs::read(abs)?;
        if is_lfs_pointer(&bytes) {
            let size = lfs_pointer_size(&bytes);
            return Ok((bytes, size));
        }
        return Ok((make_lfs_pointer_bytes(&bytes), Some(bytes.len() as u64)));
    }
    let mut file = File::open(abs)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let pointer =
        format!("version https://git-lfs.github.com/spec/v1\noid sha256:{hex}\nsize {total}\n")
            .into_bytes();
    Ok((pointer, Some(total)))
}

fn hash_oids(oids: &[Oid]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for oid in oids {
        hasher.update(oid.as_bytes());
    }
    hasher.finalize().into()
}

fn hash_strings(items: &[String]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for item in items {
        hasher.update((item.len() as u32).to_be_bytes());
        hasher.update(item.as_bytes());
    }
    hasher.finalize().into()
}

fn hash_left_out(left_out: &BTreeMap<String, LeftOutFile>, extra: u64) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(extra.to_be_bytes());
    for file in left_out.values() {
        hasher.update((file.path.len() as u32).to_be_bytes());
        hasher.update(file.path.as_bytes());
        hasher.update([file.reason.tag()]);
        match file.size {
            Some(sz) => {
                hasher.update([1u8]);
                hasher.update(sz.to_be_bytes());
            }
            None => hasher.update([0u8]),
        }
        match &file.pattern {
            Some(pat) => {
                hasher.update([1u8]);
                hasher.update((pat.len() as u32).to_be_bytes());
                hasher.update(pat.as_bytes());
            }
            None => hasher.update([0u8]),
        }
    }
    hasher.finalize().into()
}

/// Matches `path` against [`FIXED_NEVER_CARRY`] and then the project's
/// `never` patterns. Returns the reason and the matching pattern text.
pub fn match_never_path(path: &str, project_never: &[String]) -> Option<(LeftOutReason, String)> {
    let compiled: Vec<ProjectPattern> = project_never
        .iter()
        .filter_map(|raw| ProjectPattern::parse(raw))
        .collect();
    match_never(path, &compiled)
}

fn match_never(path: &str, project_never: &[ProjectPattern]) -> Option<(LeftOutReason, String)> {
    let normalized = normalize_path(path);
    let parts: Vec<&str> = normalized.split('/').collect();
    // Match a directory named `.env` at any depth (e.g. `config/.env/x`).
    if parts.len() > 1
        && parts[..parts.len() - 1]
            .iter()
            .any(|part| part.eq_ignore_ascii_case(".env"))
    {
        return Some((LeftOutReason::NeverCarry, ".env".to_string()));
    }
    let basename = parts.last().copied().unwrap_or(&normalized);
    let base_lower = basename.to_ascii_lowercase();
    let is_template = TEMPLATE_SUFFIXES
        .iter()
        .any(|suffix| base_lower.ends_with(suffix));
    for pattern in FIXED_NEVER_CARRY {
        if *pattern == ".env.*" && is_template {
            continue;
        }
        if glob_segment_match(pattern, &base_lower) {
            return Some((LeftOutReason::NeverCarry, (*pattern).to_string()));
        }
    }
    for pattern in project_never {
        if pattern.matches(&normalized) {
            return Some((LeftOutReason::ProjectNever, pattern.raw.clone()));
        }
    }
    None
}

fn normalize_path(path: &str) -> String {
    let mut s = path.replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    while let Some(rest) = s.strip_prefix('/') {
        s = rest.to_string();
    }
    s
}

struct ProjectPattern {
    raw: String,
    pattern: String,
    anchored: bool,
    dir_only: bool,
    has_slash: bool,
}

impl ProjectPattern {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return None;
        }
        let mut s = trimmed.replace('\\', "/");
        let anchored = s.starts_with('/');
        if anchored {
            s = s.trim_start_matches('/').to_string();
        }
        let dir_only = s.ends_with('/');
        if dir_only {
            s = s.trim_end_matches('/').to_string();
        }
        if s.is_empty() {
            return None;
        }
        let has_slash = s.contains('/');
        Some(Self {
            raw: trimmed.to_string(),
            pattern: s.to_ascii_lowercase(),
            anchored,
            dir_only,
            has_slash,
        })
    }

    fn matches(&self, path: &str) -> bool {
        let lower = path.to_ascii_lowercase();
        if self.dir_only {
            // A directory pattern matches any file under a matching directory prefix.
            let parts: Vec<&str> = lower.split('/').collect();
            if parts.len() < 2 {
                return false;
            }
            if self.anchored || self.has_slash {
                for end in 1..parts.len() {
                    let prefix = parts[..end].join("/");
                    if glob_path_match(&self.pattern, &prefix) {
                        return true;
                    }
                }
                false
            } else {
                parts[..parts.len() - 1]
                    .iter()
                    .any(|part| glob_segment_match(&self.pattern, part))
            }
        } else if self.anchored || self.has_slash {
            glob_path_match(&self.pattern, &lower)
        } else {
            let basename = lower.rsplit('/').next().unwrap_or(&lower);
            glob_segment_match(&self.pattern, basename)
        }
    }
}

/// Glob matching within one path segment (`*` does not cross `/`, `?` matches one char).
fn glob_segment_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let mut dp = vec![false; t.len() + 1];
    dp[0] = true;
    for pc in p {
        let mut next = vec![false; t.len() + 1];
        if pc == '*' {
            let mut seen = false;
            for j in 0..=t.len() {
                seen |= dp[j];
                next[j] = seen;
            }
        } else {
            for j in 0..t.len() {
                if dp[j] && (pc == '?' || pc == t[j]) {
                    next[j + 1] = true;
                }
            }
        }
        dp = next;
    }
    dp[t.len()]
}

/// Glob matching across path segments, supporting `**`, `*` (single segment) and `?`.
fn glob_path_match(pattern: &str, path: &str) -> bool {
    let pat_segs: Vec<&str> = pattern.split('/').collect();
    let path_segs: Vec<&str> = path.split('/').collect();
    let mut dp = vec![false; path_segs.len() + 1];
    dp[0] = true;
    for pseg in pat_segs {
        let mut next = vec![false; path_segs.len() + 1];
        if pseg == "**" {
            let mut seen = false;
            for j in 0..=path_segs.len() {
                seen |= dp[j];
                next[j] = seen;
            }
        } else {
            for j in 0..path_segs.len() {
                if dp[j] && glob_segment_match(pseg, path_segs[j]) {
                    next[j + 1] = true;
                }
            }
        }
        dp = next;
    }
    dp[path_segs.len()]
}

#[cfg(test)]
#[path = "work_snapshot_tests.rs"]
mod tests;
