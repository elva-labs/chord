use std::fs;
use std::path::{Path, PathBuf};

use super::*;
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

fn configure(dir: &Path) {
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "user.name", "Test"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
}

const FORGE: &str = "https://github.com/example/demo.git";

struct Two {
    _root: Scratch,
    remote: PathBuf,
    /// The checkout the session works in.
    there: PathBuf,
    /// The starter's project.
    here: PathBuf,
}

/// A remote with one commit on `main`; the session's checkout with two
/// commits not pushed on `fix-it`, a file staged, one changed and one new;
/// and the starter's clone, clean on `main`. Both name the same forge
/// repository as their remote, and push to the folder.
fn two(name: &str) -> Two {
    let root = Scratch::new(&format!("take-work-{name}"));
    let remote = root.join("remote.git");
    let there = root.join("there");
    fs::create_dir_all(&remote).unwrap();
    fs::create_dir_all(&there).unwrap();
    git(&remote, &["init", "--bare", "-q", "-b", "main"]);
    git(&there, &["init", "-q", "-b", "main"]);
    configure(&there);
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
    configure(&here);
    for dir in [&there, &here] {
        git(dir, &["remote", "set-url", "origin", FORGE]);
        git(
            dir,
            &[
                "remote",
                "set-url",
                "--push",
                "origin",
                &remote.to_string_lossy(),
            ],
        );
    }

    git(&there, &["switch", "-q", "-c", "fix-it"]);
    fs::write(there.join("meter.rs"), "pub fn meter() {}\n").unwrap();
    git(&there, &["add", "-A"]);
    git(&there, &["commit", "-qm", "meter"]);
    fs::write(there.join("meter.rs"), "pub fn meter() -> u8 { 1 }\n").unwrap();
    git(&there, &["rm", "-q", "gone.txt"]);
    git(&there, &["commit", "-qam", "meter reads"]);
    uncommitted(&there);
    Two {
        _root: root,
        remote,
        there,
        here,
    }
}

/// Changes left uncommitted: one staged and changed again, one changed
/// and one new.
fn uncommitted(dir: &Path) {
    fs::write(dir.join("keep.txt"), "staged\n").unwrap();
    git(dir, &["add", "keep.txt"]);
    fs::write(dir.join("keep.txt"), "staged then changed\n").unwrap();
    fs::write(dir.join("README.md"), "hello there\n").unwrap();
    fs::write(dir.join("notes.md"), "new\n").unwrap();
}

/// How a checkout stands, all of it a take could change in it: its branch
/// and commit, its files and its index. The worktrees a project keeps under
/// its own folder are left out of its files.
fn standing(dir: &Path) -> Vec<String> {
    let status = git(dir, &["status", "--porcelain=v1", "--untracked-files=all"])
        .lines()
        .filter(|line| !line.starts_with("?? .claude/"))
        .collect::<Vec<_>>()
        .join("\n");
    vec![
        git(dir, &["symbolic-ref", "--quiet", "HEAD"]),
        git(dir, &["rev-parse", "HEAD"]),
        status,
        git(dir, &["diff", "--cached"]),
        git(dir, &["diff"]),
    ]
}

/// A repository's refs and configuration.
fn refs(dir: &Path) -> Vec<String> {
    vec![
        git(dir, &["for-each-ref", "--format=%(refname) %(objectname)"]),
        git(dir, &["worktree", "list", "--porcelain"]),
        git(dir, &["config", "--local", "--list"]),
    ]
}

fn asked(packed: Packed, uncommitted: Uncommitted) -> Take {
    Take {
        pack: packed,
        name: "Fix it".into(),
        uncommitted,
        message: None,
    }
}

fn subjects(taken: &Taken) -> Vec<&str> {
    taken
        .commits
        .iter()
        .map(|commit| commit.subject.as_str())
        .collect()
}

fn files(paths: &[ChangedPath]) -> Vec<(String, Mark)> {
    let mut all: Vec<(String, Mark)> = paths
        .iter()
        .map(|file| (file.path.clone(), file.mark))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn gone(packed: &Packed) -> bool {
    !pack_file(&packed.pack).unwrap().exists()
}

#[test]
fn takes_the_commits_onto_a_new_branch_and_leaves_both_checkouts_alone() {
    let two = two("commits");
    let there_before = (standing(&two.there), refs(&two.there));
    let here_before = standing(&two.here);
    let packed = pack(&two.there).unwrap();
    assert_eq!(packed.remote.as_deref(), Some("github.com/example/demo"));
    assert_eq!(packed.branch.as_deref(), Some("fix-it"));
    assert_eq!((standing(&two.there), refs(&two.there)), there_before);

    let taken = take(&two.here, &asked(packed.clone(), Uncommitted::Leave)).unwrap();
    assert_eq!(taken.branch, "fix-it-taken");
    let tree = dunce::canonicalize(two.here.join(".claude/worktrees/fix-it-taken")).unwrap();
    assert_eq!(PathBuf::from(&taken.worktree), tree);
    assert_eq!(taken.session_branch.as_deref(), Some("fix-it"));
    assert_eq!(subjects(&taken), ["meter", "meter reads"]);
    assert_eq!(
        taken.commits[1].id,
        git(&two.there, &["rev-parse", "fix-it"]),
        "the commits are the session's as they are"
    );
    assert_eq!(
        files(&taken.files),
        [
            ("gone.txt".to_string(), Mark::Removed),
            ("meter.rs".to_string(), Mark::Added)
        ]
    );
    assert_eq!(taken.uncommitted, Uncommitted::Leave);
    assert_eq!(
        files(&taken.uncommitted_files),
        [
            ("README.md".to_string(), Mark::Changed),
            ("keep.txt".to_string(), Mark::Changed),
            ("notes.md".to_string(), Mark::Added)
        ]
    );
    assert_eq!(git(&tree, &["branch", "--show-current"]), "fix-it-taken");
    assert_eq!(
        git(
            &tree,
            &["status", "--porcelain=v1", "--untracked-files=all"]
        ),
        ""
    );
    assert_eq!(fs::read_to_string(tree.join("keep.txt")).unwrap(), "base\n");
    // The branch has no upstream: the starter pushes it as it chooses.
    assert!(crate::git::command(&tree)
        .args(["rev-parse", "--abbrev-ref", "@{upstream}"])
        .output()
        .map(|output| !output.status.success())
        .unwrap());

    // The session's checkout is as it was; the starter's own checkout too,
    // apart from the new branch and the worktree beside it.
    assert_eq!((standing(&two.there), refs(&two.there)), there_before);
    assert_eq!(standing(&two.here), here_before);
    assert!(gone(&packed));
    // Nothing reached the remote.
    assert_eq!(
        git(&two.remote, &["for-each-ref", "--format=%(refname)"]),
        "refs/heads/main"
    );
}

#[test]
fn takes_the_uncommitted_changes_as_one_more_commit() {
    let two = two("commit");
    let there_before = standing(&two.there);
    let packed = pack(&two.there).unwrap();
    let mut wanted = asked(packed, Uncommitted::Commit);
    wanted.message = Some("Finish the meter".into());
    let taken = take(&two.here, &wanted).unwrap();
    let tree = PathBuf::from(&taken.worktree);
    assert_eq!(taken.uncommitted, Uncommitted::Commit);
    assert_eq!(
        subjects(&taken),
        ["meter", "meter reads", "Finish the meter"]
    );
    assert_eq!(
        files(&taken.files),
        [
            ("README.md".to_string(), Mark::Changed),
            ("gone.txt".to_string(), Mark::Removed),
            ("keep.txt".to_string(), Mark::Changed),
            ("meter.rs".to_string(), Mark::Added),
            ("notes.md".to_string(), Mark::Added)
        ]
    );
    assert_eq!(
        fs::read_to_string(tree.join("keep.txt")).unwrap(),
        "staged then changed\n"
    );
    assert_eq!(
        git(
            &tree,
            &["status", "--porcelain=v1", "--untracked-files=all"]
        ),
        ""
    );
    // The commit is the starter's, under its own git identity.
    assert_eq!(
        git(&tree, &["log", "-1", "--format=%ae"]),
        "test@example.com"
    );
    assert_eq!(standing(&two.there), there_before);
}

#[test]
fn lays_the_uncommitted_changes_in_staged_when_asked() {
    let two = two("stage");
    let packed = pack(&two.there).unwrap();
    let taken = take(&two.here, &asked(packed, Uncommitted::Stage)).unwrap();
    let tree = PathBuf::from(&taken.worktree);
    assert_eq!(taken.uncommitted, Uncommitted::Stage);
    assert_eq!(subjects(&taken), ["meter", "meter reads"]);
    assert_eq!(
        git(
            &tree,
            &["status", "--porcelain=v1", "--untracked-files=all"]
        ),
        "M  README.md\nM  keep.txt\nA  notes.md"
    );
    assert_eq!(taken.files.len(), 5);
}

#[test]
fn a_second_take_of_the_same_session_is_numbered() {
    let two = two("again");
    let first = take(
        &two.here,
        &asked(pack(&two.there).unwrap(), Uncommitted::Leave),
    )
    .unwrap();
    let second = take(
        &two.here,
        &asked(pack(&two.there).unwrap(), Uncommitted::Leave),
    )
    .unwrap();
    assert_eq!(first.branch, "fix-it-taken");
    assert_eq!(second.branch, "fix-it-taken-2");
    assert_ne!(first.worktree, second.worktree);
}

/// The other machine's half: the pack read in pieces and written into a
/// pack of the starter's, which is taken.
#[test]
fn a_pack_carried_in_pieces_is_taken_the_same() {
    let two = two("pieces");
    let packed = pack(&two.there).unwrap();
    let mut from = 0u64;
    let mut copy: Option<String> = None;
    loop {
        let piece = read_piece(&packed.pack, from).unwrap();
        if piece.is_empty() {
            break;
        }
        from += base64::engine::general_purpose::STANDARD
            .decode(&piece)
            .unwrap()
            .len() as u64;
        copy = Some(write_piece(copy.as_deref(), &piece).unwrap());
    }
    assert_eq!(from, packed.bytes);
    drop_pack(&packed.pack).unwrap();
    assert!(gone(&packed));
    let carried = Packed {
        pack: copy.unwrap(),
        ..packed
    };
    let taken = take(&two.here, &asked(carried.clone(), Uncommitted::Commit)).unwrap();
    assert_eq!(taken.commits.len(), 3);
    assert!(gone(&carried));
}

/// A session on the same machine, in a worktree of the starter's own
/// project.
#[test]
fn takes_from_a_worktree_of_the_same_project() {
    let two = two("same");
    let session = crate::git::worktree_add(&two.here, "fix-it").unwrap();
    let session = PathBuf::from(session);
    fs::write(session.join("meter.rs"), "pub fn meter() {}\n").unwrap();
    git(&session, &["add", "-A"]);
    git(&session, &["commit", "-qm", "meter"]);
    uncommitted(&session);
    let before = standing(&session);
    let taken = take(
        &two.here,
        &asked(pack(&session).unwrap(), Uncommitted::Commit),
    )
    .unwrap();
    assert_eq!(taken.branch, "fix-it-taken");
    assert_eq!(subjects(&taken)[0], "meter");
    assert_eq!(taken.commits.len(), 2);
    assert_eq!(standing(&session), before);
    assert_eq!(git(&session, &["branch", "--show-current"]), "fix-it");
    assert_eq!(git(&two.here, &["branch", "--show-current"]), "main");
}

#[test]
fn refuses_work_of_another_repository() {
    let two = two("another");
    git(
        &two.here,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/example/other.git",
        ],
    );
    let before = (standing(&two.here), refs(&two.here));
    let packed = pack(&two.there).unwrap();
    let error = take(&two.here, &asked(packed.clone(), Uncommitted::Leave)).unwrap_err();
    assert!(error.contains("another repository"), "{error}");
    assert!(error.contains("github.com/example/demo"), "{error}");
    assert_eq!((standing(&two.here), refs(&two.here)), before);
    assert!(gone(&packed));
}

/// The ssh configuration of the session's machine in the tests below: the
/// alias `github.com-work` leads to GitHub and `gitlab-work` to GitLab.
fn their_ssh(asked: &ssh_alias::Lookup) -> Option<ssh_alias::Endpoint> {
    let hostname = match asked.host {
        "github.com-work" => "github.com",
        "gitlab-work" => "gitlab.com",
        _ => return None,
    };
    Some(ssh_alias::Endpoint {
        hostname: hostname.into(),
        port: 22,
        user: "someone".into(),
    })
}

/// A starter's machine whose ssh configuration holds no alias.
fn no_ssh(_: &ssh_alias::Lookup) -> Option<ssh_alias::Endpoint> {
    None
}

#[test]
fn takes_work_whose_remote_names_an_ssh_host_alias() {
    let two = two("alias");
    git(
        &two.there,
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com-work:example/demo.git",
        ],
    );
    let packed = pack_resolving(&two.there, &their_ssh).unwrap();
    assert_eq!(packed.remote.as_deref(), Some("github.com/example/demo"));
    let taken = take_resolving(&two.here, &asked(packed, Uncommitted::Leave), &no_ssh).unwrap();
    assert_eq!(taken.branch, "fix-it-taken");
}

#[test]
fn refuses_work_whose_ssh_host_alias_leads_to_another_repository() {
    let two = two("alias-other");
    git(
        &two.there,
        &[
            "remote",
            "set-url",
            "origin",
            "git@gitlab-work:example/demo.git",
        ],
    );
    let packed = pack_resolving(&two.there, &their_ssh).unwrap();
    assert_eq!(packed.remote.as_deref(), Some("gitlab.com/example/demo"));
    let error = take_resolving(&two.here, &asked(packed, Uncommitted::Leave), &no_ssh).unwrap_err();
    assert!(error.contains("another repository"), "{error}");
}

/// Both checkouts name the remote through the same alias: the same machine,
/// or two whose configurations agree. They match whether or not ssh can
/// resolve the alias.
#[test]
fn takes_work_when_both_remotes_name_the_same_alias() {
    for (name, resolve) in [
        ("alias-both", &their_ssh as &Resolve),
        ("alias-unresolved", &no_ssh as &Resolve),
    ] {
        let two = two(name);
        for dir in [&two.there, &two.here] {
            git(
                dir,
                &[
                    "remote",
                    "set-url",
                    "origin",
                    "git@github.com-work:example/demo.git",
                ],
            );
        }
        let packed = pack_resolving(&two.there, resolve).unwrap();
        let taken = take_resolving(&two.here, &asked(packed, Uncommitted::Leave), resolve);
        assert_eq!(taken.unwrap().branch, "fix-it-taken", "{name}");
    }
}

/// The starter's clone names its remote through an alias and the session's
/// does not.
#[test]
fn takes_work_into_a_project_whose_remote_names_an_alias() {
    let two = two("alias-here");
    git(
        &two.here,
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com-work:example/demo.git",
        ],
    );
    let packed = pack_resolving(&two.there, &no_ssh).unwrap();
    let taken = take_resolving(&two.here, &asked(packed, Uncommitted::Leave), &their_ssh);
    assert_eq!(taken.unwrap().branch, "fix-it-taken");
}

/// Two clones naming the same alias, packed where ssh resolves it and taken
/// where it cannot.
#[test]
fn takes_work_naming_the_same_alias_where_only_the_session_resolves_it() {
    let two = two("alias-there-only");
    for dir in [&two.there, &two.here] {
        git(
            dir,
            &[
                "remote",
                "set-url",
                "origin",
                "git@github.com-work:example/demo.git",
            ],
        );
    }
    let packed = pack_resolving(&two.there, &their_ssh).unwrap();
    assert_eq!(packed.remote.as_deref(), Some("github.com/example/demo"));
    assert_eq!(
        packed.remote_as_written.as_deref(),
        Some("git@github.com-work/~/example/demo.git")
    );
    let taken = take_resolving(&two.here, &asked(packed, Uncommitted::Leave), &no_ssh);
    assert_eq!(taken.unwrap().branch, "fix-it-taken");
}

/// One alias name that leads to GitHub on the session's machine and to
/// GitLab on the starter's.
#[test]
fn refuses_the_same_alias_leading_to_different_repositories() {
    let two = two("alias-differs");
    for dir in [&two.there, &two.here] {
        git(
            dir,
            &["remote", "set-url", "origin", "git@work:example/demo.git"],
        );
    }
    let to = |hostname: &'static str| {
        move |_: &ssh_alias::Lookup| {
            Some(ssh_alias::Endpoint {
                hostname: hostname.into(),
                port: 22,
                user: "git".into(),
            })
        }
    };
    let packed = pack_resolving(&two.there, &to("github.com")).unwrap();
    let error = take_resolving(
        &two.here,
        &asked(packed, Uncommitted::Leave),
        &to("gitlab.com"),
    )
    .unwrap_err();
    assert!(error.contains("another repository"), "{error}");
}

#[test]
fn refuses_a_project_with_no_remote_to_tell_it_by() {
    let two = two("no-remote");
    git(&two.there, &["remote", "remove", "origin"]);
    let packed = pack(&two.there).unwrap();
    assert_eq!(packed.remote, None);
    let error = take(&two.here, &asked(packed, Uncommitted::Leave)).unwrap_err();
    assert!(error.contains("no remote"), "{error}");
}

#[test]
fn refuses_work_built_on_commits_the_starter_lacks() {
    let two = two("lacks");
    // The session's branch begins at a commit pushed after the starter
    // last fetched.
    git(&two.there, &["switch", "-q", "--discard-changes", "main"]);
    git(&two.there, &["clean", "-qfd"]);
    fs::write(two.there.join("later.txt"), "later\n").unwrap();
    git(&two.there, &["add", "-A"]);
    git(&two.there, &["commit", "-qm", "later"]);
    git(&two.there, &["push", "-q", "origin", "main"]);
    git(&two.there, &["switch", "-q", "-c", "on-later"]);
    fs::write(two.there.join("more.txt"), "more\n").unwrap();
    git(&two.there, &["add", "-A"]);
    git(&two.there, &["commit", "-qm", "more"]);
    let before = (standing(&two.here), refs(&two.here));
    let error = take(
        &two.here,
        &asked(pack(&two.there).unwrap(), Uncommitted::Leave),
    )
    .unwrap_err();
    assert!(error.contains("Fetch from the remote"), "{error}");
    assert_eq!((standing(&two.here), refs(&two.here)), before);
}

#[test]
fn refuses_a_checkout_with_nothing_to_take() {
    let two = two("nothing");
    let error = pack(&two.here).unwrap_err();
    assert!(error.contains("no work to take"), "{error}");
}

#[test]
fn refuses_leaving_out_all_a_session_holds_when_it_is_uncommitted() {
    let two = two("only-open");
    uncommitted(&two.here);
    let before = (standing(&two.there), refs(&two.there));
    let packed = pack(&two.here).unwrap();
    let error = take(&two.there, &asked(packed.clone(), Uncommitted::Leave)).unwrap_err();
    assert!(error.contains("only uncommitted changes"), "{error}");
    assert!(gone(&packed));
    assert_eq!((standing(&two.there), refs(&two.there)), before);
    let packed = pack(&two.here).unwrap();
    let taken = take(&two.there, &asked(packed, Uncommitted::Commit)).unwrap();
    assert_eq!(subjects(&taken), ["Uncommitted work of Fix it"]);
}

#[test]
fn refuses_commits_that_hold_a_file_never_carried() {
    let two = two("never");
    fs::write(two.there.join(".env"), "TOKEN=1\n").unwrap();
    git(&two.there, &["add", "-f", ".env"]);
    git(&two.there, &["commit", "-qm", "env"]);
    let before = (standing(&two.there), refs(&two.there));
    let error = pack(&two.there).unwrap_err();
    assert!(error.contains(".env"), "{error}");
    assert!(error.contains("never carries"), "{error}");
    assert_eq!((standing(&two.there), refs(&two.there)), before);
}

#[test]
fn refuses_a_pack_id_it_did_not_make() {
    for id in [
        "../x",
        "",
        "ABCDEF0123456789ABCDEF0123456789",
        "x".repeat(32).as_str(),
    ] {
        assert!(read_piece(id, 0).is_err(), "{id}");
        assert!(drop_pack(id).is_err(), "{id}");
        assert!(write_piece(Some(id), "").is_err(), "{id}");
    }
}

#[cfg(unix)]
#[test]
fn refuses_a_folder_for_packs_others_can_reach() {
    use std::os::unix::fs::PermissionsExt;
    let root = Scratch::new("take-work-folder");
    let open = root.join("open");
    fs::create_dir_all(&open).unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(private_folder(&open)
        .unwrap_err()
        .contains("not this user's alone"));
    fs::set_permissions(&open, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(private_folder(&open).is_ok());
    let link = root.join("link");
    std::os::unix::fs::symlink(&open, &link).unwrap();
    assert!(private_folder(&link).unwrap_err().contains("not a folder"));
}

#[test]
fn a_part_of_a_pack_is_answered_in_one_frame_of_the_relay() {
    use crate::relay::records::{Outgoing, Packer};
    let part = base64::engine::general_purpose::STANDARD.encode(vec![0xa5; PART_BYTES]);
    let answer = serde_json::json!({ "id": u64::MAX, "result": part }).to_string();
    let mut packer = Packer::default();
    packer.push(&Outgoing::Message(answer).encode());
    assert_eq!(packer.take_all().len(), 1);
}

/// Which reads fail, by the method, where it reads from and the call's
/// number, and with what error.
type Fails = Box<dyn Fn(&str, u64, usize) -> Option<String>>;

/// A machine holding `pack`, answering reads as a Chord with parts does,
/// or without them, and failing the reads `fails` says to.
struct Holder {
    pack: Vec<u8>,
    parts: bool,
    calls: std::cell::RefCell<Vec<(String, u64)>>,
    fails: Fails,
    /// What a read answers in place of the piece, by where it reads from.
    answers: Box<dyn Fn(u64) -> Option<serde_json::Value>>,
    /// How many times the carry waited for the connection to be back.
    waits: std::cell::Cell<usize>,
}

impl Holder {
    fn new(bytes: usize, parts: bool) -> Self {
        Holder {
            pack: (0..bytes).map(|at| (at % 251) as u8).collect(),
            parts,
            calls: Default::default(),
            fails: Box::new(|_, _, _| None),
            answers: Box::new(|_| None),
            waits: Default::default(),
        }
    }

    fn read(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
        let from = params["from"].as_u64().unwrap();
        let mut calls = self.calls.borrow_mut();
        calls.push((method.to_string(), from));
        if let Some(error) = (self.fails)(method, from, calls.len()) {
            return Err(error);
        }
        if let Some(answer) = (self.answers)(from) {
            return Ok(answer);
        }
        let most = match method {
            "work_pack_part" if self.parts => PART_BYTES,
            "work_pack_read" => PIECE_BYTES,
            other => return Err(format!("{}: {other}", crate::protocol::NO_SUCH_METHOD)),
        };
        let from = (from as usize).min(self.pack.len());
        let to = (from + most).min(self.pack.len());
        Ok(serde_json::json!(
            base64::engine::general_purpose::STANDARD.encode(&self.pack[from..to])
        ))
    }

    /// Carries the pack, with `broke_off` telling a broken connection, and
    /// the connection back each time it is waited for.
    fn carry(&self, broke_off: &dyn Fn(&str) -> bool) -> Result<Vec<u8>, String> {
        self.carry_of(self.pack.len() as u64, broke_off)
    }

    /// [`Holder::carry`] of a pack said to be `bytes` long.
    fn carry_of(&self, bytes: u64, broke_off: &dyn Fn(&str) -> bool) -> Result<Vec<u8>, String> {
        let mut carried = Vec::new();
        carry(
            "pack",
            bytes,
            &|method, params| self.read(method, params),
            broke_off,
            &|| {
                self.waits.set(self.waits.get() + 1);
                true
            },
            &mut |piece| {
                carried.extend(
                    base64::engine::general_purpose::STANDARD
                        .decode(piece)
                        .unwrap(),
                );
                Ok(())
            },
        )?;
        Ok(carried)
    }

    fn methods(&self) -> Vec<String> {
        let mut methods: Vec<String> = self.calls.borrow().iter().map(|(m, _)| m.clone()).collect();
        methods.dedup();
        methods
    }
}

const BROKE_OFF: &str = "the connection closed: the session through the relay broke off";

#[test]
fn carrying_reads_a_pack_part_by_part() {
    let holder = Holder::new(3 * PART_BYTES + 10, true);
    assert_eq!(holder.carry(&|_| false).unwrap(), holder.pack);
    assert_eq!(holder.methods(), ["work_pack_part"]);
    assert_eq!(
        holder.calls.borrow().len(),
        5,
        "four parts and the empty end"
    );
}

#[test]
fn carrying_reads_a_part_again_once_the_connection_is_back() {
    let mut holder = Holder::new(3 * PART_BYTES, true);
    holder.fails = Box::new(|_, from, call| {
        (from == PART_BYTES as u64 && call <= 3).then(|| BROKE_OFF.to_string())
    });
    assert_eq!(
        holder.carry(&|error| error == BROKE_OFF).unwrap(),
        holder.pack
    );
}

#[test]
fn carrying_gives_up_when_a_part_keeps_breaking_off() {
    let mut holder = Holder::new(3 * PART_BYTES, true);
    holder.fails = Box::new(|_, from, _| (from > 0).then(|| BROKE_OFF.to_string()));
    assert_eq!(holder.carry(&|_| true).unwrap_err(), BROKE_OFF);
    assert_eq!(holder.calls.borrow().len(), 2 + CARRY_TRIES as usize);
}

#[test]
fn carrying_does_not_read_again_what_the_machine_refused() {
    let mut holder = Holder::new(PART_BYTES, true);
    holder.fails = Box::new(|_, _, _| Some("That pack of work is gone".into()));
    assert_eq!(
        holder.carry(&|_| false).unwrap_err(),
        "That pack of work is gone"
    );
    assert_eq!(holder.calls.borrow().len(), 1);
}

#[test]
fn carrying_from_a_chord_without_parts_reads_it_in_pieces() {
    let holder = Holder::new(PIECE_BYTES + 10, false);
    assert_eq!(holder.carry(&|_| false).unwrap(), holder.pack);
    assert_eq!(holder.methods(), ["work_pack_part", "work_pack_read"]);
}

#[test]
fn carrying_a_large_pack_from_a_chord_without_parts_says_to_update_it_when_it_breaks_off() {
    let mut holder = Holder::new(312 * 1024, false);
    holder.fails =
        Box::new(|method, _, _| (method == "work_pack_read").then(|| BROKE_OFF.to_string()));
    let error = holder.carry(&|_| true).unwrap_err();
    assert!(
        error.contains("too old to hand over work of 312 KB; update it there"),
        "{error}"
    );
    assert!(error.contains(BROKE_OFF), "{error}");
    assert_eq!(holder.calls.borrow().len(), 2, "a piece is not read again");
    assert_eq!(holder.waits.get(), 0, "nor waited for");
}

#[test]
fn carrying_gives_up_when_the_connection_is_not_back() {
    let mut holder = Holder::new(3 * PART_BYTES, true);
    holder.fails = Box::new(|_, from, _| (from > 0).then(|| BROKE_OFF.to_string()));
    let error = carry(
        "pack",
        holder.pack.len() as u64,
        &|method, params| holder.read(method, params),
        &|_| true,
        &|| false,
        &mut |_| Ok(()),
    )
    .unwrap_err();
    assert_eq!(error, BROKE_OFF);
    assert_eq!(holder.calls.borrow().len(), 2, "not read again");
}

#[test]
fn carrying_says_so_when_the_work_comes_across_short() {
    let holder = Holder::new(2 * PART_BYTES, true);
    let error = holder
        .carry_of(2 * PART_BYTES as u64 + 1, &|_| false)
        .unwrap_err();
    assert!(error.contains("came across short"), "{error}");
}

#[test]
fn carrying_says_so_when_the_work_comes_across_long() {
    let holder = Holder::new(2 * PART_BYTES, true);
    let error = holder
        .carry_of(PART_BYTES as u64 + 1, &|_| false)
        .unwrap_err();
    assert!(error.contains("came across long"), "{error}");
}

#[test]
fn carrying_says_so_when_a_part_is_longer_than_asked() {
    let mut holder = Holder::new(4 * PART_BYTES, true);
    holder.answers = Box::new(|from| {
        (from == 0).then(|| {
            serde_json::json!(
                base64::engine::general_purpose::STANDARD.encode(vec![1u8; PART_BYTES + 1])
            )
        })
    });
    let error = holder.carry(&|_| false).unwrap_err();
    assert!(error.contains("came across long"), "{error}");
}

#[test]
fn carrying_says_so_when_a_part_is_not_data() {
    let mut holder = Holder::new(PART_BYTES, true);
    holder.answers = Box::new(|_| Some(serde_json::json!({ "pack": "else" })));
    let error = holder.carry(&|_| false).unwrap_err();
    assert!(error.contains("came across garbled"), "{error}");
}

#[test]
fn carrying_from_a_chord_without_parts_passes_on_what_it_refused() {
    let mut holder = Holder::new(312 * 1024, false);
    holder.fails = Box::new(|method, _, _| {
        (method == "work_pack_read").then(|| "That pack of work is gone".to_string())
    });
    assert_eq!(
        holder.carry(&|_| false).unwrap_err(),
        "That pack of work is gone"
    );
}
