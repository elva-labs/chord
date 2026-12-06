use std::path::Path;
use std::process::Command;

use super::*;
use crate::scratch::Scratch;

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git should be installed");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repo(name: &str) -> Scratch {
    let dir = Scratch::new(&format!("work-state-{name}"));
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);
    dir
}

fn commit(dir: &Path, file: &str, body: &str) {
    std::fs::write(dir.join(file), body).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", file]);
}

#[test]
fn a_folder_outside_a_repository_has_no_work_state() {
    let dir = Scratch::new("work-state-none");
    assert_eq!(read(&dir), None);
}

#[test]
fn a_repository_with_no_remote_counts_no_commit_as_not_pushed() {
    let dir = repo("clean");
    commit(&dir, "a.txt", "one\n");
    commit(&dir, "b.txt", "two\n");
    let state = read(&dir).unwrap();
    assert_eq!(state.branch.as_deref(), Some("main"));
    assert_eq!(state.head.as_ref().map(String::len), Some(40));
    assert_eq!(state.upstream, None);
    assert!(!state.remote);
    assert_eq!(state.unpushed, 0);
    assert_eq!(state.changed, Changed::default());
}

#[test]
fn a_branch_before_its_first_commit_is_named_with_no_head() {
    let dir = repo("unborn");
    let state = read(&dir).unwrap();
    assert_eq!(state.branch.as_deref(), Some("main"));
    assert_eq!(state.head, None);
    assert_eq!(state.unpushed, 0);
}

#[test]
fn a_commit_checked_out_alone_has_no_branch() {
    let dir = repo("detached");
    commit(&dir, "a.txt", "one\n");
    commit(&dir, "b.txt", "two\n");
    git(&dir, &["checkout", "-q", "--detach", "HEAD~1"]);
    let state = read(&dir).unwrap();
    assert_eq!(state.branch, None);
    assert!(state.head.is_some());
}

#[test]
fn an_untracked_folder_counts_once_and_a_remote_holding_head_is_all_pushed() {
    let origin = repo("origin-pushed");
    commit(&origin, "a.txt", "one\n");
    let dir = Scratch::absent("work-state-pushed");
    git(
        dir.parent().unwrap(),
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            dir.to_str().unwrap(),
        ],
    );
    std::fs::create_dir(dir.join("big")).unwrap();
    for n in 0..20 {
        std::fs::write(dir.join("big").join(format!("{n}.txt")), "x").unwrap();
    }
    let state = read(&dir).unwrap();
    assert!(state.remote);
    assert_eq!(state.unpushed, 0);
    assert_eq!(state.upstream, state.head);
    assert_eq!(state.changed.count, 1);
    assert_eq!(state.changed.files[0].path, "big/");
}

#[test]
fn commits_a_remote_branch_has_are_pushed_and_files_carry_their_marks() {
    let origin = repo("origin");
    commit(&origin, "a.txt", "one\n");
    let dir = Scratch::absent("work-state-clone");
    git(
        dir.parent().unwrap(),
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            dir.to_str().unwrap(),
        ],
    );
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);
    commit(&dir, "b.txt", "two\n");
    std::fs::write(dir.join("a.txt"), "changed\n").unwrap();
    std::fs::write(dir.join("new.txt"), "new\n").unwrap();
    std::fs::write(dir.join("staged.txt"), "staged\n").unwrap();
    git(&dir, &["add", "staged.txt"]);
    std::fs::remove_file(dir.join("b.txt")).unwrap();

    let state = read(&dir).unwrap();
    assert_eq!(state.branch.as_deref(), Some("main"));
    assert!(state.upstream.is_some());
    assert_ne!(state.upstream, state.head);
    assert_eq!(state.unpushed, 1);
    assert_eq!(state.changed.count, 4);
    let marks: Vec<(&str, Mark)> = state
        .changed
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.mark))
        .collect();
    assert_eq!(
        marks,
        vec![
            ("a.txt", Mark::Changed),
            ("b.txt", Mark::Removed),
            ("new.txt", Mark::Added),
            ("staged.txt", Mark::Staged),
        ]
    );
}

#[test]
fn only_the_first_files_are_named_and_all_are_counted() {
    let dir = repo("many");
    commit(&dir, "a.txt", "one\n");
    for n in 0..(NAMED_MOST + 5) {
        std::fs::write(dir.join(format!("f{n:03}.txt")), "x").unwrap();
    }
    let state = read(&dir).unwrap();
    assert_eq!(state.changed.count, (NAMED_MOST + 5) as u64);
    assert_eq!(state.changed.files.len(), NAMED_MOST);
    assert_eq!(state.changed.files[0].path, "f000.txt");
}

#[test]
fn a_remote_never_fetched_from_counts_nothing_and_says_so() {
    let dir = repo("unfetched");
    commit(&dir, "a.txt", "one\n");
    git(
        &dir,
        &["remote", "add", "origin", "https://example.com/never.git"],
    );
    let state = read(&dir).unwrap();
    assert!(state.remote);
    assert!(!state.fetched);
    assert_eq!(state.unpushed, 0);
    assert!(!state.unavailable);
}

#[test]
fn a_file_staged_and_edited_again_reads_as_changed() {
    let dir = repo("restaged");
    commit(&dir, "a.txt", "one\n");
    std::fs::write(dir.join("a.txt"), "two\n").unwrap();
    git(&dir, &["add", "a.txt"]);
    std::fs::write(dir.join("a.txt"), "three\n").unwrap();
    let state = read(&dir).unwrap();
    assert_eq!(state.changed.files[0].mark, Mark::Changed);
}

#[test]
fn a_broken_index_reads_as_unavailable_not_as_all_pushed() {
    let dir = repo("broken");
    commit(&dir, "a.txt", "one\n");
    std::fs::write(dir.join(".git/index"), b"not an index").unwrap();
    let state = read(&dir).unwrap();
    assert!(state.unavailable);
}

#[test]
fn the_fingerprint_moves_with_a_commit_and_not_with_an_edit() {
    let dir = repo("fingerprint");
    commit(&dir, "a.txt", "one\n");
    let before = fingerprint(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "edited\n").unwrap();
    assert_eq!(fingerprint(&dir).unwrap(), before);
    std::thread::sleep(std::time::Duration::from_millis(20));
    commit(&dir, "b.txt", "two\n");
    assert_ne!(fingerprint(&dir).unwrap(), before);
}
