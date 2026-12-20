use super::*;
use crate::scratch::Scratch;
use crate::transcripts::TITLE_MAX_CHARS;

fn home(name: &str) -> Scratch {
    let dir = Scratch::new(&format!("transcripts-{name}"));
    dir
}

fn write_transcript(home: &Path, project: &Path, id: &str, body: &str) -> PathBuf {
    let dir = directory_for(home, project);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{id}.jsonl"));
    std::fs::write(&path, body).unwrap();
    path
}

#[test]
fn mangles_a_path_the_way_claude_code_does() {
    assert_eq!(
        mangle(Path::new("/home/ada/dev/demo")),
        "-home-ada-dev-demo"
    );
}

#[test]
fn names_a_long_folder_the_way_claude_code_shortens_it() {
    let short = Path::new("/home/ada/dev/demo");
    assert_eq!(folder_name(short), mangle(short));
    let long = format!("/home/ada/{}", "a".repeat(200));
    let name = folder_name(Path::new(&long));
    assert_eq!(
        &name[..FOLDER_MOST],
        &mangle(Path::new(&long))[..FOLDER_MOST]
    );
    // The hash Claude Code's own shortening gives for this path.
    assert_eq!(&name[FOLDER_MOST..], "-rvxyuq");
}

#[test]
fn mangling_replaces_every_kind_of_separator() {
    assert_eq!(mangle(Path::new("/a/b_c.d-e")), "-a-b-c-d-e");
}

// The reason the workbench keeps its own index keyed by the real path.
#[test]
fn mangling_is_lossy_and_cannot_be_reversed() {
    assert_eq!(mangle(Path::new("/a/b-c")), mangle(Path::new("/a/b_c")));
}

// A resume or a quit appends records that are not a turn, so the file's
// write time says nothing of when the session was last used.
#[test]
fn dates_a_session_by_its_last_turn_not_by_its_file() {
    let home = home("last-turn");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "used",
        concat!(
            r#"{"type":"user","cwd":"/home/ada/dev/demo","timestamp":"2026-11-01T08:00:00.000Z"}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-11-01T08:00:05.000Z"}"#,
            "\n",
            r#"{"type":"last-prompt","timestamp":"2026-11-20T10:00:00.000Z"}"#,
            "\n",
            r#"{"type":"system","subtype":"stop_hook_summary","timestamp":"2026-11-20T10:00:01.000Z"}"#,
            "\n"
        ),
    );
    write_transcript(&home, project, "bare", r#"{"type":"user"}"#);
    let found = list(&home, project);
    let used = found.iter().find(|item| item.id == "used").unwrap();
    assert_eq!(used.active, epoch_seconds("2026-11-01T08:00:05Z"));
    assert!(used.modified > used.active.unwrap());
    let bare = found.iter().find(|item| item.id == "bare").unwrap();
    assert_eq!(bare.active, None);
}

#[test]
fn finds_the_last_turn_further_back_than_the_first_window_reaches() {
    let home = home("far-turn");
    let project = Path::new("/home/ada/dev/demo");
    let filler = format!(
        "{{\"type\":\"attachment\",\"timestamp\":\"2026-11-20T10:00:00.000Z\",\"pad\":\"{}\"}}\n",
        "x".repeat(1000)
    );
    let mut body =
        String::from("{\"type\":\"assistant\",\"timestamp\":\"2026-11-01T08:00:05.000Z\"}\n");
    body.push_str(&filler.repeat(100));
    write_transcript(&home, project, "far", &body);
    let mut hopeless = String::new();
    hopeless.push_str("{\"type\":\"assistant\",\"timestamp\":\"2026-11-01T08:00:05.000Z\"}\n");
    hopeless.push_str(&filler.repeat(1200));
    write_transcript(&home, project, "hopeless", &hopeless);
    let found = list(&home, project);
    let far = found.iter().find(|item| item.id == "far").unwrap();
    assert_eq!(far.active, epoch_seconds("2026-11-01T08:00:05Z"));
    let hopeless = found.iter().find(|item| item.id == "hopeless").unwrap();
    assert_eq!(hopeless.active, None, "the search is bounded");
}

#[test]
fn a_project_with_no_history_has_no_sessions() {
    let home = home("empty");
    assert!(list(&home, Path::new("/home/ada/dev/never-used")).is_empty());
}

// A worktree's sessions belong to the project it is under, and say
// where they ran; a sibling project with a longer name is not one.
// The same session resumed inside a worktree is written there again
// under its id. One row, the one that moved last.
#[test]
fn lists_a_session_found_in_two_folders_once() {
    let home = home("twice");
    let project = Path::new("/home/ada/dev/demo");
    let worktree = Path::new("/home/ada/dev/demo/.claude/worktrees/gerrit");
    let older = write_transcript(
        &home,
        project,
        "same",
        r#"{"cwd":"/home/ada/dev/demo","type":"user"}"#,
    );
    write_transcript(
        &home,
        worktree,
        "same",
        r#"{"cwd":"/home/ada/dev/demo/.claude/worktrees/gerrit","type":"user"}"#,
    );
    let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
    std::fs::File::options()
        .write(true)
        .open(&older)
        .unwrap()
        .set_modified(earlier)
        .unwrap();
    let found = list(&home, project);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "same");
    assert_eq!(
        found[0].cwd.as_deref(),
        Some("/home/ada/dev/demo/.claude/worktrees/gerrit")
    );
}

#[test]
fn lists_sessions_from_worktrees_under_the_project() {
    let home = home("worktrees");
    let project = Path::new("/home/ada/dev/demo");
    let worktree = Path::new("/home/ada/dev/demo/.claude/worktrees/gerrit");
    let sibling = Path::new("/home/ada/dev/demo-v2");
    write_transcript(
        &home,
        project,
        "own",
        r#"{"cwd":"/home/ada/dev/demo","type":"user"}"#,
    );
    write_transcript(
        &home,
        worktree,
        "tree",
        r#"{"cwd":"/home/ada/dev/demo/.claude/worktrees/gerrit","type":"user"}"#,
    );
    write_transcript(
        &home,
        sibling,
        "other",
        r#"{"cwd":"/home/ada/dev/demo-v2","type":"user"}"#,
    );

    let found = list(&home, project);
    let mut ids: Vec<&str> = found.iter().map(|t| t.id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, ["own", "tree"]);
    let tree = found.iter().find(|t| t.id == "tree").unwrap();
    assert_eq!(
        tree.cwd.as_deref(),
        Some("/home/ada/dev/demo/.claude/worktrees/gerrit")
    );
    let own = found.iter().find(|t| t.id == "own").unwrap();
    assert_eq!(own.cwd, None);
}

#[test]
fn reads_the_session_id_from_the_filename() {
    let home = home("id");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(&home, project, "9604da0e-c207-4138", "");

    let found = list(&home, project);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "9604da0e-c207-4138");
}

#[test]
fn ignores_files_that_are_not_transcripts() {
    let home = home("other");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(&home, project, "real", "");
    std::fs::write(directory_for(&home, project).join("notes.txt"), "x").unwrap();

    assert_eq!(list(&home, project).len(), 1);
}

#[test]
fn orders_newest_first() {
    let home = home("order");
    let project = Path::new("/home/ada/dev/demo");
    let older = write_transcript(&home, project, "older", "");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    write_transcript(&home, project, "newer", "");

    let found = list(&home, project);
    assert_eq!(found[0].id, "newer", "{found:?}");
    let _ = older;
}

#[test]
fn reports_size_so_a_long_session_reads_as_one() {
    let home = home("size");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(&home, project, "s", "0123456789");
    assert_eq!(list(&home, project)[0].size, 10);
}

#[test]
fn takes_the_title_from_the_first_user_message() {
    let home = home("title");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "s",
        r#"{"type":"user","message":{"content":"rename the token cache module"}}
{"type":"user","message":{"content":"and the tests"}}
"#,
    );

    assert_eq!(
        list(&home, project)[0].title.as_deref(),
        Some("rename the token cache module")
    );
}

// What the picker shows: the user's own name for the session first, then
// the one Claude Code gave it, then an older summary, then the prompt.
#[test]
fn prefers_a_given_name_then_the_ai_title_then_a_summary() {
    let home = home("precedence");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "s",
        r#"{"type":"summary","summary":"the summary"}
{"type":"user","message":{"content":"the prompt"}}
{"type":"ai-title","aiTitle":"first ai title","sessionId":"s"}
{"type":"ai-title","aiTitle":"websocket-auth-lifetime-bug","sessionId":"s"}
"#,
    );
    assert_eq!(
        list(&home, project)[0].title.as_deref(),
        Some("websocket-auth-lifetime-bug")
    );

    write_transcript(
        &home,
        project,
        "named",
        r#"{"type":"user","message":{"content":"the prompt"}}
{"type":"custom-title","customTitle":"my name","sessionId":"named"}
{"type":"ai-title","aiTitle":"an ai title","sessionId":"named"}
"#,
    );
    let named = list(&home, project)
        .into_iter()
        .find(|t| t.id == "named")
        .unwrap();
    assert_eq!(named.title.as_deref(), Some("my name"));

    write_transcript(
        &home,
        project,
        "summarised",
        r#"{"type":"summary","summary":"the summary"}
{"type":"user","message":{"content":"the prompt"}}
"#,
    );
    let summarised = list(&home, project)
        .into_iter()
        .find(|t| t.id == "summarised")
        .unwrap();
    assert_eq!(summarised.title.as_deref(), Some("the summary"));
}

// The name lands near the end of a long file, so the tail is what is read.
#[test]
fn finds_the_latest_name_at_the_end_of_a_long_transcript() {
    let home = home("longtail");
    let project = Path::new("/home/ada/dev/demo");
    let filler = format!(
        "{{\"type\":\"assistant\",\"pad\":\"{}\"}}\n",
        "x".repeat(1000)
    );
    let body = format!(
        "{{\"type\":\"user\",\"message\":{{\"content\":\"the prompt\"}}}}\n{}{{\"type\":\"ai-title\",\"aiTitle\":\"late name\"}}\n",
        filler.repeat(200)
    );
    write_transcript(&home, project, "s", &body);
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("late name"));
}

// Running a slash command first writes a caveat and the command around
// it. The picker shows the command, never the caveat.
#[test]
fn passes_over_a_slash_command_and_what_it_printed() {
    let home = home("caveat");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "s",
        r#"{"type":"user","message":{"content":"<local-command-caveat>Caveat: The messages below were generated by the user while running local commands.</local-command-caveat>"}}
{"type":"user","message":{"content":"<command-name>/clear</command-name>\n<command-message>clear</command-message>\n<command-args></command-args>"}}
{"type":"user","message":{"content":"<local-command-stdout>(no content)</local-command-stdout>"}}
{"type":"user","message":{"content":"Review #715"}}
"#,
    );
    assert_eq!(
        list(&home, project)[0].title.as_deref(),
        Some("Review #715")
    );
}

#[test]
fn a_given_name_is_found_by_the_session_alone() {
    let home = home("given");
    let id = "0b1c2d3e-0000-4000-8000-000000000001";
    assert_eq!(given_name(&home, id), None);
    write_transcript(
        &home,
        Path::new("/home/ada/dev/demo/.claude/worktrees/one"),
        id,
        r#"{"type":"user","message":{"content":"Fix the build"}}
{"type":"custom-title","customTitle":"First name","sessionId":"s"}
{"type":"ai-title","aiTitle":"an ai title","sessionId":"s"}
{"type":"custom-title","customTitle":"Shared ARM64 host","sessionId":"s"}
"#,
    );
    assert_eq!(given_name(&home, id).as_deref(), Some("Shared ARM64 host"));
    assert_eq!(given_name(&home, "../x"), None);
    let unnamed = "0b1c2d3e-0000-4000-8000-000000000002";
    write_transcript(
        &home,
        Path::new("/home/ada/dev/demo"),
        unnamed,
        r#"{"type":"ai-title","aiTitle":"an ai title","sessionId":"s"}
"#,
    );
    assert_eq!(given_name(&home, unnamed), None);
}

#[test]
fn skips_meta_and_sidechain_entries_and_system_reminders() {
    let home = home("meta");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "s",
        r#"{"type":"user","isMeta":true,"message":{"content":"injected context"}}
{"type":"user","isSidechain":true,"message":{"content":"a subagent's prompt"}}
{"type":"user","message":{"content":[{"type":"text","text":"<system-reminder>ignored</system-reminder>"},{"type":"text","text":"Can you review #717?"}]}}
"#,
    );
    assert_eq!(
        list(&home, project)[0].title.as_deref(),
        Some("Can you review #717?")
    );
}

// Content has been both a bare string and a list of typed blocks.
#[test]
fn accepts_content_as_a_list_of_blocks() {
    let home = home("blocks");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "s",
        r#"{"type":"user","message":{"content":[{"type":"text","text":"fix the watcher"}]}}"#,
    );

    assert_eq!(
        list(&home, project)[0].title.as_deref(),
        Some("fix the watcher")
    );
}

// The whole reason this parsing is quarantined: it can break on any release.
#[test]
fn a_format_it_does_not_recognise_is_a_missing_title_not_an_error() {
    let home = home("unknown");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "s",
        r#"{"v":3,"kind":"turn","body":{"who":"human"}}"#,
    );

    let found = list(&home, project);
    assert_eq!(found.len(), 1, "the session is still listed");
    assert_eq!(found[0].title, None);
}

#[test]
fn broken_json_is_skipped_rather_than_fatal() {
    let home = home("broken");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "s",
        "not json at all\n{\"type\":\"user\",\"message\":{\"content\":\"still found\"}}\n",
    );

    assert_eq!(
        list(&home, project)[0].title.as_deref(),
        Some("still found")
    );
}

#[test]
fn an_empty_transcript_has_no_title() {
    let home = home("blank");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(&home, project, "s", "");
    assert_eq!(list(&home, project)[0].title, None);
}

#[test]
fn a_title_is_one_line() {
    let home = home("multiline");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "s",
        r#"{"type":"user","message":{"content":"first line\n\nsecond line"}}"#,
    );

    assert_eq!(
        list(&home, project)[0].title.as_deref(),
        Some("first line second line")
    );
}

#[test]
fn a_long_title_is_cut_rather_than_wrapped() {
    let home = home("long");
    let project = Path::new("/home/ada/dev/demo");
    let long = "word ".repeat(60);
    write_transcript(
        &home,
        project,
        "s",
        &format!(r#"{{"type":"user","message":{{"content":"{long}"}}}}"#),
    );

    let title = list(&home, project)[0].title.clone().unwrap();
    assert!(title.chars().count() <= TITLE_MAX_CHARS + 1, "{title}");
    assert!(title.ends_with('…'));
}

#[test]
fn skips_assistant_messages_when_looking_for_a_title() {
    let home = home("assistant");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(
        &home,
        project,
        "s",
        r#"{"type":"assistant","message":{"content":"I will start by"}}
{"type":"user","message":{"content":"the actual request"}}
"#,
    );

    assert_eq!(
        list(&home, project)[0].title.as_deref(),
        Some("the actual request")
    );
}

/// Sets the modification time to a whole second after the epoch, so the
/// same call twice gives the same time.
fn pin_mtime(path: &Path, seconds: u64) {
    let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

fn user(text: &str) -> String {
    format!(r#"{{"type":"user","cwd":"/home/ada/dev/demo","message":{{"content":"{text}"}}}}"#)
}

/// The kept details of the only transcript in the project's directory.
fn kept(home: &Path, project: &Path) -> Arc<Details> {
    let directory = directory_for(home, project);
    let cache = cache().lock().unwrap();
    Arc::clone(&cache[&directory].values().next().unwrap().details)
}

// A transcript nothing has touched is not opened again.
#[test]
fn an_unchanged_transcript_is_served_from_the_cache() {
    let home = home("cache-hit");
    let project = Path::new("/home/ada/dev/demo");
    let path = write_transcript(&home, project, "s", &user("alpha"));
    pin_mtime(&path, 1_700_000_600);
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("alpha"));
    let first = kept(&home, project);
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("alpha"));
    assert!(Arc::ptr_eq(&first, &kept(&home, project)));
}

// Same size and same modification time, but another file put in its
// place: it is read again.
#[cfg(unix)]
#[test]
fn a_transcript_swapped_for_one_of_the_same_size_and_time_is_read_again() {
    let home = home("cache-swap");
    let project = Path::new("/home/ada/dev/demo");
    let path = write_transcript(&home, project, "s", &user("alpha"));
    pin_mtime(&path, 1_700_000_600);
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("alpha"));

    let other = path.with_extension("tmp");
    std::fs::write(&other, user("omega")).unwrap();
    pin_mtime(&other, 1_700_000_600);
    std::fs::rename(&other, &path).unwrap();
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("omega"));
}

// Rewritten in place with the size and time put back: the change time
// still moved.
#[cfg(unix)]
#[test]
fn a_transcript_rewritten_with_its_time_put_back_is_read_again() {
    let home = home("cache-rewrite");
    let project = Path::new("/home/ada/dev/demo");
    let path = write_transcript(&home, project, "s", &user("alpha"));
    pin_mtime(&path, 1_700_000_600);
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("alpha"));

    std::fs::write(&path, user("omega")).unwrap();
    pin_mtime(&path, 1_700_000_600);
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("omega"));
}

// A linked transcript is the file it points at: a change there shows.
#[cfg(unix)]
#[test]
fn a_linked_transcript_follows_its_target() {
    let home = home("cache-link");
    let project = Path::new("/home/ada/dev/demo");
    let target = home.join("elsewhere.jsonl");
    std::fs::write(&target, user("alpha")).unwrap();
    let directory = directory_for(&home, project);
    std::fs::create_dir_all(&directory).unwrap();
    std::os::unix::fs::symlink(&target, directory.join("s.jsonl")).unwrap();
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("alpha"));

    std::fs::write(&target, user("omega, a little longer")).unwrap();
    let found = list(&home, project);
    assert_eq!(found[0].title.as_deref(), Some("omega, a little longer"));
    assert_eq!(found[0].size, user("omega, a little longer").len() as u64);
}

// The title is read for a transcript that is kept, and for no other.
#[test]
fn a_sibling_projects_transcript_is_not_read_for_its_title() {
    let home = home("lazy-title");
    let demo = Path::new("/home/ada/dev/demo");
    let sibling = Path::new("/home/ada/dev/demo-v2");
    write_transcript(&home, demo, "own", &user("own"));
    write_transcript(
        &home,
        sibling,
        "other",
        r#"{"type":"user","cwd":"/home/ada/dev/demo-v2","message":{"content":"theirs"}}"#,
    );
    let found = list(&home, demo);
    assert_eq!(found.len(), 1);
    let directory = directory_for(&home, sibling);
    let cache = cache().lock().unwrap();
    let theirs = cache[&directory].values().next().unwrap();
    assert!(theirs.details.title.get().is_none());
}

#[test]
fn a_transcript_with_a_new_modification_time_is_read_again() {
    let home = home("cache-mtime");
    let project = Path::new("/home/ada/dev/demo");
    let path = write_transcript(&home, project, "s", &user("alpha"));
    pin_mtime(&path, 1_700_000_600);
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("alpha"));

    std::fs::write(&path, user("omega")).unwrap();
    pin_mtime(&path, 1_700_000_900);
    let found = list(&home, project);
    assert_eq!(found[0].title.as_deref(), Some("omega"));
}

#[test]
fn a_transcript_with_a_new_size_is_read_again() {
    let home = home("cache-size");
    let project = Path::new("/home/ada/dev/demo");
    let path = write_transcript(&home, project, "s", &user("alpha"));
    pin_mtime(&path, 1_700_000_600);
    assert_eq!(list(&home, project)[0].title.as_deref(), Some("alpha"));

    std::fs::write(&path, user("a longer second thought")).unwrap();
    pin_mtime(&path, 1_700_000_600);
    let found = list(&home, project);
    assert_eq!(found[0].title.as_deref(), Some("a longer second thought"));
}

#[test]
fn a_removed_transcript_drops_out_and_out_of_the_cache() {
    let home = home("cache-removed");
    let project = Path::new("/home/ada/dev/demo");
    let keep = write_transcript(&home, project, "keep", &user("kept"));
    let gone = write_transcript(&home, project, "gone", &user("gone"));
    assert_eq!(list(&home, project).len(), 2);
    let directory = directory_for(&home, project);
    assert_eq!(cache().lock().unwrap()[&directory].len(), 2);

    std::fs::remove_file(&gone).unwrap();
    let found = list(&home, project);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "keep");
    assert_eq!(cache().lock().unwrap()[&directory].len(), 1);

    // Written again, it is read afresh rather than remembered.
    std::fs::write(&gone, user("back")).unwrap();
    let found = list(&home, project);
    let back = found.iter().find(|t| t.id == "gone").unwrap();
    assert_eq!(back.title.as_deref(), Some("back"));
    let _ = keep;
}

#[test]
fn a_removed_project_directory_leaves_the_cache() {
    let home = home("cache-directory");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(&home, project, "s", &user("alpha"));
    assert_eq!(list(&home, project).len(), 1);
    let directory = directory_for(&home, project);
    assert!(cache().lock().unwrap().contains_key(&directory));

    std::fs::remove_dir_all(&directory).unwrap();
    assert!(list(&home, project).is_empty());
    assert!(!cache().lock().unwrap().contains_key(&directory));
}

// One read of the projects directory serves every project, each getting
// its own, in the order asked, as if listed alone.
#[test]
fn many_projects_are_listed_together_as_they_are_alone() {
    let home = home("many");
    let demo = Path::new("/home/ada/dev/demo");
    let tree = Path::new("/home/ada/dev/demo/.claude/worktrees/gerrit");
    let longer = Path::new("/home/ada/dev/demo-v2");
    let empty = Path::new("/home/ada/dev/untouched");
    write_transcript(&home, demo, "own", &user("own"));
    write_transcript(
        &home,
        tree,
        "tree",
        r#"{"type":"user","cwd":"/home/ada/dev/demo/.claude/worktrees/gerrit"}"#,
    );
    write_transcript(
        &home,
        longer,
        "other",
        r#"{"type":"user","cwd":"/home/ada/dev/demo-v2"}"#,
    );

    let projects = vec![
        longer.to_path_buf(),
        empty.to_path_buf(),
        demo.to_path_buf(),
    ];
    let together = list_many(&home, &projects);
    assert_eq!(together.len(), 3);
    for (project, found) in projects.iter().zip(&together) {
        let alone = list(&home, project);
        let ids = |list: &[Transcript]| {
            let mut ids: Vec<String> = list.iter().map(|t| t.id.clone()).collect();
            ids.sort();
            ids
        };
        assert_eq!(ids(found), ids(&alone), "{project:?}");
    }
    assert_eq!(together[0].len(), 1);
    assert!(together[1].is_empty());
    assert_eq!(together[2].len(), 2);
}

// Several listings at once, as the window asks for more than one agent
// or account together, each get the whole answer.
#[test]
fn concurrent_listings_each_get_the_whole_answer() {
    let home = home("concurrent");
    let projects: Vec<PathBuf> = (0..6)
        .map(|n| PathBuf::from(format!("/home/ada/dev/p{n}")))
        .collect();
    for project in &projects {
        for t in 0..5 {
            let body = format!(
                r#"{{"type":"user","cwd":"{}","message":{{"content":"t{t}"}}}}"#,
                project.display()
            );
            write_transcript(&home, project, &format!("s{t}"), &body);
        }
    }
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..5 {
                    let found = list_many(&home, &projects);
                    assert_eq!(found.len(), 6);
                    assert!(found.iter().all(|list| list.len() == 5));
                    assert!(found.iter().flatten().all(|t| t.title.is_some()));
                }
            });
        }
    });
}

// The same session id under two accounts is two files, each kept
// against its own directory.
#[test]
fn two_accounts_holding_the_same_id_are_cached_apart() {
    let one = home("same-id-one");
    let two = home("same-id-two");
    let project = Path::new("/home/ada/dev/demo");
    write_transcript(&one, project, "shared", &user("from one"));
    write_transcript(&two, project, "shared", &user("from two"));
    assert_eq!(list(&one, project)[0].title.as_deref(), Some("from one"));
    assert_eq!(list(&two, project)[0].title.as_deref(), Some("from two"));
    assert_eq!(list(&one, project)[0].title.as_deref(), Some("from one"));
}

#[test]
fn many_projects_with_no_projects_directory_have_no_sessions() {
    let home = home("many-empty");
    let projects = vec![PathBuf::from("/a"), PathBuf::from("/b")];
    let found = list_many(&home, &projects);
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(Vec::is_empty));
}

#[cfg(unix)]
#[test]
fn symlinked_projects_find_resolved_and_original_transcripts() {
    let home = home("symlink-project");
    let real = home.join("real");
    let link = home.join("link");
    std::fs::create_dir_all(real.join("nested")).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let real = dunce::canonicalize(real).unwrap();
    let account = home.join("account");
    let vars = HashMap::new();
    let held = crate::rewind::Held::new(None);
    let ctx = RecordsCtx::new(
        crate::adapter::test_registry(),
        &crate::claude_harness::CLAUDE_CODE_HARNESS,
        &home,
        account.to_str(),
        &vars,
        &held,
    );

    for (folder, id) in [
        (&real, "resolved"),
        (&link, "original"),
        (&real.join("nested"), "nested"),
    ] {
        let dir = account.join("projects").join(folder_name(folder));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{id}.jsonl"));
        let body = serde_json::json!({"type":"user", "uuid":"u", "cwd":folder,
            "message":{"content":"hello"}})
        .to_string()
            + "\n";
        std::fs::write(&path, body).unwrap();
        assert_eq!(
            crate::claude_history::find(&account, &link, None, id),
            Some(path)
        );
        assert!(!CLAUDE_CODE_RECORDS
            .history(&ctx, &link, None, id)
            .unwrap()
            .items
            .is_empty());
        assert_eq!(
            CLAUDE_CODE_RECORDS
                .fork_at(&ctx, &link, None, id, None)
                .unwrap(),
            None
        );
        assert_eq!(
            CLAUDE_CODE_RECORDS
                .fork_end(&ctx, &link, None, id)
                .as_deref(),
            Some("u")
        );
        assert!(
            !crate::claude_history::read_session(&account, &link, None, id)
                .unwrap()
                .items
                .is_empty()
        );
    }
    let found = list_many(&account, &[link.clone(), real.clone()]);
    assert_eq!(found[0].len(), 3);
    assert!(found[0]
        .iter()
        .filter(|t| t.id != "nested")
        .all(|t| t.cwd.is_none()));
    assert_eq!(found[1].len(), 2);
    assert_eq!(
        found[0]
            .iter()
            .find(|t| t.id == "nested")
            .unwrap()
            .cwd
            .as_deref(),
        link.join("nested").to_str()
    );
    assert_eq!(
        directory_for(&account, &link),
        account.join("projects").join(folder_name(&real))
    );
}

#[cfg(unix)]
#[test]
fn symlinked_cwd_outside_the_project_finds_a_shortened_transcript() {
    let home = home("symlink-cwd");
    let real = home.join("real").join("deep".repeat(45));
    std::fs::create_dir_all(&real).unwrap();
    let link = home.join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let real = dunce::canonicalize(real).unwrap();
    let account = home.join("account");
    let dir = account.join("projects").join(folder_name(&real));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("session.jsonl");
    std::fs::write(&path, "{}\n").unwrap();
    assert_eq!(
        crate::claude_history::find(&account, &home.join("project"), Some(&link), "session"),
        Some(path)
    );
    assert_eq!(list(&account, &link).len(), 1);
}

#[cfg(unix)]
#[test]
fn review_shortened_paths_are_settled_independently() {
    let home = home("review-long");
    let project = home.join("p".repeat(180));
    let cwd = home.join("c".repeat(180));
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    let account = home.join("account");
    std::fs::create_dir_all(directory_for(&account, &project)).unwrap();
    assert!(crate::claude_history::locate(&account, &project, Some(&cwd), "missing").is_err());
    let link = home.join("l".repeat(180));
    let short = home.join("short");
    std::fs::create_dir_all(&short).unwrap();
    std::os::unix::fs::symlink(&short, &link).unwrap();
    std::fs::create_dir_all(directory_for(&account, &short)).unwrap();
    assert_eq!(
        crate::claude_history::locate(&account, &link, None, "missing").unwrap(),
        None
    );
}

#[test]
fn review_extended_unc_writes_keep_the_drive_spelling() {
    assert_eq!(
        writing_path(
            Path::new(r"Z:\repo"),
            Path::new(r"\\?\UNC\server\share\repo"),
            true
        ),
        folder_name(Path::new(r"Z:\repo"))
    );
}

#[cfg(unix)]
#[test]
fn review_export_and_history_choose_the_newest_copy() {
    use crate::carry::{Carry, CarryCtx};
    let home = home("review-copies");
    let real = home.join("real");
    let link = home.join("link");
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let real = dunce::canonicalize(real).unwrap();
    let id = "00000000-0000-4000-8000-000000000001";
    let account = home.join("account");
    for (folder, time) in [(&real, 100), (&link, 200)] {
        let dir = account.join("projects").join(folder_name(folder));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{id}.jsonl"));
        std::fs::write(&path, "{}\n").unwrap();
        pin_mtime(&path, time);
    }
    let expected = account
        .join("projects")
        .join(folder_name(&link))
        .join(format!("{id}.jsonl"));
    assert_eq!(
        crate::claude_history::find(&account, &link, None, id),
        Some(expected)
    );
    let vars = HashMap::new();
    let ctx = CarryCtx {
        account_dir: &account,
        state_dir: &home,
        vars: &vars,
    };
    let conversation = crate::adapter::ClaudeCode
        .conversation(&ctx, id, &link)
        .unwrap();
    assert_eq!(conversation.data()["folder"], folder_name(&link));
    assert_eq!(list(&account, &link)[0].modified, 200);
}

#[test]
fn second_review_extended_drive_writes_keep_the_given_spelling() {
    for given in [r"C:\repo\aux", &format!(r"C:\repo\{}", "long".repeat(70))] {
        let resolved = format!(r"\\?\{given}");
        assert_eq!(
            writing_path(Path::new(given), Path::new(&resolved), true),
            folder_name(Path::new(given))
        );
    }
}
