use super::*;
use crate::scratch::Scratch;

/// The table as Antigravity CLI 1.5.20 makes it, with a column of a later
/// version after its own.
const SCHEMA: &str = "CREATE TABLE `conversation_summaries` (`conversation_id` text,`title` text NOT NULL DEFAULT \"\",`preview` text NOT NULL DEFAULT \"\",`step_count` integer NOT NULL DEFAULT 0,`last_modified_time` datetime NOT NULL,`workspace_uris` text NOT NULL,`status` text NOT NULL DEFAULT \"\",`source` text NOT NULL DEFAULT \"\",`project_id` text NOT NULL DEFAULT \"\",`agent_name` text NOT NULL DEFAULT \"\",`parent_conversation_id` text NOT NULL DEFAULT \"\",`nesting_depth` integer NOT NULL DEFAULT 0,`last_user_input_time` datetime NOT NULL,`app_data_dir` text NOT NULL DEFAULT \"\",`raw_summary` blob,`later_column` text NOT NULL DEFAULT \"\",PRIMARY KEY (`conversation_id`));";

struct Conversation<'a> {
    id: &'a str,
    title: &'a str,
    preview: &'a str,
    steps: i64,
    modified: &'a str,
    active: Option<&'a str>,
    workspaces: Vec<String>,
    parent: &'a str,
    depth: i64,
}

fn conversation<'a>(id: &'a str, modified: &'a str, workspaces: Vec<String>) -> Conversation<'a> {
    Conversation {
        id,
        title: "",
        preview: "a first prompt",
        steps: 2,
        modified,
        active: None,
        workspaces,
        parent: "",
        depth: 0,
    }
}

fn uri(path: &Path) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

/// Antigravity CLI's folder under a scratch home, with an index holding
/// `conversations` in its own schema and journal mode, closed as
/// Antigravity CLI leaves it, with no log beside it.
fn index(home: &Path, conversations: &[Conversation]) -> PathBuf {
    let dir = home.join(".gemini");
    std::fs::create_dir_all(dir.join(CLI_DIR)).unwrap();
    let db = Connection::open(dir.join(CLI_DIR).join(INDEX)).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.execute_batch(SCHEMA).unwrap();
    for c in conversations {
        db.execute(
            "INSERT INTO conversation_summaries (conversation_id, title, preview, step_count, \
             last_modified_time, workspace_uris, status, parent_conversation_id, nesting_depth, \
             last_user_input_time, app_data_dir, later_column) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'CASCADE_RUN_STATUS_IDLE', ?7, ?8, ?9, 'antigravity-cli', 'later')",
            rusqlite::params![
                c.id,
                c.title,
                c.preview,
                c.steps,
                c.modified,
                serde_json::to_string(&c.workspaces).unwrap(),
                c.parent,
                c.depth,
                c.active.unwrap_or(c.modified)
            ],
        )
        .unwrap();
    }
    drop(db);
    assert!(!log(&dir).exists());
    dir
}

fn log(dir: &Path) -> PathBuf {
    dir.join(CLI_DIR).join(format!("{INDEX}-wal"))
}

/// The names in the index's folder.
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join(CLI_DIR))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn ids(list: &[Transcript]) -> Vec<&str> {
    list.iter().map(|t| t.id.as_str()).collect()
}

#[test]
fn lists_a_project_s_conversations_and_its_worktrees_newest_first() {
    let home = Scratch::new("agy-index-list");
    let project = home.join("dev/demo");
    let sibling = home.join("dev/demo-two");
    let worktree = project.join(".claude/worktrees/gerrit");
    let dir = index(
        &home,
        &[
            conversation("old", "2026-11-30 08:00:00.5+00:00", vec![uri(&project)]),
            conversation("tree", "2026-12-01 09:00:00+00:00", vec![uri(&worktree)]),
            conversation("other", "2026-12-01 10:00:00+00:00", vec![uri(&sibling)]),
            conversation("new", "2026-12-01 11:00:00+00:00", vec![uri(&project)]),
        ],
    );
    let listed = list(&dir, &project);
    assert_eq!(ids(&listed), ["new", "tree", "old"]);
    assert_eq!(listed[0].modified, 1_796_122_800);
    assert_eq!(listed[0].cwd, None);
    assert_eq!(
        listed[1].cwd.as_deref().map(Path::new),
        Some(worktree.as_path())
    );
    assert_eq!(listed[0].title.as_deref(), Some("a first prompt"));
    assert_eq!(ids(&list(&dir, &sibling)), ["other"]);
}

#[test]
fn several_projects_are_listed_in_the_order_given_from_one_read() {
    let home = Scratch::new("agy-index-many");
    let (a, b, c) = (home.join("a"), home.join("b"), home.join("c"));
    let dir = index(
        &home,
        &[
            conversation("in-a", "2026-12-01 09:00:00+00:00", vec![uri(&a)]),
            conversation("in-b", "2026-12-01 09:00:00+00:00", vec![uri(&b)]),
            // A conversation started in b and given a besides is b's alone.
            conversation("both", "2026-12-01 10:00:00+00:00", vec![uri(&b), uri(&a)]),
        ],
    );
    let many = list_many(&dir, &[b.clone(), c, a]);
    assert_eq!(ids(&many[0]), ["both", "in-b"]);
    assert!(many[1].is_empty());
    assert_eq!(ids(&many[2]), ["in-a"]);
}

#[test]
fn a_folder_written_through_a_symlink_matches_its_target_either_way() {
    let home = Scratch::new("agy-index-link");
    let real = home.join("private/tmp");
    std::fs::create_dir_all(real.join("proj/wt")).unwrap();
    let link = home.join("tmp");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&real, &link).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_dir(&real, &link).unwrap();
    let real = dunce::canonicalize(&real).unwrap();
    let dir = index(
        &home,
        &[
            conversation(
                "linked",
                "2026-12-01 09:00:00+00:00",
                vec![uri(&link.join("proj"))],
            ),
            conversation(
                "resolved",
                "2026-12-01 10:00:00+00:00",
                vec![uri(&real.join("proj/wt"))],
            ),
        ],
    );
    for project in [link.join("proj"), real.join("proj")] {
        let listed = list(&dir, &project);
        assert_eq!(
            ids(&listed),
            ["resolved", "linked"],
            "{}",
            project.display()
        );
        assert_eq!(
            listed[0].cwd.as_deref(),
            Some(project.join("wt").to_str().unwrap())
        );
        assert_eq!(listed[1].cwd, None);
    }
}

#[test]
fn an_unprompted_conversation_and_a_subagent_s_are_not_listed() {
    let home = Scratch::new("agy-index-unprompted");
    let project = home.join("p");
    let dir = index(
        &home,
        &[
            Conversation {
                steps: 0,
                ..conversation(
                    "unprompted",
                    "0001-01-01 00:00:00+00:00",
                    vec![uri(&project)],
                )
            },
            Conversation {
                parent: "kept",
                ..conversation("child", "2026-12-01 10:00:00+00:00", vec![uri(&project)])
            },
            Conversation {
                depth: 1,
                ..conversation("deep", "2026-12-01 10:00:00+00:00", vec![uri(&project)])
            },
            conversation("kept", "2026-12-01 09:00:00+00:00", vec![uri(&project)]),
        ],
    );
    assert_eq!(ids(&list(&dir, &project)), ["kept"]);
}

#[test]
fn a_title_is_the_one_given_else_the_tidied_first_prompt() {
    let home = Scratch::new("agy-index-title");
    let project = home.join("p");
    let dir = index(
        &home,
        &[
            Conversation {
                title: "  Fix the parser  ",
                ..conversation("titled", "2026-12-01 09:00:00+00:00", vec![uri(&project)])
            },
            Conversation {
                preview: "  line one\n\n  line two ",
                ..conversation(
                    "previewed",
                    "2026-12-01 08:00:00+00:00",
                    vec![uri(&project)],
                )
            },
            Conversation {
                preview: "   ",
                ..conversation("blank", "2026-12-01 07:00:00+00:00", vec![uri(&project)])
            },
        ],
    );
    assert_eq!(title_of(&dir, "titled").as_deref(), Some("Fix the parser"));
    assert_eq!(
        title_of(&dir, "previewed").as_deref(),
        Some("line one line two")
    );
    assert_eq!(title_of(&dir, "blank"), None);
    assert_eq!(title_of(&dir, "not-there"), None);
    let titles: Vec<Option<String>> = list(&dir, &project).into_iter().map(|t| t.title).collect();
    assert_eq!(
        titles,
        [
            Some("Fix the parser".into()),
            Some("line one line two".into()),
            None
        ]
    );
}

#[test]
fn the_size_is_the_readable_record_s() {
    let home = Scratch::new("agy-index-size");
    let project = home.join("p");
    let dir = index(
        &home,
        &[conversation(
            "sized",
            "2026-12-01 09:00:00+00:00",
            vec![uri(&project)],
        )],
    );
    assert_eq!(list(&dir, &project)[0].size, 0);
    let path = transcript_path(&dir, "sized").unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{}\n{}\n").unwrap();
    assert_eq!(list(&dir, &project)[0].size, 6);
}

#[test]
fn a_missing_known_column_leaves_its_field_empty() {
    let home = Scratch::new("agy-index-older");
    let project = home.join("p");
    let dir = home.join(".gemini");
    std::fs::create_dir_all(dir.join(CLI_DIR)).unwrap();
    let db = Connection::open(dir.join(CLI_DIR).join(INDEX)).unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries (conversation_id text, preview text, workspace_uris text, extra integer);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO conversation_summaries VALUES ('bare', 'what was asked', ?1, 7)",
        [serde_json::to_string(&[uri(&project)]).unwrap()],
    )
    .unwrap();
    drop(db);
    let listed = list(&dir, &project);
    assert_eq!(ids(&listed), ["bare"]);
    assert_eq!(listed[0].modified, 0);
    assert_eq!(listed[0].title.as_deref(), Some("what was asked"));
}

#[test]
fn an_index_with_no_such_table_or_none_at_all_lists_nothing() {
    let home = Scratch::new("agy-index-empty");
    let project = home.join("p");
    let dir = home.join(".gemini");
    assert!(list(&dir, &project).is_empty());
    assert_eq!(title_of(&dir, "any"), None);
    std::fs::create_dir_all(dir.join(CLI_DIR)).unwrap();
    std::fs::write(dir.join(CLI_DIR).join(INDEX), b"").unwrap();
    assert!(list(&dir, &project).is_empty());
    std::fs::write(dir.join(CLI_DIR).join(INDEX), b"not a database at all").unwrap();
    assert!(list(&dir, &project).is_empty());
    assert_eq!(list_many(&dir, &[project.clone(), project]).len(), 2);
}

#[test]
fn listing_leaves_the_index_s_folder_as_it_was() {
    let home = Scratch::new("agy-index-untouched");
    let project = home.join("p");
    let dir = index(
        &home,
        &[conversation(
            "kept",
            "2026-12-01 09:00:00+00:00",
            vec![uri(&project)],
        )],
    );
    let path = dir.join(CLI_DIR).join(INDEX);
    let (before, contents) = (entries(&dir), std::fs::read(&path).unwrap());
    assert_eq!(before, [INDEX]);
    assert_eq!(ids(&list(&dir, &project)), ["kept"]);
    assert_eq!(title_of(&dir, "kept").as_deref(), Some("a first prompt"));
    assert_eq!(entries(&dir), before);
    assert_eq!(std::fs::read(&path).unwrap(), contents);
}

#[test]
fn an_index_mid_write_lists_what_was_last_committed_and_makes_no_file() {
    let home = Scratch::new("agy-index-locked");
    let project = home.join("p");
    let dir = index(
        &home,
        &[conversation(
            "held",
            "2026-12-01 09:00:00+00:00",
            vec![uri(&project)],
        )],
    );
    let writer = Connection::open(dir.join(CLI_DIR).join(INDEX)).unwrap();
    writer
        .execute(
            "INSERT INTO conversation_summaries (conversation_id, step_count, last_modified_time, \
             workspace_uris, last_user_input_time) VALUES ('committed', 1, ?1, ?2, ?1)",
            [
                "2026-12-01 10:00:00+00:00",
                &serde_json::to_string(&[uri(&project)]).unwrap(),
            ],
        )
        .unwrap();
    writer.execute_batch("BEGIN IMMEDIATE;").unwrap();
    writer
        .execute(
            "UPDATE conversation_summaries SET title = 'unsaved', last_modified_time = ?1",
            ["2026-12-01 11:00:00+00:00"],
        )
        .unwrap();
    assert!(log(&dir).exists());
    let before = entries(&dir);
    let started = std::time::Instant::now();
    let listed = list(&dir, &project);
    // The read gives up on the write after its short wait; a read that
    // waited on it for good would not come back, so only that fails here.
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(ids(&listed), ["committed", "held"]);
    assert_eq!(listed[1].title.as_deref(), Some("a first prompt"));
    assert_eq!(title_of(&dir, "held").as_deref(), Some("a first prompt"));
    assert_eq!(entries(&dir), before);
    writer.execute_batch("ROLLBACK;").unwrap();
}

#[test]
fn a_conversation_is_dated_used_by_its_last_prompt() {
    let home = Scratch::new("agy-index-active");
    let project = home.join("p");
    let dir = index(
        &home,
        &[
            Conversation {
                active: Some("2026-12-01 08:00:00+00:00"),
                ..conversation("used", "2026-12-01 09:00:00+00:00", vec![uri(&project)])
            },
            Conversation {
                active: Some("0001-01-01 00:00:00+00:00"),
                ..conversation("unset", "2026-12-01 07:00:00+00:00", vec![uri(&project)])
            },
        ],
    );
    let listed = list(&dir, &project);
    assert_eq!(ids(&listed), ["used", "unset"]);
    assert_eq!(listed[0].active, Some(1_796_112_000));
    assert_eq!(listed[0].modified, 1_796_115_600);
    assert_eq!(listed[1].active, None);
}

#[test]
fn a_lower_case_drive_letter_is_also_given_in_upper_case() {
    assert_eq!(
        upper_drive(Path::new("c:\\dev\\demo")),
        Some(PathBuf::from("C:\\dev\\demo"))
    );
    assert_eq!(upper_drive(Path::new("C:\\dev")), None);
    assert_eq!(upper_drive(Path::new("/home/u")), None);
    assert_eq!(upper_drive(Path::new("")), None);
}

#[test]
fn a_transcript_path_is_given_only_for_a_plain_id() {
    let dir = Path::new("/home/u/.gemini");
    assert_eq!(
        transcript_path(dir, "0b7c2f4e-3a91-4d5e-8f60-1c2d3e4f5a6b").unwrap(),
        dir.join("antigravity-cli/brain/0b7c2f4e-3a91-4d5e-8f60-1c2d3e4f5a6b/.system_generated/logs/transcript.jsonl")
    );
    for id in ["", ".", "..", "../x", "a/b", "a\\b", "a..b"] {
        assert_eq!(transcript_path(dir, id), None, "{id:?}");
    }
}

#[test]
fn a_conversation_is_cleaned_only_when_both_its_stored_file_and_index_row_are_gone() {
    let home = Scratch::new("agy-index-cleaned");
    let project = home.join("p");
    let dir = index(
        &home,
        &[
            Conversation {
                title: "Kept db",
                ..conversation("kept-db", "2026-12-01 10:00:00+00:00", vec![uri(&project)])
            },
            Conversation {
                title: "Kept pb",
                ..conversation("kept-pb", "2026-12-01 09:00:00+00:00", vec![uri(&project)])
            },
            Conversation {
                title: "Lazy",
                ..conversation("lazy", "2026-12-01 11:00:00+00:00", vec![uri(&project)])
            },
        ],
    );
    // Without conversations/, cleaned is false even for an unindexed id.
    assert!(!cleaned(&dir, "gone"));
    assert_eq!(ids(&list(&dir, &project)), ["lazy", "kept-db", "kept-pb"]);

    // With conversations/ readable, a row still in conversation_summaries.db
    // stays listed and is not cleaned even if its .db has not been written yet.
    let convs = dir.join(CLI_DIR).join("conversations");
    std::fs::create_dir_all(&convs).unwrap();
    std::fs::write(convs.join("kept-db.db"), b"").unwrap();
    std::fs::write(convs.join("kept-pb.pb"), b"").unwrap();
    let orphan_log = transcript_path(&dir, "gone").unwrap();
    std::fs::create_dir_all(orphan_log.parent().unwrap()).unwrap();
    std::fs::write(&orphan_log, "{}\n").unwrap();

    assert!(!cleaned(&dir, "kept-db"));
    assert!(!cleaned(&dir, "kept-pb"));
    assert!(
        !cleaned(&dir, "lazy"),
        "indexed row without .db yet is not treated as cleaned"
    );
    assert!(
        cleaned(&dir, "gone"),
        "absent from both conversations/ and conversation_summaries.db is cleaned even when brain/ log remains"
    );
    assert!(cleaned(&dir, "../kept-db"));
    assert_eq!(ids(&list(&dir, &project)), ["lazy", "kept-db", "kept-pb"]);
    assert_eq!(title_of(&dir, "lazy").as_deref(), Some("Lazy"));
}
