use super::*;
use crate::scratch::Scratch;

fn new<'a>(message: &'a str, written: Option<u64>) -> Incoming<'a> {
    Incoming {
        message,
        session: "t-1",
        harness: "claude-code",
        written,
        body: Body {
            text: "Open a PR".into(),
            images: vec![],
            answering: vec![],
            by: By::default(),
        },
    }
}

#[test]
fn the_words_are_kept_only_until_the_agent_has_them() {
    let home = Scratch::new("taken-words");
    let taken = Taken::new(Some(home.to_path_buf()));
    let now = now_millis();
    assert_eq!(taken.take(&new("a", Some(now))), Ok(Found::Ours));
    assert_eq!(taken.take(&new("b", None)), Ok(Found::Ours));
    assert!(taken.row("a").unwrap().unwrap().body.is_some());
    assert!(taken.row("b").unwrap().unwrap().body.is_none());
    taken.handing("a", Some("c-1"), None).unwrap();
    assert!(taken.handing("a", Some("c-1"), None).is_err());
    taken.settle("a", State::Given);
    let row = taken.row("a").unwrap().unwrap();
    assert_eq!((row.state, row.body), (State::Given, None));
    taken.settle("a", State::Passed);
    assert_eq!(taken.row("a").unwrap().unwrap().state, State::Given);
}

#[test]
fn a_message_is_held_against_what_is_kept_until_it_is_too_old_to_come() {
    let home = Scratch::new("taken-old");
    let taken = Taken::new(Some(home.to_path_buf()));
    let kept = KEEP.as_millis() as u64;
    let old = now_millis() - kept - 1_000;
    assert!(taken.take(&new("old", Some(old))).is_err());
    assert_eq!(taken.take(&new("a", None)), Ok(Found::Ours));
    taken.settle("a", State::Given);
    let age = |taken_at: u64| {
        taken
            .with((), false, |conn| {
                conn.execute("UPDATE taken_messages SET taken = ?1", [taken_at as i64])
                    .map(|_| ())
            })
            .unwrap();
        taken.take(&new("other", None)).unwrap();
        taken.row("a").unwrap().is_some()
    };
    assert!(age(now_millis() - kept + 60_000));
    assert!(!age(old));
}

#[test]
fn without_a_home_a_message_is_taken_once_in_this_process() {
    let taken = Taken::new(None);
    assert_eq!(taken.take(&new("a", None)), Ok(Found::Ours));
    assert_eq!(taken.take(&new("a", None)), Ok(Found::Known(State::Held)));
}
