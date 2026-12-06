use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::account_crypto::envelope::{open_segment, seal_compressed_segment, SegmentPlace};
use crate::account_crypto::keyring::{EpochKey, EpochKeys};
use crate::account_crypto::wire::Id;
use crate::scratch::Scratch;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = crate::git::command(dir)
        .args(args)
        .output()
        .expect("git must be installed");
    assert!(
        output.status.success(),
        "git {:?} failed in {}: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Creates a remote bare repository and a local clone with one initial pushed
/// commit on `main`.
fn repo_with_remote(name: &str) -> (Scratch, PathBuf, PathBuf) {
    let root = Scratch::new(&format!("work-snapshot-{name}"));
    let remote = root.join("remote.git");
    let local = root.join("local");
    fs::create_dir_all(&remote).unwrap();
    fs::create_dir_all(&local).unwrap();
    git(&remote, &["init", "--bare", "-q", "-b", "main"]);
    git(&local, &["init", "-q", "-b", "main"]);
    git(&local, &["config", "user.email", "test@example.com"]);
    git(&local, &["config", "user.name", "Test"]);
    git(
        &local,
        &["remote", "add", "origin", &remote.to_string_lossy()],
    );
    fs::write(local.join("README.md"), "hello\n").unwrap();
    fs::write(local.join("keep.txt"), "base\n").unwrap();
    git(&local, &["add", "-A"]);
    git(&local, &["commit", "-qm", "initial"]);
    git(&local, &["push", "-q", "-u", "origin", "main"]);
    (root, remote, local)
}

/// Decompresses all segments back into raw bundle bytes and fetches them into a
/// fresh clone of `remote`, returning the fresh clone path.
fn unbundle_into_clone(root: &Path, remote: &Path, built: &BuiltSnapshot) -> PathBuf {
    let mut bundle = Vec::new();
    for seg in &built.segments {
        bundle.extend_from_slice(&zstd::decode_all(seg.as_slice()).unwrap());
    }
    let bundle_file = root.join(format!("out-{}.bundle", uuid::Uuid::new_v4()));
    fs::write(&bundle_file, &bundle).unwrap();
    let dest = root.join(format!("clone-{}", uuid::Uuid::new_v4()));
    git(
        root,
        &[
            "clone",
            "-q",
            &remote.to_string_lossy(),
            &dest.to_string_lossy(),
        ],
    );
    git(&dest, &["bundle", "verify", &bundle_file.to_string_lossy()]);
    git(
        &dest,
        &[
            "fetch",
            "-q",
            &bundle_file.to_string_lossy(),
            "refs/chord/*:refs/chord/*",
        ],
    );
    dest
}

fn tree_files(repo: &Path, rev: &str) -> BTreeSet<String> {
    let out = git(repo, &["ls-tree", "-r", "--name-only", rev]);
    out.lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

fn pseudo_random(len: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut x = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    while out.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(len);
    out
}

#[test]
fn captures_unpushed_commits_staged_and_working_tree_without_touching_repo() {
    let (root, remote, local) = repo_with_remote("roundtrip");

    // 1. One unpushed commit.
    fs::write(local.join("committed.txt"), "unpushed commit\n").unwrap();
    git(&local, &["add", "committed.txt"]);
    git(&local, &["commit", "-qm", "local work"]);
    let head_sha = git(&local, &["rev-parse", "HEAD"]);

    // 2. Staged change (and a further unstaged edit on the same file).
    fs::write(local.join("keep.txt"), "staged version\n").unwrap();
    git(&local, &["add", "keep.txt"]);
    fs::write(local.join("keep.txt"), "working tree version\n").unwrap();

    // 3. Untracked binary file and deleted tracked file.
    fs::write(local.join("icon.bin"), [0u8, 1, 2, 255, 0, 42]).unwrap();
    fs::remove_file(local.join("README.md")).unwrap();

    // Snapshot the real .git directory entries before building.
    let refs_before = git(&local, &["for-each-ref"]);
    let status_before = git(&local, &["status", "--porcelain=v1"]);

    let outcome = build(&local, &[], SnapshotLimits::default(), None).unwrap();
    let SnapshotOutcome::Ready(built) = outcome else {
        panic!("expected Ready, got {outcome:?}");
    };
    assert!(built.left_out.is_empty());
    assert_eq!(built.left_out_more, 0);

    // Source repo refs and status are untouched.
    assert_eq!(git(&local, &["for-each-ref"]), refs_before);
    assert_eq!(git(&local, &["status", "--porcelain=v1"]), status_before);

    // Repeating with the same key returns Unchanged.
    let again = build(&local, &[], SnapshotLimits::default(), Some(&built.key)).unwrap();
    assert!(matches!(again, SnapshotOutcome::Unchanged));

    // Unbundle into a fresh clone of remote and verify every ref and blob.
    let dest = unbundle_into_clone(&root, &remote, &built);
    assert_eq!(git(&dest, &["rev-parse", REF_HEAD]), head_sha);
    assert_eq!(
        git(&dest, &["show", &format!("{REF_HEAD}:committed.txt")]),
        "unpushed commit"
    );
    assert_eq!(
        git(&dest, &["show", &format!("{REF_STAGED}:keep.txt")]),
        "staged version"
    );
    assert_eq!(
        git(&dest, &["show", &format!("{REF_WORKTREE}:keep.txt")]),
        "working tree version"
    );
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains("icon.bin"));
    assert!(!wt_files.contains("README.md"));
    let staged_files = tree_files(&dest, REF_STAGED);
    assert!(!staged_files.contains("icon.bin"));
    assert!(staged_files.contains("README.md"));
}

#[test]
fn clean_and_pushed_checkout_needs_no_snapshot() {
    let (_root, _remote, local) = repo_with_remote("clean");
    let outcome = build(&local, &[], SnapshotLimits::default(), None).unwrap();
    assert!(matches!(outcome, SnapshotOutcome::NothingToCarry));
}

#[test]
fn fixed_never_carry_secrets_and_project_never_patterns_never_leave() {
    let (root, remote, local) = repo_with_remote("secrets");

    // Create every fixed never-carry pattern, plus case variants and nested paths.
    fs::create_dir_all(local.join("apps/web")).unwrap();
    fs::create_dir_all(local.join("certs")).unwrap();
    fs::create_dir_all(local.join("ssh")).unwrap();
    fs::create_dir_all(local.join("private")).unwrap();

    let secrets: &[(&str, &str)] = &[
        (".env", "SECRET_ROOT_ENV_TOKEN"),
        ("apps/web/.env.local", "SECRET_NESTED_ENV_LOCAL"),
        (".ENV.production", "SECRET_UPPER_ENV"),
        ("certs/server.pem", "SECRET_PEM_MATERIAL"),
        ("tls.key", "SECRET_KEY_MATERIAL"),
        ("ssh/id_rsa", "SECRET_RSA_PRIVATE"),
        ("ssh/id_rsa.pub", "SECRET_RSA_PUBLIC"),
        ("keystore.p12", "SECRET_P12_ARCHIVE"),
        ("private/tokens.txt", "SECRET_PROJECT_DIR_NEVER"),
        ("notes.secret", "SECRET_PROJECT_EXT_NEVER"),
    ];
    for (rel, body) in secrets {
        fs::write(local.join(rel), body).unwrap();
    }
    // Even if the user force-staged `.env` and `tls.key`, they must never travel.
    git(&local, &["add", "-f", ".env", "tls.key"]);
    // Include one legitimate file so the bundle has real worktree content.
    fs::write(local.join("feature.rs"), "pub fn ok() {}\n").unwrap();

    let project_never = vec!["private/".into(), "*.secret".into()];
    let SnapshotOutcome::Ready(built) =
        build(&local, &project_never, SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready");
    };

    // Unbundle and verify zero secret files or secret bytes exist in the bundle.
    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    let staged_files = tree_files(&dest, REF_STAGED);
    assert!(wt_files.contains("feature.rs"));
    for (rel, body) in secrets {
        assert!(!wt_files.contains(*rel), "{rel} leaked into worktree");
        assert!(!staged_files.contains(*rel), "{rel} leaked into staged");
        for seg in &built.segments {
            let raw = zstd::decode_all(seg.as_slice()).unwrap();
            assert!(
                !raw.windows(body.len()).any(|w| w == body.as_bytes()),
                "secret bytes for {rel} leaked into bundle"
            );
        }
    }

    // Every held-back secret is named with its reason and pattern.
    let by_path: BTreeMap<&str, &LeftOutFile> = built
        .left_out
        .iter()
        .map(|item| (item.path.as_str(), item))
        .collect();
    assert_eq!(by_path[".env"].reason, LeftOutReason::NeverCarry);
    assert_eq!(by_path[".env"].pattern.as_deref(), Some(".env"));
    assert_eq!(
        by_path["apps/web/.env.local"].reason,
        LeftOutReason::NeverCarry
    );
    assert_eq!(
        by_path["apps/web/.env.local"].pattern.as_deref(),
        Some(".env.*")
    );
    assert_eq!(
        by_path["certs/server.pem"].reason,
        LeftOutReason::NeverCarry
    );
    assert_eq!(by_path["tls.key"].reason, LeftOutReason::NeverCarry);
    assert_eq!(by_path["ssh/id_rsa"].reason, LeftOutReason::NeverCarry);
    assert_eq!(by_path["ssh/id_rsa.pub"].reason, LeftOutReason::NeverCarry);
    assert_eq!(by_path["keystore.p12"].reason, LeftOutReason::NeverCarry);
    assert_eq!(
        by_path["private/tokens.txt"].reason,
        LeftOutReason::ProjectNever
    );
    assert_eq!(
        by_path["private/tokens.txt"].pattern.as_deref(),
        Some("private/")
    );
    assert_eq!(by_path["notes.secret"].reason, LeftOutReason::ProjectNever);
    assert_eq!(by_path["notes.secret"].pattern.as_deref(), Some("*.secret"));
}

#[test]
fn git_ignored_files_never_travel_at_any_level() {
    let (root, remote, local) = repo_with_remote("gitignore");

    // 1. Root .gitignore
    fs::write(local.join(".gitignore"), "dist/\n*.log\n").unwrap();
    // 2. Nested .gitignore
    fs::create_dir_all(local.join("sub")).unwrap();
    fs::write(local.join("sub/.gitignore"), "generated.tmp\n").unwrap();
    // 3. .git/info/exclude
    fs::write(local.join(".git/info/exclude"), "local-only.txt\n").unwrap();
    // 4. Global excludes via core.excludesFile
    let global_ignore = root.join("global-ignore");
    fs::write(&global_ignore, "*.globalignore\n").unwrap();
    git(
        &local,
        &[
            "config",
            "core.excludesFile",
            &global_ignore.to_string_lossy(),
        ],
    );

    fs::create_dir_all(local.join("dist")).unwrap();
    fs::write(local.join("dist/bundle.js"), "IGNORED_DIST_CONTENT").unwrap();
    fs::write(local.join("debug.log"), "IGNORED_LOG_CONTENT").unwrap();
    fs::write(local.join("sub/generated.tmp"), "IGNORED_NESTED_CONTENT").unwrap();
    fs::write(local.join("local-only.txt"), "IGNORED_EXCLUDE_CONTENT").unwrap();
    fs::write(local.join("scratch.globalignore"), "IGNORED_GLOBAL_CONTENT").unwrap();
    // Ignored .env stays silently ignored by git, never travels.
    fs::write(local.join(".gitignore"), "dist/\n*.log\n.env\n").unwrap();
    fs::write(local.join(".env"), "IGNORED_ENV_SECRET").unwrap();

    fs::write(local.join("real.txt"), "carry me\n").unwrap();

    let SnapshotOutcome::Ready(built) =
        build(&local, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready");
    };
    assert!(
        built.left_out.is_empty(),
        "git-ignored files should not appear in left_out: {:?}",
        built.left_out
    );

    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains("real.txt"));
    for ignored in [
        "dist/bundle.js",
        "debug.log",
        "sub/generated.tmp",
        "local-only.txt",
        "scratch.globalignore",
        ".env",
    ] {
        assert!(!wt_files.contains(ignored), "{ignored} leaked into bundle");
    }
}

#[test]
fn single_file_over_limit_is_left_out_with_size() {
    let (root, remote, local) = repo_with_remote("file-cap");
    fs::write(local.join("small.txt"), "ok\n").unwrap();
    fs::write(local.join("huge.bin"), vec![b'x'; 2048]).unwrap();
    fs::write(local.join("keep.txt"), vec![b'y'; 2048]).unwrap();

    let limits = SnapshotLimits {
        max_file_bytes: 1024,
        ..SnapshotLimits::default()
    };
    let SnapshotOutcome::Ready(built) = build(&local, &[], limits, None).unwrap() else {
        panic!("expected Ready");
    };

    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains("small.txt"));
    assert!(!wt_files.contains("huge.bin"));
    // Modified tracked file over limit stays at its committed HEAD content.
    assert_eq!(
        git(&dest, &["show", &format!("{REF_WORKTREE}:keep.txt")]),
        "base"
    );

    assert_eq!(built.left_out.len(), 2);
    assert_eq!(built.left_out[0].path, "huge.bin");
    assert_eq!(built.left_out[0].reason, LeftOutReason::TooLarge);
    assert_eq!(built.left_out[0].size, Some(2048));
    assert_eq!(built.left_out[1].path, "keep.txt");
    assert_eq!(built.left_out[1].reason, LeftOutReason::TooLarge);
    assert_eq!(built.left_out[1].size, Some(2048));
}

#[test]
fn snapshot_over_total_cap_drops_largest_untracked_files_first_then_refuses_tracked() {
    let (root, remote, local) = repo_with_remote("total-cap");
    fs::write(local.join("small.txt"), "hello\n").unwrap();
    fs::write(local.join("big-a.bin"), pseudo_random(12_000, 1)).unwrap();
    fs::write(local.join("big-b.bin"), pseudo_random(8_000, 2)).unwrap();

    let limits = SnapshotLimits {
        max_file_bytes: 1024 * 1024,
        max_snapshot_bytes: 10_000,
        segment_bytes: DEFAULT_SEGMENT_BYTES,
        ..SnapshotLimits::default()
    };
    let SnapshotOutcome::Ready(built) = build(&local, &[], limits, None).unwrap() else {
        panic!("expected Ready after dropping largest untracked file");
    };
    assert!(built.compressed_size <= 10_000);
    assert_eq!(built.left_out.len(), 1);
    assert_eq!(built.left_out[0].path, "big-a.bin");
    assert_eq!(built.left_out[0].reason, LeftOutReason::SnapshotLimit);
    assert_eq!(built.left_out[0].size, Some(12_000));

    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains("small.txt"));
    assert!(wt_files.contains("big-b.bin"));
    assert!(!wt_files.contains("big-a.bin"));

    // Now commit a large unpushed blob so tracked/committed data alone exceeds the cap.
    fs::remove_file(local.join("big-a.bin")).unwrap();
    fs::remove_file(local.join("big-b.bin")).unwrap();
    fs::write(local.join("committed-big.bin"), pseudo_random(20_000, 3)).unwrap();
    git(&local, &["add", "committed-big.bin"]);
    git(&local, &["commit", "-qm", "huge commit"]);

    let outcome = build(&local, &[], limits, None).unwrap();
    assert!(
        matches!(outcome, SnapshotOutcome::TooLarge { compressed_size, .. } if compressed_size > 10_000),
        "expected TooLarge, got {outcome:?}"
    );
}

#[test]
fn multi_segment_compression_roundtrips_through_envelope_crypto() {
    let (root, remote, local) = repo_with_remote("multi-seg");
    fs::write(local.join("blob.bin"), pseudo_random(18_000, 7)).unwrap();

    let limits = SnapshotLimits {
        max_file_bytes: 1024 * 1024,
        max_snapshot_bytes: 1024 * 1024,
        segment_bytes: 6_000,
        ..SnapshotLimits::default()
    };
    let SnapshotOutcome::Ready(built) = build(&local, &[], limits, None).unwrap() else {
        panic!("expected Ready");
    };
    assert!(
        built.segments.len() >= 3,
        "expected multiple segments, got {}",
        built.segments.len()
    );

    let mut key_bytes = [42u8; 32];
    let keys = EpochKeys::from_keys(vec![EpochKey::from_bytes(1, &mut key_bytes)]).unwrap();
    let account = Id::from([1u8; 16]);
    let stream = Id::from([2u8; 16]);

    let mut reassembled = Vec::new();
    for (idx, compressed) in built.segments.iter().enumerate() {
        let place = SegmentPlace {
            account: &account,
            session: &stream,
            seq: idx as u32 + 1,
            base: true,
        };
        let sealed = seal_compressed_segment(&keys, &place, compressed).unwrap();
        assert!(
            sealed.len() as u64 <= limits.segment_bytes,
            "segment {} exceeded limit: {} > {}",
            idx + 1,
            sealed.len(),
            limits.segment_bytes
        );
        let opened = open_segment(&keys, &place, &sealed).unwrap();
        reassembled.extend_from_slice(&opened);
    }

    // Verify the reassembled bundle is a valid git bundle containing blob.bin.
    let bundle_file = root.join("reassembled.bundle");
    fs::write(&bundle_file, &reassembled).unwrap();
    let dest = root.join("clone-multi");
    git(
        &root,
        &[
            "clone",
            "-q",
            &remote.to_string_lossy(),
            &dest.to_string_lossy(),
        ],
    );
    git(&dest, &["bundle", "verify", &bundle_file.to_string_lossy()]);
    git(
        &dest,
        &[
            "fetch",
            "-q",
            &bundle_file.to_string_lossy(),
            "refs/chord/*:refs/chord/*",
        ],
    );
    assert!(tree_files(&dest, REF_WORKTREE).contains("blob.bin"));
}

#[test]
fn lfs_files_travel_as_pointers_and_are_named() {
    let (root, remote, local) = repo_with_remote("lfs");
    fs::write(
        local.join(".gitattributes"),
        "*.psd filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    let payload = pseudo_random(4096, 99);
    fs::write(local.join("hero.psd"), &payload).unwrap();

    // Even when the file exceeds max_file_bytes, LFS travels as a small pointer.
    let limits = SnapshotLimits {
        max_file_bytes: 1024,
        ..SnapshotLimits::default()
    };
    let SnapshotOutcome::Ready(built) = build(&local, &[], limits, None).unwrap() else {
        panic!("expected Ready");
    };
    assert_eq!(built.left_out.len(), 1);
    assert_eq!(built.left_out[0].path, "hero.psd");
    assert_eq!(built.left_out[0].reason, LeftOutReason::Lfs);
    assert_eq!(built.left_out[0].size, Some(4096));

    let dest = unbundle_into_clone(&root, &remote, &built);
    let shown = git(&dest, &["show", &format!("{REF_WORKTREE}:hero.psd")]);
    assert!(shown.starts_with("version https://git-lfs.github.com/spec/v1"));
    assert!(shown.contains("size 4096"));
}

#[test]
fn unborn_head_and_linked_worktree_both_bundle_cleanly() {
    let scratch = Scratch::new("work-snapshot-unborn");
    git(&scratch, &["init", "-q", "-b", "main"]);
    fs::write(scratch.join("hello.txt"), "brand new\n").unwrap();
    let SnapshotOutcome::Ready(built) =
        build(&scratch, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready for unborn HEAD");
    };
    assert!(built.key.head.is_none());

    // Linked worktree
    let (root, remote, local) = repo_with_remote("worktree");
    let wt = root.join("wt-feat");
    git(
        &local,
        &["worktree", "add", "-q", "-b", "feat", &wt.to_string_lossy()],
    );
    fs::write(wt.join("wt-only.txt"), "from worktree\n").unwrap();
    let SnapshotOutcome::Ready(wt_built) =
        build(&wt, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready for worktree");
    };
    let dest = unbundle_into_clone(&root, &remote, &wt_built);
    assert!(tree_files(&dest, REF_WORKTREE).contains("wt-only.txt"));
}

#[cfg(unix)]
#[test]
fn special_and_unreadable_files_never_travel_and_unreadable_are_named() {
    use std::os::unix::fs::PermissionsExt;

    let (root, remote, local) = repo_with_remote("unreadable");
    let fifo = local.join("pipe.sock");
    let c_path = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo should succeed");

    let locked = local.join("locked.txt");
    fs::write(&locked, "cannot read me\n").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    fs::write(local.join("normal.txt"), "hi\n").unwrap();

    let outcome = build(&local, &[], SnapshotLimits::default(), None);
    // Restore permissions before any assertion so Scratch cleanup always succeeds.
    let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o644));

    let SnapshotOutcome::Ready(built) = outcome.unwrap() else {
        panic!("expected Ready");
    };
    assert_eq!(built.left_out.len(), 1);
    assert_eq!(built.left_out[0].path, "locked.txt");
    assert_eq!(built.left_out[0].reason, LeftOutReason::Unreadable);

    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains("normal.txt"));
    assert!(!wt_files.contains("pipe.sock"));
    assert!(!wt_files.contains("locked.txt"));
}

#[test]
fn submodule_contents_and_uncommitted_changes_stay_behind() {
    let (root, remote, local) = repo_with_remote("submodule");
    let sub_origin = root.join("sub.git");
    fs::create_dir_all(&sub_origin).unwrap();
    git(&sub_origin, &["init", "-q", "-b", "main"]);
    git(&sub_origin, &["config", "user.email", "test@example.com"]);
    git(&sub_origin, &["config", "user.name", "Test"]);
    fs::write(sub_origin.join("inside.txt"), "SUBMODULE_SECRET_BODY\n").unwrap();
    git(&sub_origin, &["add", "-A"]);
    git(&sub_origin, &["commit", "-qm", "sub initial"]);

    git(
        &local,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &sub_origin.to_string_lossy(),
            "vendor/sub",
        ],
    );
    git(&local, &["commit", "-qm", "add submodule"]);
    git(&local, &["push", "-q", "origin", "main"]);

    // Dirty the submodule (including a nested `.env` inside the submodule) and add a normal file.
    fs::write(local.join("vendor/sub/dirty.txt"), "DIRTY_SUBMODULE_TEXT\n").unwrap();
    fs::create_dir_all(local.join("vendor/sub/deep")).unwrap();
    fs::write(
        local.join("vendor/sub/deep/.env"),
        "SUBMODULE_DEEP_ENV_SECRET=1\n",
    )
    .unwrap();
    fs::write(local.join("main-edit.txt"), "outer change\n").unwrap();

    let SnapshotOutcome::Ready(built) =
        build(&local, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready");
    };
    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains("main-edit.txt"));
    assert!(wt_files.contains("vendor/sub"));
    assert!(!wt_files.contains("vendor/sub/dirty.txt"));
    assert!(!wt_files.contains("vendor/sub/inside.txt"));
    assert!(!wt_files.contains("vendor/sub/deep/.env"));
    for seg in &built.segments {
        let raw = zstd::decode_all(seg.as_slice()).unwrap();
        assert!(!raw
            .windows(b"DIRTY_SUBMODULE_TEXT".len())
            .any(|w| w == b"DIRTY_SUBMODULE_TEXT"));
        assert!(!raw
            .windows(b"SUBMODULE_DEEP_ENV_SECRET".len())
            .any(|w| w == b"SUBMODULE_DEEP_ENV_SECRET"));
    }
}

#[test]
fn unpushed_commit_with_secret_holds_back_whole_checkout() {
    let (_root, _remote, local) = repo_with_remote("in-commit");
    fs::write(local.join(".env"), "COMMITTED_SECRET=topsecret\n").unwrap();
    fs::write(local.join("code.rs"), "pub fn a() {}\n").unwrap();
    git(&local, &["add", ".env", "code.rs"]);
    git(&local, &["commit", "-qm", "accidentally commit secret"]);

    let outcome = build(&local, &[], SnapshotLimits::default(), None).unwrap();
    let SnapshotOutcome::HeldBack {
        key,
        left_out,
        left_out_more,
    } = outcome
    else {
        panic!("expected HeldBack, got {outcome:?}");
    };
    assert_eq!(left_out_more, 0);
    assert_eq!(left_out.len(), 1);
    assert_eq!(left_out[0].path, ".env");
    assert_eq!(left_out[0].reason, LeftOutReason::InCommit);
    assert_eq!(left_out[0].pattern.as_deref(), Some(".env"));

    // Repeating with the cached key returns Unchanged.
    assert!(matches!(
        build(&local, &[], SnapshotLimits::default(), Some(&key)).unwrap(),
        SnapshotOutcome::Unchanged
    ));

    // Even if a later unpushed commit deletes `.env`, the earlier unpushed
    // commit still contains the blob, so the range remains HeldBack.
    fs::remove_file(local.join(".env")).unwrap();
    git(&local, &["add", "-A"]);
    git(&local, &["commit", "-qm", "remove secret in follow-up"]);
    let outcome2 = build(&local, &[], SnapshotLimits::default(), Some(&key)).unwrap();
    assert!(matches!(outcome2, SnapshotOutcome::HeldBack { .. }));
}

#[test]
fn force_staged_ignored_file_is_held_back_with_ignored_reason() {
    let (root, remote, local) = repo_with_remote("force-ignored");
    fs::write(local.join(".gitignore"), "secrets/\n").unwrap();
    git(&local, &["add", ".gitignore"]);
    git(&local, &["commit", "-qm", "ignore secrets dir"]);
    git(&local, &["push", "-q", "origin", "main"]);

    fs::create_dir_all(local.join("secrets")).unwrap();
    fs::write(local.join("secrets/token.txt"), "FORCE_STAGED_TOKEN\n").unwrap();
    fs::write(local.join("secrets/.env"), "FORCE_STAGED_ENV\n").unwrap();
    fs::write(local.join("ok.txt"), "safe change\n").unwrap();
    git(&local, &["add", "-f", "secrets/token.txt", "secrets/.env"]);

    let SnapshotOutcome::Ready(built) =
        build(&local, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready");
    };
    let by_path: BTreeMap<&str, &LeftOutFile> = built
        .left_out
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect();
    assert_eq!(by_path["secrets/token.txt"].reason, LeftOutReason::Ignored);
    assert_eq!(by_path["secrets/.env"].reason, LeftOutReason::NeverCarry);

    let dest = unbundle_into_clone(&root, &remote, &built);
    assert!(!tree_files(&dest, REF_STAGED).contains("secrets/token.txt"));
    assert!(!tree_files(&dest, REF_WORKTREE).contains("secrets/token.txt"));
    assert!(!tree_files(&dest, REF_STAGED).contains("secrets/.env"));
    assert!(tree_files(&dest, REF_WORKTREE).contains("ok.txt"));
    for seg in &built.segments {
        let raw = zstd::decode_all(seg.as_slice()).unwrap();
        assert!(!raw
            .windows(b"FORCE_STAGED_TOKEN".len())
            .any(|w| w == b"FORCE_STAGED_TOKEN"));
    }
}

#[test]
fn tracked_template_files_travel_and_dot_env_directory_is_held_back() {
    let (root, remote, local) = repo_with_remote("templates-and-dir");
    fs::write(local.join(".env.example"), "FOO=\n").unwrap();
    fs::write(local.join(".env.sample"), "BAR=\n").unwrap();
    fs::write(local.join(".env.template"), "BAZ=\n").unwrap();
    git(
        &local,
        &["add", ".env.example", ".env.sample", ".env.template"],
    );
    git(&local, &["commit", "-qm", "add templates"]);
    git(&local, &["push", "-q", "origin", "main"]);

    // Modify tracked templates, add an untracked `.env.example`, and add a file inside a `.env` directory.
    fs::write(local.join(".env.example"), "FOO=placeholder\n").unwrap();
    fs::write(local.join(".env.sample"), "BAR=placeholder\n").unwrap();
    fs::write(local.join(".env.template"), "BAZ=placeholder\n").unwrap();
    fs::create_dir_all(local.join("sub")).unwrap();
    fs::write(local.join("sub/.env.example"), "UNTRACKED_TEMPLATE=1\n").unwrap();
    fs::create_dir_all(local.join("config/.env")).unwrap();
    fs::write(local.join("config/.env/prod.txt"), "DIR_ENV_SECRET\n").unwrap();

    let SnapshotOutcome::Ready(built) =
        build(&local, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready");
    };
    assert_eq!(built.left_out.len(), 1);
    assert_eq!(built.left_out[0].path, "config/.env/prod.txt");
    assert_eq!(built.left_out[0].reason, LeftOutReason::NeverCarry);

    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains(".env.example"));
    assert!(wt_files.contains(".env.sample"));
    assert!(wt_files.contains(".env.template"));
    assert!(wt_files.contains("sub/.env.example"));
    assert!(!wt_files.contains("config/.env/prod.txt"));
}

#[test]
fn fixed_never_carry_entries_match_upper_and_lower_case_through_build() {
    let (root, remote, local) = repo_with_remote("case-never");
    let cases = [
        ("lower/.env", ".env"),
        ("upper/.ENV", ".env"),
        ("lower/.env.local", ".env.*"),
        ("upper/.ENV.PROD", ".env.*"),
        ("lower/cert.pem", "*.pem"),
        ("upper/CERT.PEM", "*.pem"),
        ("lower/api.key", "*.key"),
        ("upper/API.KEY", "*.key"),
        ("lower/id_rsa_work", "id_rsa*"),
        ("upper/ID_RSA_PROD", "id_rsa*"),
        ("lower/store.p12", "*.p12"),
        ("upper/STORE.P12", "*.p12"),
    ];
    for (rel, _) in cases {
        let p = local.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, format!("SECRET_FOR_{rel}\n")).unwrap();
    }
    fs::write(local.join("keep.txt"), "ok\n").unwrap();

    let SnapshotOutcome::Ready(built) =
        build(&local, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready");
    };
    let by_path: BTreeMap<&str, &LeftOutFile> = built
        .left_out
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect();
    for (rel, expected_pat) in cases {
        let entry = by_path
            .get(rel)
            .unwrap_or_else(|| panic!("expected {rel} in left_out"));
        assert_eq!(entry.reason, LeftOutReason::NeverCarry);
        assert_eq!(entry.pattern.as_deref(), Some(expected_pat));
    }

    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains("keep.txt"));
    for (rel, _) in cases {
        assert!(!wt_files.contains(rel), "{rel} must not enter bundle");
    }
}

#[test]
fn left_out_changes_invalidate_unchanged_key() {
    let (_root, _remote, local) = repo_with_remote("leftout-key");
    fs::write(local.join("code.rs"), "pub fn x() {}\n").unwrap();

    let SnapshotOutcome::Ready(first) =
        build(&local, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready");
    };
    assert!(first.left_out.is_empty());

    // Fast path returns Unchanged when nothing moved.
    assert!(matches!(
        build(&local, &[], SnapshotLimits::default(), Some(&first.key)).unwrap(),
        SnapshotOutcome::Unchanged
    ));

    // Adding a `.env.local` leaves the included trees identical, yet must not
    // return Unchanged because the held-back list changed.
    fs::write(local.join(".env.local"), "NEW_SECRET=1\n").unwrap();
    let SnapshotOutcome::Ready(second) =
        build(&local, &[], SnapshotLimits::default(), Some(&first.key)).unwrap()
    else {
        panic!("expected Ready after adding held-back file");
    };
    assert_eq!(second.left_out.len(), 1);
    assert_eq!(second.left_out[0].path, ".env.local");
}

#[cfg(unix)]
#[test]
fn symlinks_keep_relative_text_only_and_hold_back_absolute_targets() {
    use std::os::unix::fs::symlink;

    let (root, remote, local) = repo_with_remote("symlinks");
    let outside = root.join("outside-secret.txt");
    fs::write(&outside, "OUTSIDE_TARGET_CONTENT_MUST_NOT_TRAVEL\n").unwrap();

    // Relative symlink pointing outside the checkout: link text travels, target content never does.
    symlink("../outside-secret.txt", local.join("rel-link")).unwrap();
    // Absolute symlink: held back so local home/machine paths do not leak.
    symlink(&outside, local.join("abs-link")).unwrap();
    fs::write(local.join("ok.txt"), "hello\n").unwrap();

    let SnapshotOutcome::Ready(built) =
        build(&local, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready");
    };
    assert_eq!(built.left_out.len(), 1);
    assert_eq!(built.left_out[0].path, "abs-link");
    assert_eq!(built.left_out[0].reason, LeftOutReason::Unreadable);

    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains("rel-link"));
    assert!(!wt_files.contains("abs-link"));
    let link_text = git(&dest, &["show", &format!("{REF_WORKTREE}:rel-link")]);
    assert_eq!(link_text, "../outside-secret.txt");
    for seg in &built.segments {
        let raw = zstd::decode_all(seg.as_slice()).unwrap();
        assert!(!raw
            .windows(b"OUTSIDE_TARGET_CONTENT_MUST_NOT_TRAVEL".len())
            .any(|w| w == b"OUTSIDE_TARGET_CONTENT_MUST_NOT_TRAVEL"));
    }
}

#[test]
fn oversized_raw_bundle_returns_too_large_and_caches_key() {
    let (_root, _remote, local) = repo_with_remote("raw-hard-cap");
    // Unpushed commit with 40 KiB of incompressible data vs a 2 KiB cap (4x = 8 KiB raw cap).
    fs::write(local.join("history.bin"), pseudo_random(40 * 1024, 77)).unwrap();
    git(&local, &["add", "history.bin"]);
    git(&local, &["commit", "-qm", "large history"]);

    let limits = SnapshotLimits {
        max_file_bytes: 1024 * 1024,
        max_snapshot_bytes: 2048,
        ..SnapshotLimits::default()
    };
    let SnapshotOutcome::TooLarge {
        compressed_size,
        key,
        ..
    } = build(&local, &[], limits, None).unwrap()
    else {
        panic!("expected TooLarge");
    };
    assert!(compressed_size > limits.max_snapshot_bytes * 4);

    // Repeating with the cached key returns Unchanged immediately.
    assert!(matches!(
        build(&local, &[], limits, Some(&key)).unwrap(),
        SnapshotOutcome::Unchanged
    ));
}

#[test]
fn untracked_file_cap_and_nested_repo_are_reported() {
    let (_root, _remote, local) = repo_with_remote("caps-and-nested");
    for i in 0..8 {
        fs::write(local.join(format!("u{i}.txt")), format!("file {i}\n")).unwrap();
    }
    let nested = local.join("nested-repo");
    fs::create_dir_all(&nested).unwrap();
    git(&nested, &["init", "-q", "-b", "main"]);
    fs::write(nested.join("inner.txt"), "nested\n").unwrap();

    let limits = SnapshotLimits {
        max_untracked_files: 3,
        ..SnapshotLimits::default()
    };
    let SnapshotOutcome::Ready(built) = build(&local, &[], limits, None).unwrap() else {
        panic!("expected Ready");
    };
    assert_eq!(built.left_out_more, 5);
    assert!(built
        .left_out
        .iter()
        .any(|f| f.path == "nested-repo" && f.reason == LeftOutReason::NestedRepo));
}

#[test]
fn unpushed_scan_fails_closed_when_tree_limit_exceeded() {
    let (_root, _remote, local) = repo_with_remote("scan-limit");
    for i in 0..5 {
        fs::write(local.join(format!("c{i}.txt")), format!("commit {i}\n")).unwrap();
        git(&local, &["add", "-A"]);
        git(&local, &["commit", "-qm", &format!("commit {i}")]);
    }

    let limits = SnapshotLimits {
        max_scan_trees: 2,
        ..SnapshotLimits::default()
    };
    let outcome = build(&local, &[], limits, None).unwrap();
    let SnapshotOutcome::HeldBack {
        key,
        left_out,
        left_out_more,
    } = outcome
    else {
        panic!("expected HeldBack on scan limit, got {outcome:?}");
    };
    assert_eq!(left_out_more, 0);
    assert_eq!(left_out.len(), 1);
    assert_eq!(left_out[0].reason, LeftOutReason::ScanLimit);
    assert_eq!(left_out[0].path, "local");
    assert_eq!(left_out[0].pattern, None);

    // Cached by key on repeat.
    assert!(matches!(
        build(&local, &[], limits, Some(&key)).unwrap(),
        SnapshotOutcome::Unchanged
    ));

    // Raising the limit allows the clean unpushed commits to bundle normally.
    assert!(matches!(
        build(&local, &[], SnapshotLimits::default(), Some(&key)).unwrap(),
        SnapshotOutcome::Ready(_)
    ));

    // With no remote to compare against, ScanLimit names the folder and tags `noRemote`.
    let local_only = Scratch::new("work-snapshot-scan-no-remote");
    let checkout = local_only.join("my-repo");
    fs::create_dir_all(&checkout).unwrap();
    git(&checkout, &["init", "-q", "-b", "main"]);
    git(&checkout, &["config", "user.email", "test@example.com"]);
    git(&checkout, &["config", "user.name", "Test"]);
    for i in 0..4 {
        fs::write(checkout.join(format!("f{i}.txt")), format!("v{i}\n")).unwrap();
        git(&checkout, &["add", "-A"]);
        git(&checkout, &["commit", "-qm", &format!("c{i}")]);
    }
    let SnapshotOutcome::HeldBack { left_out, .. } = build(&checkout, &[], limits, None).unwrap()
    else {
        panic!("expected HeldBack for local-only repo over scan limit");
    };
    assert_eq!(left_out[0].reason, LeftOutReason::ScanLimit);
    assert_eq!(left_out[0].path, "my-repo");
    assert_eq!(left_out[0].pattern.as_deref(), Some("noRemote"));
}

#[test]
fn watchdog_stops_git_bundle_create_early_on_lock_file() {
    let (_root, _remote, local) = repo_with_remote("watchdog-lock");
    // Commit 16 MiB of incompressible data across 8 files so git pack takes
    // enough time for the `.bundle.lock` watchdog to fire well before 16 MiB.
    for i in 0..8u64 {
        fs::write(
            local.join(format!("chunk-{i}.bin")),
            pseudo_random(2 * 1024 * 1024, 500 + i),
        )
        .unwrap();
    }
    git(&local, &["add", "-A"]);
    git(&local, &["commit", "-qm", "huge incompressible history"]);

    let limits = SnapshotLimits {
        max_file_bytes: 10 * 1024 * 1024,
        max_snapshot_bytes: 64 * 1024, // 4x raw cap = 256 KiB
        ..SnapshotLimits::default()
    };
    let SnapshotOutcome::TooLarge {
        compressed_size, ..
    } = build(&local, &[], limits, None).unwrap()
    else {
        panic!("expected TooLarge");
    };
    // Must stop well before the full 16 MiB bundle is written to disk.
    assert!(
        compressed_size > limits.max_snapshot_bytes * 4,
        "expected observed size above 4x cap, got {compressed_size}"
    );
    assert!(
        compressed_size < 12 * 1024 * 1024,
        "expected watchdog to kill git bundle create early, but observed {compressed_size} bytes"
    );
}

#[test]
fn project_never_patterns_match_case_insensitively() {
    let (root, remote, local) = repo_with_remote("proj-never-case");
    fs::write(local.join("Secrets.JSON"), "UPPER_SECRET\n").unwrap();
    fs::create_dir_all(local.join("PRIVATE")).unwrap();
    fs::write(local.join("PRIVATE/Key.txt"), "UPPER_DIR_SECRET\n").unwrap();
    fs::write(local.join("ok.txt"), "fine\n").unwrap();

    let patterns = vec!["secrets.json".to_string(), "Private/".to_string()];
    let SnapshotOutcome::Ready(built) =
        build(&local, &patterns, SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected Ready");
    };
    let by_path: BTreeMap<&str, &LeftOutFile> = built
        .left_out
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect();
    assert_eq!(by_path["Secrets.JSON"].reason, LeftOutReason::ProjectNever);
    assert_eq!(
        by_path["Secrets.JSON"].pattern.as_deref(),
        Some("secrets.json")
    );
    assert_eq!(
        by_path["PRIVATE/Key.txt"].reason,
        LeftOutReason::ProjectNever
    );
    assert_eq!(
        by_path["PRIVATE/Key.txt"].pattern.as_deref(),
        Some("Private/")
    );

    let dest = unbundle_into_clone(&root, &remote, &built);
    let wt_files = tree_files(&dest, REF_WORKTREE);
    assert!(wt_files.contains("ok.txt"));
    assert!(!wt_files.contains("Secrets.JSON"));
    assert!(!wt_files.contains("PRIVATE/Key.txt"));
}

#[test]
fn local_only_repo_committed_env_is_held_back() {
    let scratch = Scratch::new("work-snapshot-local-only-env");
    git(&scratch, &["init", "-q", "-b", "main"]);
    git(&scratch, &["config", "user.email", "test@example.com"]);
    git(&scratch, &["config", "user.name", "Test"]);
    fs::write(scratch.join(".env"), "LOCAL_ONLY_SECRET=1\n").unwrap();
    fs::write(scratch.join("app.rs"), "fn main() {}\n").unwrap();
    git(&scratch, &["add", "-A"]);
    git(&scratch, &["commit", "-qm", "initial local commit"]);

    let outcome = build(&scratch, &[], SnapshotLimits::default(), None).unwrap();
    let SnapshotOutcome::HeldBack { left_out, .. } = outcome else {
        panic!("expected HeldBack for local-only repo with committed .env, got {outcome:?}");
    };
    assert_eq!(left_out.len(), 1);
    assert_eq!(left_out[0].path, ".env");
    assert_eq!(left_out[0].reason, LeftOutReason::InCommit);
}

#[test]
fn absolute_link_target_recognizes_unix_and_windows_paths() {
    assert!(is_absolute_link_target("/Users/alice/.ssh/id_rsa"));
    assert!(is_absolute_link_target(r"C:\Users\alice\.ssh\id_rsa"));
    assert!(is_absolute_link_target(r"\\server\share\secret"));
    assert!(!is_absolute_link_target("../relative/file.txt"));
    assert!(!is_absolute_link_target("subdir/file.txt"));
}

#[test]
fn same_subtree_at_two_paths_checks_path_dependent_rules() {
    // Case 1: identical subtree under a safe prefix (visited first) and under `.env/`.
    let (_root, _remote, local) = repo_with_remote("same-subtree-env");
    fs::create_dir_all(local.join("a_safe")).unwrap();
    fs::create_dir_all(local.join("z/.env")).unwrap();
    fs::write(local.join("a_safe/data.txt"), "IDENTICAL_SUBTREE_CONTENT\n").unwrap();
    fs::write(local.join("z/.env/data.txt"), "IDENTICAL_SUBTREE_CONTENT\n").unwrap();
    git(&local, &["add", "-A"]);
    git(&local, &["commit", "-qm", "duplicate subtree under .env"]);

    let repo = Repository::open(&local).unwrap();
    let head_tree = repo.head().unwrap().peel_to_tree().unwrap();
    let safe_oid = head_tree.get_path(Path::new("a_safe")).unwrap().id();
    let env_oid = head_tree.get_path(Path::new("z/.env")).unwrap().id();
    assert_eq!(safe_oid, env_oid, "subtrees must share identical tree OID");

    let SnapshotOutcome::HeldBack { left_out, .. } =
        build(&local, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected HeldBack when duplicate subtree sits under .env/");
    };
    assert_eq!(left_out.len(), 1);
    assert_eq!(left_out[0].path, "z/.env/data.txt");
    assert_eq!(left_out[0].reason, LeftOutReason::InCommit);
    assert_eq!(left_out[0].pattern.as_deref(), Some(".env"));

    // Case 2: identical subtree under a safe prefix and under an anchored project pattern.
    let (_root2, _remote2, local2) = repo_with_remote("same-subtree-proj");
    fs::create_dir_all(local2.join("a_safe")).unwrap();
    fs::create_dir_all(local2.join("z_secret")).unwrap();
    fs::write(
        local2.join("a_safe/data.txt"),
        "IDENTICAL_SUBTREE_CONTENT\n",
    )
    .unwrap();
    fs::write(
        local2.join("z_secret/data.txt"),
        "IDENTICAL_SUBTREE_CONTENT\n",
    )
    .unwrap();
    git(&local2, &["add", "-A"]);
    git(
        &local2,
        &["commit", "-qm", "duplicate subtree under project never"],
    );

    let repo2 = Repository::open(&local2).unwrap();
    let head_tree2 = repo2.head().unwrap().peel_to_tree().unwrap();
    assert_eq!(
        head_tree2.get_path(Path::new("a_safe")).unwrap().id(),
        head_tree2.get_path(Path::new("z_secret")).unwrap().id(),
        "subtrees must share identical tree OID"
    );

    let never = vec!["/z_secret/".to_string()];
    let SnapshotOutcome::HeldBack { left_out, .. } =
        build(&local2, &never, SnapshotLimits::default(), None).unwrap()
    else {
        panic!("expected HeldBack when duplicate subtree matches anchored project pattern");
    };
    assert_eq!(left_out.len(), 1);
    assert_eq!(left_out[0].path, "z_secret/data.txt");
    assert_eq!(left_out[0].reason, LeftOutReason::InCommit);
    assert_eq!(left_out[0].pattern.as_deref(), Some("/z_secret/"));
}

#[cfg(unix)]
#[test]
fn temp_git_dir_has_mode_0700_and_is_removed_on_drop() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempGit::new().unwrap();
    let path = temp.path().to_path_buf();
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "snapshot temp dir must be mode 0700");

    drop(temp);
    assert!(!path.exists(), "snapshot temp dir must be removed on drop");
}
