//! Reading the last copy of another machine's session, published as
//! machine a publishes one.

use super::*;
use crate::account_here::{LastCopy, NoCopy};

const CLAUDE: &str = "claude-code";
const SESSION: &str = "11111111-2222-4333-8444-555555555555";

impl Two {
    /// Publishes a conversation of Claude Code's held on machine a, whose
    /// last message has an image, under `handle` or the one it has.
    fn publish_claude(&self, handle: Option<Conversation>) {
        let a_repo = dunce::canonicalize(&self.a_repo).unwrap();
        let folder = a_repo.join("src");
        let home = self._a_home.join("claude");
        let dir = crate::claude_records::directory_for(&home, &folder);
        fs::create_dir_all(&dir).unwrap();
        let line = |uuid: &str, parent: Option<&str>, content: serde_json::Value| {
            json!({
                "type": "user", "uuid": uuid, "parentUuid": parent, "sessionId": SESSION,
                "cwd": folder.to_string_lossy(), "timestamp": "2026-12-23T14:20:00.000Z",
                "message": { "role": "user", "content": content },
            })
            .to_string()
        };
        let text = format!(
            "{}\n{}\n",
            line("a1", None, json!("Show today's tide times")),
            line(
                "a2",
                Some("a1"),
                json!([
                    { "type": "text", "text": "Like this" },
                    { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo=" } },
                ])
            ),
        );
        fs::write(dir.join(format!("{SESSION}.jsonl")), text).unwrap();
        let vars = std::collections::HashMap::new();
        let ctx = CarryCtx {
            account_dir: &home,
            state_dir: &self._a_home,
            vars: &vars,
        };
        let claude = crate::adapter::ClaudeCode;
        let conversation = claude.conversation(&ctx, SESSION, &folder).unwrap();
        let taken = claude.take_out(&ctx, &conversation).unwrap();
        self.publish_as(
            false,
            CLAUDE,
            SESSION,
            &taken,
            &handle.unwrap_or(conversation),
            &Version::new("2.1.0"),
        );
    }

    fn copy(&self, id: &str) -> LastCopy {
        self.here.last_copy(id, TOKEN, Some(&self.repo))
    }

    fn no_copy(&self) -> NoCopy {
        match self.copy("one") {
            LastCopy::None { why, .. } => why,
            here => panic!("{here:?}"),
        }
    }
}

#[test]
fn the_last_copy_reads_as_a_history_and_the_session_stays_where_it_is() {
    let two = Two::new("copy-reads");
    two.publish_claude(None);
    let listed = two.here.inner().elsewhere().remove(0);
    let written = two.server.state().records.clone();
    let LastCopy::Here {
        agent,
        project,
        cwd,
        session,
        config_dir,
        head,
    } = two.copy("one")
    else {
        panic!("no copy");
    };
    let repo = dunce::canonicalize(&two.repo).unwrap();
    assert_eq!(agent, CLAUDE);
    assert_eq!(Path::new(&project), repo);
    // The folder it ran in there is the one of the project here.
    assert_eq!(Path::new(&cwd), repo.join("src"));
    let shown = listed.copy.unwrap();
    assert_eq!((shown.head, shown.at), (head, T0 + 200));

    let config = PathBuf::from(&config_dir);
    let core = crate::api::Core::at_home_with_registry(
        Arc::new(Recorder::default()),
        Some(two._a_home.join("reader")),
        crate::adapter::Registry::default(),
    );
    let history = core
        .integrated_history_apart(
            &agent,
            Path::new(&project),
            Some(Path::new(&cwd)),
            &session,
            Some(&config_dir),
        )
        .unwrap()
        .unwrap();
    let read = serde_json::to_value(&history).unwrap();
    let said: Vec<_> = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["event"]["type"] == "message")
        .collect();
    assert_eq!(said[0]["event"]["text"], "Show today's tide times");
    // Its images stay behind until each is asked for.
    let image = &said[1]["event"]["images"][0];
    assert_eq!(image["data"], "");
    let images = core
        .history_images(
            &agent,
            Path::new(&project),
            Some(Path::new(&cwd)),
            &session,
            Some(&config_dir),
            &[image["ref"].as_str().unwrap().to_string()],
        )
        .unwrap();
    assert_eq!(images[0].as_ref().unwrap().data, "iVBORw0KGgo=");

    // Reading wrote nothing to the account and nothing beside the copy.
    assert_eq!(two.server.state().records, written);
    assert_eq!(two.home_there(), Some(id(3)));
    assert!(two.here.inner().continue_waiting().is_empty());
    assert!(!two._home._home.join(".claude").exists());

    two.here.last_copy_done("another");
    assert!(config.exists());
    two.here.last_copy_done("one");
    assert!(!config.parent().unwrap().exists());
}

#[test]
fn a_copy_let_go_of_leaves_no_folder_and_the_oldest_of_many_goes() {
    let two = Two::new("copy-many");
    two.publish_claude(None);
    let folder = |copy: LastCopy| match copy {
        LastCopy::Here { config_dir, .. } => PathBuf::from(config_dir),
        none => panic!("{none:?}"),
    };
    let all: Vec<_> = (0..5).map(|n| folder(two.copy(&n.to_string()))).collect();
    assert!(!all[0].exists());
    assert!(all[1..].iter().all(|at| at.exists()));
    // Reading one again under its id takes its place.
    let again = folder(two.copy("4"));
    assert!(again.exists() && !all[4].exists());
    // Signing out keeps none of them.
    two.here.inner().slot().copies.clear();
    assert!(all.iter().chain([&again]).all(|at| !at.exists()));
}

#[test]
fn a_copy_that_is_missing_removed_damaged_or_too_new_says_which() {
    let two = Two::new("copy-none");
    two.publish_claude(Some(Conversation::new(2, json!({ "id": SESSION }))));
    assert_eq!(two.no_copy(), NoCopy::Newer);

    let two = Two::new("copy-damaged");
    two.publish_claude(None);
    let stream = two
        .engine()
        .carrying(TOKEN)
        .unwrap()
        .unwrap()
        .stream
        .unwrap();
    {
        let mut state = two.server.state();
        for (key, object) in state.objects.iter_mut() {
            if key.0 == stream.id {
                let last = object.len() - 1;
                object[last] ^= 1;
            }
        }
    }
    assert_eq!(two.no_copy(), NoCopy::Damaged);
    two.server
        .state()
        .transcripts
        .get_mut(&stream.id)
        .unwrap()
        .removed_at = Some(1);
    assert_eq!(two.no_copy(), NoCopy::Removed);
    // None of them is held once it is refused.
    assert!(two.here.inner().slot().copies.is_empty());
}

#[test]
fn a_session_with_no_conversation_in_the_account_has_no_copy() {
    let two = Two::new("copy-not-synced");
    two.a
        .sessions_here(
            &[SessionHere {
                token: TOKEN.into(),
                project: two.project.clone(),
                title: None,
                harness: CLAUDE.into(),
                conversation: None,
                harness_account: None,
                started: Some(T0),
                last_turn: Some(T0),
                running: false,
                work: None,
                starter: None,
                detached: None,
            }],
            &[],
            &[],
            T0 + 100,
        )
        .unwrap();
    two.a.flush(T0 + 5_000, true).unwrap();
    two.engine().pull(T0 + 6_000).unwrap();
    assert_eq!(two.here.inner().elsewhere()[0].copy, None);
    assert_eq!(two.no_copy(), NoCopy::NotSynced);
}
