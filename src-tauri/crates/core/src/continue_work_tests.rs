use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::scratch::Scratch;
use crate::work_snapshot::{build, SnapshotLimits, SnapshotOutcome};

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

fn identify(dir: &Path) {
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "user.name", "Test"]);
}

struct Two {
    root: Scratch,
    remote: PathBuf,
    /// The machine the session ran on.
    there: PathBuf,
    /// This machine.
    here: PathBuf,
}

/// A remote with one commit on `main`, the machine the session ran on with
/// two commits not pushed on `storage-meter`, a file staged, one changed
/// and one new; and this machine's clone, clean on `main`.
fn two(name: &str) -> Two {
    let root = Scratch::new(&format!("continue-work-{name}"));
    let remote = root.join("remote.git");
    let there = root.join("there");
    fs::create_dir_all(&remote).unwrap();
    fs::create_dir_all(&there).unwrap();
    git(&remote, &["init", "--bare", "-q", "-b", "main"]);
    git(&there, &["init", "-q", "-b", "main"]);
    identify(&there);
    git(
        &there,
        &["remote", "add", "origin", &remote.to_string_lossy()],
    );
    fs::write(there.join("README.md"), "hello\n").unwrap();
    fs::write(there.join("keep.txt"), "base\n").unwrap();
    fs::write(there.join("gone.txt"), "to remove\n").unwrap();
    git(&there, &["add", "-A"]);
    git(&there, &["commit", "-qm", "initial"]);
    git(&there, &["push", "-q", "-u", "origin", "main"]);
    let here = root.join("here");
    git(
        &root,
        &[
            "clone",
            "-q",
            &remote.to_string_lossy(),
            &here.to_string_lossy(),
        ],
    );
    identify(&here);

    git(&there, &["switch", "-q", "-c", "storage-meter"]);
    fs::write(there.join("meter.rs"), "pub fn meter() {}\n").unwrap();
    git(&there, &["add", "-A"]);
    git(&there, &["commit", "-qm", "meter"]);
    fs::write(there.join("meter.rs"), "pub fn meter() -> u8 { 1 }\n").unwrap();
    git(&there, &["rm", "-q", "gone.txt"]);
    git(&there, &["commit", "-qam", "meter reads"]);
    fs::write(there.join("keep.txt"), "staged\n").unwrap();
    git(&there, &["add", "keep.txt"]);
    fs::write(there.join("keep.txt"), "staged then changed\n").unwrap();
    fs::write(there.join("README.md"), "hello there\n").unwrap();
    fs::write(there.join("notes.md"), "new\n").unwrap();
    Two {
        root,
        remote,
        there,
        here,
    }
}

fn bundle_of(two: &Two) -> PathBuf {
    let SnapshotOutcome::Ready(built) =
        build(&two.there, &[], SnapshotLimits::default(), None).unwrap()
    else {
        panic!("a snapshot to carry");
    };
    let mut bytes = Vec::new();
    for segment in &built.segments {
        bytes.extend_from_slice(&zstd::decode_all(segment.as_slice()).unwrap());
    }
    let path = two.root.join(format!("{}.bundle", uuid::Uuid::new_v4()));
    fs::write(&path, bytes).unwrap();
    path
}

fn taken(two: &Two) -> Work {
    let bundle = bundle_of(two);
    let heads = bundle_heads(&two.here, &bundle).unwrap();
    take_in(&two.here, &bundle, &heads).unwrap()
}

fn status(dir: &Path) -> String {
    git(dir, &["status", "--porcelain=v1", "--untracked-files=all"])
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

fn no_kept(_: Option<&str>) -> String {
    panic!("nothing to keep")
}

#[test]
fn lays_the_work_into_a_clean_checkout_as_it_was_there_and_undoes_it() {
    let two = two("clean");
    let work = taken(&two);
    assert_eq!(
        work.head.as_deref(),
        Some(git(&two.there, &["rev-parse", "HEAD"]).as_str())
    );
    let plan = plan(
        &two.here,
        Destination::Checkout,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    assert_eq!(plan.reuse, Reuse::Create);
    assert!(!plan.changes_here);
    assert_eq!(plan.branch.as_deref(), Some("storage-meter"));

    let mut laid = lay(&two.here, &plan, &work, &no_kept).unwrap();
    assert!(laid.kept.is_none());
    assert_eq!(
        git(&two.here, &["symbolic-ref", "HEAD"]),
        "refs/heads/storage-meter"
    );
    assert_eq!(status(&two.here), status(&two.there));
    assert_eq!(
        git(&two.here, &["diff", "--cached"]),
        git(&two.there, &["diff", "--cached"])
    );
    assert_eq!(read(&two.here, "keep.txt"), "staged then changed\n");
    assert_eq!(read(&two.here, "notes.md"), "new\n");
    assert!(!two.here.join("gone.txt").exists());

    undo(&mut laid).unwrap();
    assert_eq!(git(&two.here, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(status(&two.here), "");
    assert_eq!(read(&two.here, "gone.txt"), "to remove\n");
    assert!(!two.here.join("notes.md").exists());
    assert!(git(&two.here, &["branch", "--list", "storage-meter"]).is_empty());
}

#[test]
fn keeps_the_checkouts_own_changes_on_a_branch_and_puts_them_back_on_undo() {
    let two = two("changes");
    let work = taken(&two);
    fs::write(two.here.join("README.md"), "mine, staged\n").unwrap();
    git(&two.here, &["add", "README.md"]);
    fs::write(two.here.join("README.md"), "mine, staged, then more\n").unwrap();
    fs::write(two.here.join("local.txt"), "only here\n").unwrap();
    let before = status(&two.here);
    let staged_before = git(&two.here, &["diff", "--cached"]);

    let plan = plan(
        &two.here,
        Destination::Checkout,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    assert!(plan.changes_here);
    let mut laid = lay(&two.here, &plan, &work, &|branch| {
        kept_name(branch, "Studio MacBook", 1_764_316_800_000)
    })
    .unwrap();
    let kept = laid.kept.clone().unwrap();
    assert_eq!(kept, "chord/kept/main-studio-macbook-20251128-0800");
    assert_eq!(
        git(&two.here, &["show", &format!("{kept}:local.txt")]),
        "only here"
    );
    assert_eq!(
        git(&two.here, &["show", &format!("{kept}:README.md")]),
        "mine, staged, then more"
    );
    assert_eq!(
        git(&two.here, &["show", &format!("{kept}^:README.md")]),
        "mine, staged"
    );
    assert_eq!(read(&two.here, "README.md"), "hello there\n");
    assert!(!two.here.join("local.txt").exists());

    undo(&mut laid).unwrap();
    assert_eq!(status(&two.here), before);
    assert_eq!(git(&two.here, &["diff", "--cached"]), staged_before);
    assert_eq!(read(&two.here, "README.md"), "mine, staged, then more\n");
    assert_eq!(read(&two.here, "local.txt"), "only here\n");
    assert!(git(&two.here, &["branch", "--list", &kept]).is_empty());
}

#[test]
fn lays_the_work_into_a_new_worktree_named_for_the_branch() {
    let two = two("worktree");
    let work = taken(&two);
    let plan = plan(
        &two.here,
        Destination::Worktree,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    assert!(plan.dir.ends_with(".claude/worktrees/storage-meter"));
    let mut laid = lay(&two.here, &plan, &work, &no_kept).unwrap();
    assert_eq!(status(&laid.dir), status(&two.there));
    assert_eq!(read(&laid.dir, "keep.txt"), "staged then changed\n");
    assert_eq!(
        git(&laid.dir, &["diff", "--cached"]),
        git(&two.there, &["diff", "--cached"])
    );
    assert_eq!(git(&two.here, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(status(&two.here), "?? .claude/worktrees/storage-meter/");

    undo(&mut laid).unwrap();
    assert!(!laid.dir.exists());
    assert!(git(&two.here, &["branch", "--list", "storage-meter"]).is_empty());
}

#[test]
fn a_branch_here_with_other_commits_is_left_and_the_work_lands_beside_it() {
    let two = two("beside");
    let work = taken(&two);
    git(&two.here, &["switch", "-q", "-c", "storage-meter"]);
    fs::write(two.here.join("other.txt"), "other\n").unwrap();
    git(&two.here, &["add", "-A"]);
    git(&two.here, &["commit", "-qm", "other"]);
    let mine = git(&two.here, &["rev-parse", "HEAD"]);
    git(&two.here, &["switch", "-q", "main"]);

    let plan = plan(
        &two.here,
        Destination::Checkout,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    assert_eq!(
        plan.reuse,
        Reuse::Beside {
            wanted: "storage-meter".into()
        }
    );
    assert_eq!(plan.branch.as_deref(), Some("storage-meter-mac-mini"));
    let mut laid = lay(&two.here, &plan, &work, &no_kept).unwrap();
    assert_eq!(git(&two.here, &["rev-parse", "storage-meter"]), mine);
    assert_eq!(
        git(&two.here, &["symbolic-ref", "HEAD"]),
        "refs/heads/storage-meter-mac-mini"
    );
    undo(&mut laid).unwrap();
    assert_eq!(git(&two.here, &["rev-parse", "storage-meter"]), mine);
}

#[test]
fn a_branch_here_behind_is_moved_forward_and_back_on_undo() {
    let two = two("forward");
    let work = taken(&two);
    let main = git(&two.here, &["rev-parse", "main"]);
    git(&two.here, &["branch", "storage-meter", "main"]);
    let plan = plan(
        &two.here,
        Destination::Checkout,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    assert_eq!(plan.reuse, Reuse::Forward { from: main.clone() });
    let mut laid = lay(&two.here, &plan, &work, &no_kept).unwrap();
    assert_eq!(
        Some(git(&two.here, &["rev-parse", "storage-meter"])),
        work.head
    );
    undo(&mut laid).unwrap();
    assert_eq!(git(&two.here, &["rev-parse", "storage-meter"]), main);
}

#[test]
fn a_branch_out_in_another_checkout_is_never_moved() {
    let two = two("elsewhere");
    let work = taken(&two);
    git(&two.here, &["switch", "-q", "-c", "storage-meter"]);
    let plan = plan(
        &two.here,
        Destination::Worktree,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    assert!(matches!(plan.reuse, Reuse::Beside { .. }));
}

#[test]
fn a_branch_being_rebased_or_bisected_elsewhere_is_never_moved() {
    let two = two("rebased-elsewhere");
    let work = taken(&two);
    git(&two.here, &["switch", "-q", "-c", "storage-meter"]);
    git(&two.here, &["switch", "-q", "--detach"]);
    let planned = || {
        plan(
            &two.here,
            Destination::Worktree,
            Some("storage-meter"),
            work.head.as_deref(),
            "Mac mini",
        )
        .unwrap()
    };
    assert!(matches!(planned().reuse, Reuse::Forward { .. }));

    let rebasing = two.here.join(".git/rebase-merge");
    fs::create_dir_all(&rebasing).unwrap();
    fs::write(rebasing.join("head-name"), "refs/heads/storage-meter\n").unwrap();
    assert!(matches!(planned().reuse, Reuse::Beside { .. }));
    fs::remove_dir_all(&rebasing).unwrap();

    fs::write(two.here.join(".git/BISECT_START"), "storage-meter\n").unwrap();
    assert!(matches!(planned().reuse, Reuse::Beside { .. }));
    fs::remove_file(two.here.join(".git/BISECT_START")).unwrap();
}

#[test]
fn a_file_here_the_work_would_overwrite_stops_laying_and_leaves_the_checkout() {
    let two = two("overwrite");
    let work = taken(&two);
    fs::write(two.here.join(".git/info/exclude"), "notes.md\n").unwrap();
    fs::write(two.here.join("notes.md"), "ignored, mine\n").unwrap();
    let plan = plan(
        &two.here,
        Destination::Checkout,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    assert!(!plan.changes_here);
    assert!(lay(&two.here, &plan, &work, &no_kept).is_err());
    assert_eq!(git(&two.here, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(status(&two.here), "");
    assert_eq!(read(&two.here, "notes.md"), "ignored, mine\n");
    assert_eq!(read(&two.here, "gone.txt"), "to remove\n");
    assert!(git(&two.here, &["branch", "--list", "storage-meter"]).is_empty());
}

#[test]
fn undo_leaves_a_file_this_checkout_ignores_though_the_work_does_not() {
    let two = two("ignored");
    let work = taken(&two);
    fs::write(two.here.join(".gitignore"), ".env\n").unwrap();
    git(&two.here, &["add", ".gitignore"]);
    git(&two.here, &["commit", "-qm", "ignore env"]);
    fs::write(two.here.join(".env"), "SECRET=mine\n").unwrap();
    let plan = plan(
        &two.here,
        Destination::Checkout,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    assert!(!plan.changes_here);
    let mut laid = lay(&two.here, &plan, &work, &no_kept).unwrap();
    assert!(!two.here.join(".gitignore").exists());
    assert_eq!(read(&two.here, ".env"), "SECRET=mine\n");

    undo(&mut laid).unwrap();
    assert_eq!(read(&two.here, ".env"), "SECRET=mine\n");
    assert_eq!(read(&two.here, ".gitignore"), ".env\n");
    assert_eq!(status(&two.here), "");
}

#[test]
fn undo_leaves_a_file_changed_since_laying_and_says_so() {
    let two = two("changed-since");
    let work = taken(&two);
    let plan = plan(
        &two.here,
        Destination::Checkout,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    let mut laid = lay(&two.here, &plan, &work, &no_kept).unwrap();
    fs::write(two.here.join("notes.md"), "written after laying\n").unwrap();
    let Err(WorkError::Git(said)) = undo(&mut laid) else {
        panic!("undo put the files back over a change");
    };
    assert!(said.contains("left laid"), "{said}");
    assert_eq!(read(&two.here, "notes.md"), "written after laying\n");
    // The checkout is still the session's: HEAD, its branch and the index
    // as laid, so undo can be tried again once the file is put right.
    assert_eq!(
        git(&two.here, &["symbolic-ref", "HEAD"]),
        "refs/heads/storage-meter"
    );
    assert_eq!(
        git(&two.here, &["diff", "--cached"]),
        git(&two.there, &["diff", "--cached"])
    );
    fs::write(two.here.join("notes.md"), "new\n").unwrap();
    undo(&mut laid).unwrap();
    assert_eq!(git(&two.here, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(status(&two.here), "");
    assert!(git(&two.here, &["branch", "--list", "storage-meter"]).is_empty());
}

#[test]
fn a_retried_undo_does_only_what_is_left_and_leaves_the_users_later_work() {
    let two = two("undo-retried");
    let work = taken(&two);
    let plan = plan(
        &two.here,
        Destination::Checkout,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    let mut laid = lay(&two.here, &plan, &work, &no_kept).unwrap();
    // Another git holds the session branch's lock: undo stops at the
    // branch, with the files, index and HEAD already back.
    let ref_lock = two.here.join(".git/refs/heads/storage-meter.lock");
    fs::write(&ref_lock, "").unwrap();
    let Err(WorkError::Git(said)) = undo(&mut laid) else {
        panic!("undo went past a locked branch");
    };
    assert!(said.contains("the branch storage-meter"), "{said}");
    assert_eq!(git(&two.here, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(status(&two.here), "");

    // The user goes on working before trying again.
    git(&two.here, &["switch", "-c", "mine"]);
    fs::write(two.here.join("mine.txt"), "mine\n").unwrap();
    git(&two.here, &["add", "mine.txt"]);
    let index = fs::read(two.here.join(".git/index")).unwrap();
    fs::remove_file(&ref_lock).unwrap();

    undo(&mut laid).unwrap();
    assert_eq!(git(&two.here, &["symbolic-ref", "HEAD"]), "refs/heads/mine");
    assert_eq!(fs::read(two.here.join(".git/index")).unwrap(), index);
    assert_eq!(status(&two.here), "A  mine.txt");
    assert!(git(&two.here, &["branch", "--list", "storage-meter"]).is_empty());
}

#[test]
fn undo_leaves_a_session_branch_the_user_moved_or_removed_since() {
    for removed in [false, true] {
        let two = two(if removed {
            "undo-branch-gone"
        } else {
            "undo-branch-moved"
        });
        let work = taken(&two);
        let plan = plan(
            &two.here,
            Destination::Worktree,
            Some("storage-meter"),
            work.head.as_deref(),
            "Mac mini",
        )
        .unwrap();
        let mut laid = lay(&two.here, &plan, &work, &no_kept).unwrap();
        // The worktree goes by hand too, leaving only git's record of it.
        fs::remove_dir_all(&laid.dir).unwrap();
        if removed {
            git(&two.here, &["update-ref", "-d", "refs/heads/storage-meter"]);
        } else {
            git(
                &two.here,
                &["update-ref", "refs/heads/storage-meter", "main"],
            );
        }
        undo(&mut laid).unwrap();
        assert!(!git(&two.here, &["worktree", "list"]).contains("storage-meter"));
        assert_eq!(
            git(&two.here, &["branch", "--list", "storage-meter"]).is_empty(),
            removed
        );
    }
}

#[test]
fn a_checkout_in_the_middle_of_something_is_never_laid_into() {
    let two = two("under-way");
    let work = taken(&two);
    let planned = |two: &Two| {
        plan(
            &two.here,
            Destination::Checkout,
            Some("storage-meter"),
            work.head.as_deref(),
            "Mac mini",
        )
        .unwrap()
    };
    assert_eq!(planned(&two).under_way, None);

    git(&two.here, &["bisect", "start"]);
    let plan = planned(&two);
    assert_eq!(plan.under_way.as_deref(), Some("a bisect"));
    assert!(matches!(
        lay(&two.here, &plan, &work, &no_kept),
        Err(WorkError::Refused(_))
    ));
    git(&two.here, &["bisect", "reset"]);

    // A rebase stopped at a break shows no changes in status.
    fs::create_dir_all(two.here.join(".git/rebase-merge")).unwrap();
    let plan = planned(&two);
    assert_eq!(plan.under_way.as_deref(), Some("a rebase"));
    assert!(!plan.changes_here);
    assert!(lay(&two.here, &plan, &work, &no_kept).is_err());
    fs::remove_dir(two.here.join(".git/rebase-merge")).unwrap();

    // A multi-commit cherry-pick stopped between commits.
    fs::create_dir_all(two.here.join(".git/sequencer")).unwrap();
    assert_eq!(
        planned(&two).under_way.as_deref(),
        Some("a cherry-pick or a revert")
    );
    fs::remove_dir(two.here.join(".git/sequencer")).unwrap();

    fs::write(two.here.join(".git/MERGE_HEAD"), "0".repeat(40)).unwrap();
    assert_eq!(planned(&two).under_way.as_deref(), Some("a merge"));
    fs::remove_file(two.here.join(".git/MERGE_HEAD")).unwrap();

    assert_eq!(git(&two.here, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(read(&two.here, "gone.txt"), "to remove\n");
    assert!(git(&two.here, &["branch", "--list", "storage-meter"]).is_empty());
}

#[test]
fn another_gits_index_lock_stops_laying_and_is_left_alone() {
    let two = two("locked");
    let work = taken(&two);
    let plan = plan(
        &two.here,
        Destination::Checkout,
        Some("storage-meter"),
        work.head.as_deref(),
        "Mac mini",
    )
    .unwrap();
    fs::write(two.here.join(".git/index.lock"), "").unwrap();
    assert!(lay(&two.here, &plan, &work, &no_kept).is_err());
    assert!(two.here.join(".git/index.lock").exists());
    fs::remove_file(two.here.join(".git/index.lock")).unwrap();

    let mut laid = lay(&two.here, &plan, &work, &no_kept).unwrap();
    assert!(!two.here.join(".git/index.lock").exists());
    undo(&mut laid).unwrap();
    assert!(!two.here.join(".git/index.lock").exists());
    assert_eq!(status(&two.here), "");
}

#[test]
fn a_bundle_built_on_a_commit_not_here_needs_a_fetch_first() {
    let two = two("lacks");
    git(&two.there, &["stash", "-q", "-u"]);
    git(&two.there, &["switch", "-q", "main"]);
    fs::write(two.there.join("later.txt"), "later\n").unwrap();
    git(&two.there, &["add", "-A"]);
    git(&two.there, &["commit", "-qm", "later"]);
    git(&two.there, &["push", "-q", "origin", "main"]);
    git(&two.there, &["switch", "-q", "-c", "on-later"]);
    fs::write(two.there.join("wip.txt"), "wip\n").unwrap();
    let bundle = bundle_of(&two);
    let heads = bundle_heads(&two.here, &bundle).unwrap();
    assert!(!bundle_fits(&two.here, &bundle).unwrap());
    assert_eq!(take_in(&two.here, &bundle, &heads), Err(WorkError::Lacks));
    fetch(&two.here, "origin", &|| false).unwrap();
    let work = take_in(&two.here, &bundle, &heads).unwrap();
    assert_eq!(heads.head, None);
    assert_eq!(
        work.head.as_deref(),
        Some(git(&two.there, &["rev-parse", "HEAD"]).as_str())
    );
    let _ = &two.remote;
}

#[test]
fn a_fetch_that_waits_on_its_remote_stops_when_cancelled() {
    let two = two("fetch-cancel");
    git(
        &two.here,
        &["remote", "add", "slow", "ssh://chord.invalid/slow.git"],
    );
    git(&two.here, &["config", "core.sshCommand", "sleep 60; true"]);
    let started = std::time::Instant::now();
    let asked = std::time::Instant::now();
    let stopped = fetch(&two.here, "slow", &|| {
        asked.elapsed() > std::time::Duration::from_millis(300)
    });
    assert_eq!(stopped, Err(WorkError::Git("Cancelled".into())));
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[test]
fn the_remote_fetched_from_is_origin_or_else_the_only_one() {
    let two = two("remote-name");
    assert_eq!(remote_name(&two.here).as_deref(), Some("origin"));
    git(&two.here, &["remote", "rename", "origin", "upstream"]);
    assert_eq!(remote_name(&two.here).as_deref(), Some("upstream"));
    git(&two.here, &["remote", "add", "fork", "/nowhere"]);
    assert_eq!(remote_name(&two.here), None);
    git(&two.here, &["config", "remote.pushDefault", "fork"]);
    assert_eq!(remote_name(&two.here).as_deref(), Some("fork"));
}

#[test]
fn refuses_a_bundle_with_more_than_a_snapshot() {
    let two = two("more");
    let bundle = two.root.join("more.bundle");
    git(&two.there, &["update-ref", "refs/chord/worktree", "HEAD"]);
    git(&two.there, &["update-ref", "refs/chord/staged", "HEAD"]);
    git(
        &two.there,
        &[
            "bundle",
            "create",
            "-q",
            &bundle.to_string_lossy(),
            "refs/chord/worktree",
            "refs/chord/staged",
            "storage-meter",
        ],
    );
    assert!(matches!(
        bundle_heads(&two.here, &bundle),
        Err(WorkError::Refused(_))
    ));
}

#[test]
fn refuses_a_tree_with_a_git_folder_under_any_spelling() {
    let two = two("dotgit");
    let blob = {
        let mut command = crate::git::command(&two.here);
        command
            .args(["hash-object", "-w", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        let mut child = command.spawn().unwrap();
        use std::io::Write as _;
        child.stdin.take().unwrap().write_all(b"x").unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout)
            .unwrap()
            .trim()
            .to_string()
    };
    for name in [".GIT", ".git.", "git~1"] {
        let mktree = |input: String| {
            let mut command = crate::git::command(&two.here);
            command
                .args(["mktree"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped());
            let mut child = command.spawn().unwrap();
            use std::io::Write as _;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            String::from_utf8(child.wait_with_output().unwrap().stdout)
                .unwrap()
                .trim()
                .to_string()
        };
        let inner = mktree(format!("100644 blob {blob}\tconfig\n"));
        let outer = mktree(format!("040000 tree {inner}\t{name}\n"));
        let commit = git(&two.here, &["commit-tree", &outer, "-m", "bad"]);
        assert!(
            matches!(work_at(&two.here, &commit), Err(WorkError::Refused(_))),
            "{name}"
        );
    }
}

#[test]
fn names_kept_branches_plainly_and_in_utc() {
    assert_eq!(
        kept_name(Some("feat/x"), "Mac mini (2)", 0),
        "chord/kept/feat/x-mac-mini-2-19700101-0000"
    );
    assert_eq!(
        kept_name(None, "", 61_000),
        "chord/kept/detached-here-19700101-0001"
    );
    assert_eq!(plain("Studio MacBook"), "studio-macbook");
}

#[test]
fn the_index_a_checkout_held_is_written_down_and_read_back_as_it_was() {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Held(#[serde(with = "super::index_bytes")] Option<Option<Vec<u8>>>);
    for held in [None, Some(None), Some(Some(vec![0, 1, 2, 255]))] {
        let text = serde_json::to_string(&Held(held.clone())).unwrap();
        assert_eq!(serde_json::from_str::<Held>(&text).unwrap(), Held(held));
    }
}
