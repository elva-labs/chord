use super::*;
use crate::caller::{acting, By};
use crate::integrated::{Event, History, MessageState, Prepared};
use crate::records::{Records, RecordsCtx};
use crate::scratch::Scratch;
use crate::taken::Point;
use std::borrow::Cow;
use std::time::{Duration, Instant};

const M1: &str = "00000000-0000-4000-8000-000000000001";
const M2: &str = "00000000-0000-4000-8000-000000000002";
const M3: &str = "00000000-0000-4000-8000-000000000003";
const MINUTE: u64 = 60_000;

/// A harness whose agent writes each line it is given to `given` in the
/// project's folder, and says it took a message where `takes` is there. Where
/// `busy` is there too the message begins a turn that lasts, with nothing
/// read, until that is gone. Where `queues` is there as it starts, it queues
/// what it is sent meanwhile and gives it back when asked. It says what is in
/// `asks` as it starts, and what is in `next` once a permission is answered.
/// Its history is what the test wrote to
/// `history.json` there, or to one named after the conversation: `[id, text,
/// at]` each, null where it is cut, and unreadable where the file is absent.
struct Keeper;

static KEEPER: adapter::Description = adapter::Description {
    id: Cow::Borrowed("keeper"),
    product: Cow::Borrowed("Keeper"),
    caps: adapter::Caps {
        integrated: true,
        mints_own_id: true,
        commands: true,
        ..adapter::Caps::NONE
    },
    ..super::super::tests::FIXED_HARNESS
};

impl crate::integrated::Protocol for Keeper {
    fn name(&self) -> &'static str {
        "keeper"
    }
    fn command(&self, launch: &crate::integrated::Launch) -> Result<Prepared, String> {
        let mut command = std::process::Command::new("sh");
        command.current_dir(launch.project).args([
            "-c",
            r#"echo "ready c-1"
            [ -f asks ] && cat asks
            while read -r line; do
                printf '%s\n' "$line" >> given
                set -- $line
                if [ "$1" = send ] && [ -f busy ]; then
                    echo "start $2"
                    while [ -f busy ]; do sleep 0.02; done
                    echo end
                elif [ "$1" = send ] && [ -f takes ]; then echo "took $2"
                elif [ "$1" = answer ] && [ -f next ]; then cat next; rm next; fi
            done"#,
        ]);
        Ok(Prepared {
            command,
            files: vec![],
        })
    }
    fn driver(&self, launch: &crate::integrated::Launch) -> Box<dyn crate::integrated::Driver> {
        if launch.project.join("queues").exists() {
            return crate::integrated::tests::queueing_driver();
        }
        crate::integrated::tests::fake_driver()
    }
    fn trusted(&self, _: &Path, _: Option<&Path>, _: &HashMap<String, String>, _: &Path) -> bool {
        true
    }
    fn trust(
        &self,
        _: &Path,
        _: Option<&Path>,
        _: &HashMap<String, String>,
        _: &Path,
    ) -> Result<(), String> {
        Ok(())
    }
}

impl Records for Keeper {
    fn list_many(&self, _: &RecordsCtx, projects: &[PathBuf]) -> Vec<Vec<transcripts::Transcript>> {
        projects.iter().map(|_| vec![]).collect()
    }
    fn title(&self, _: &RecordsCtx, _: &str) -> Option<String> {
        None
    }
    fn history(
        &self,
        _: &RecordsCtx,
        project: &Path,
        _: Option<&Path>,
        session: &str,
    ) -> Result<History, String> {
        let own = project.join(format!("history-{session}.json"));
        let file = if own.exists() {
            own
        } else {
            project.join("history.json")
        };
        let read = std::fs::read(file).map_err(|e| e.to_string())?;
        let said: Option<Vec<(String, String, u64)>> = serde_json::from_slice(&read).unwrap();
        let cut = said.is_none();
        let items = said.unwrap_or_default().into_iter().map(|(id, text, at)| {
            let event = if id == "end" {
                Event::TurnEnded {
                    outcome: crate::integrated::Outcome::Done,
                    error: None,
                    total_cost_usd: None,
                    duration_ms: None,
                    usage: None,
                    activity: None,
                }
            } else {
                let mut event = Event::message(&id, MessageState::Sent, None);
                if let Event::Message { text: words, .. } = &mut event {
                    *words = Some(text);
                }
                event
            };
            crate::integrated::Said {
                at,
                model: None,
                event,
            }
        });
        Ok(History {
            items: items.collect(),
            cut,
        })
    }
    fn leaf(&self, _: &RecordsCtx, _: &Path, _: Option<&Path>, _: &str) -> Option<String> {
        Some("last".into())
    }

    /// M2 follows M1. A message named `turn` asks for a live revert.
    /// Other messages start a new conversation.
    fn back(
        &self,
        _: &RecordsCtx,
        _: &Path,
        _: Option<&Path>,
        _: &str,
        message: &str,
        _: bool,
        _: bool,
    ) -> Result<crate::records::GoingBack, String> {
        use crate::integrated::Back;
        Ok(crate::records::GoingBack {
            back: match message {
                M2 => Back::Entry(Some(M1.into())),
                "turn" => Back::Turn(message.into()),
                _ => Back::Entry(None),
            },
            held: None,
        })
    }
    fn going_on(
        &self,
        _: &RecordsCtx,
        _: &Path,
        _: Option<&Path>,
        session: &str,
        _: &crate::records::TakeUp,
    ) -> crate::going_on::GoingOn {
        if session == "cold-b" {
            return crate::going_on::GoingOn {
                goes_on: true,
                briefing: Some(crate::going_on::briefing(None, None, &[], None)),
                ..crate::going_on::whole()
            };
        }
        crate::going_on::whole()
    }
}

impl adapter::Harness for Keeper {
    fn describe(&self) -> &adapter::Description {
        &KEEPER
    }
    fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
        None
    }
    fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
        Err("not started here".into())
    }
    fn resume(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
        Err("not started here".into())
    }
    fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
        Some(self)
    }
    fn records(&self) -> Option<&dyn Records> {
        Some(self)
    }
}

struct Place {
    home: Scratch,
    project: PathBuf,
}

impl Place {
    fn new(name: &str) -> Self {
        let home = Scratch::new(name);
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("takes"), "").unwrap();
        Self { home, project }
    }

    /// The machine's core as its process starts.
    fn core(&self) -> Core {
        self.core_on("c-1")
    }

    /// The core with the session on the conversation `conversation`.
    fn core_on(&self, conversation: &str) -> Core {
        self.core_telling(Default::default(), conversation)
    }

    /// The same, with what it tells kept in `sink`.
    fn core_telling(
        &self,
        sink: Arc<crate::events::testing::Recorder>,
        conversation: &str,
    ) -> Core {
        let mut registry = adapter::Registry::default();
        registry.register(Arc::new(Keeper)).unwrap();
        let core = Core::at_home_with_registry(sink, Some(self.home.to_path_buf()), registry);
        core.session_store()
            .unwrap()
            .hand_over(crate::session_store::SessionData::default())
            .unwrap();
        core.sessions_held_here(vec![serde_json::from_value(serde_json::json!({
            "token": "t-1", "project": self.project, "title": "Fix the relay",
            "harness": "keeper", "conversation": conversation,
            "harnessAccount": null, "started": null, "lastTurn": null,
            "running": false, "cwd": null, "run": null
        }))
        .unwrap()]);
        core
    }

    /// What the harness's history holds: messages by id, words and time.
    fn history(&self, said: &[(&str, &str, u64)]) {
        std::fs::write(
            self.project.join("history.json"),
            serde_json::to_vec(said).unwrap(),
        )
        .unwrap();
    }

    fn cut_history(&self) {
        std::fs::write(self.project.join("history.json"), "null").unwrap();
    }

    /// The lines the agent was given, once it had `count` or a while went.
    fn given(&self, count: usize) -> Vec<String> {
        let read = || -> Vec<String> {
            std::fs::read_to_string(self.project.join("given"))
                .unwrap_or_default()
                .lines()
                .filter(|line| line.starts_with("send ") || line.starts_with("From Chord"))
                .map(str::to_string)
                .collect()
        };
        until(|| read().len() >= count);
        // Long enough for one too many to come.
        std::thread::sleep(Duration::from_millis(150));
        read()
    }

    fn forget_given(&self) {
        std::fs::remove_file(self.project.join("given")).ok();
    }

    /// Has the next message begin a turn that lasts until [`Place::rests`].
    fn keeps_busy(&self) {
        std::fs::write(self.project.join("busy"), "").unwrap();
    }

    fn rests(&self) {
        std::fs::remove_file(self.project.join("busy")).ok();
    }
}

/// Whether the agent of the run `id` is in a turn.
fn works(core: &Core, id: &str) -> bool {
    crate::integrated::snapshot(&core.integrated, id).is_ok_and(|now| now.turn)
}

fn until(done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

fn start(core: &Core) -> String {
    let id = core.sessions_held_resume("t-1").unwrap().id;
    assert!(until(|| {
        crate::integrated::snapshot(&core.integrated, &id).is_ok_and(|now| now.ready.is_some())
    }));
    id
}

/// Ends the agent and waits until its process is gone.
fn stop(core: &Core, id: &str) {
    let agent = core.integrated.agent_pid(id).unwrap();
    crate::integrated::stop(&core.integrated, id).unwrap();
    assert!(until(|| {
        crate::integrated::snapshot(&core.integrated, id).is_err()
            && crate::processes::named(agent).is_none()
    }));
}

fn taken(core: &Core) -> &Taken {
    core.integrated.taken.as_ref().unwrap()
}

fn phone() -> Option<By> {
    Some(By {
        client: "p-1".into(),
        label: "phone".into(),
    })
}

fn sends(core: &Core, id: &str, message: &str, written: Option<u64>) -> Result<(), String> {
    acting(phone(), || {
        core.integrated_take_in(
            id,
            message,
            "Open a PR",
            &[],
            &[],
            None,
            written,
            None,
            None,
            None,
        )
    })
}

fn state(core: &Core, message: &str) -> Option<State> {
    core.integrated_taken("t-1", &[message.to_string()])
        .unwrap()
        .states
        .get(message)
        .copied()
}

/// A process that ended at `point` as the phone's message came in.
fn ended_at(place: &Place, point: Point, written: Option<u64>) {
    ended_saying(place, point, "Open a PR", written);
}

fn ended_saying(place: &Place, point: Point, text: &str, written: Option<u64>) {
    let core = place.core();
    let id = start(&core);
    taken(&core).dies_at(point);
    let _ = acting(phone(), || {
        core.integrated_take_in(&id, M1, text, &[], &[], None, written, None, None, None)
    });
    assert!(until(|| taken(&core).dead()), "{point:?} is never reached");
    stop(&core, &id);
    drop(core);
    let gave = matches!(point, Point::BeforeGiven | Point::AfterGiven);
    assert_eq!(place.given(0).len(), usize::from(gave), "{point:?}");
    place.forget_given();
}

fn now() -> u64 {
    crate::integrated::now_millis()
}

#[test]
fn a_message_held_as_the_process_ended_is_handed_over_once_by_the_next_run() {
    for point in [Point::AfterHeld, Point::BeforeHanding] {
        let place = Place::new("taken-held");
        place.history(&[]);
        ended_at(&place, point, Some(now()));
        let core = place.core();
        assert_eq!(state(&core, M1), Some(State::Held), "{point:?}");
        let id = start(&core);
        assert_eq!(place.given(1).len(), 1, "{point:?}");
        assert_eq!(sends(&core, &id, M1, Some(now())), Err(ALREADY.into()));
        assert_eq!(place.given(1).len(), 1, "{point:?}");
        assert!(until(|| state(&core, M1) == Some(State::Given)));
        stop(&core, &id);
    }
}

#[test]
fn a_message_on_its_way_the_history_lacks_is_handed_over_again_once() {
    let place = Place::new("taken-lacks");
    place.history(&[(M2, "Something else", now())]);
    ended_at(&place, Point::AfterHanding, Some(now()));
    let core = place.core();
    let id = start(&core);
    assert_eq!(place.given(1).len(), 1);
    assert_eq!(sends(&core, &id, M1, Some(now())), Err(ALREADY.into()));
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[test]
fn a_message_on_its_way_the_history_has_is_never_handed_over_again() {
    for point in [Point::AfterHanding, Point::BeforeGiven, Point::AfterGiven] {
        let place = Place::new("taken-has");
        ended_at(&place, point, Some(now()));
        place.history(&[(M1, "Open a PR", now())]);
        let core = place.core();
        let id = start(&core);
        assert_eq!(state(&core, M1), Some(State::Given), "{point:?}");
        assert_eq!(sends(&core, &id, M1, Some(now())), Err(ALREADY.into()));
        assert_eq!(place.given(0), Vec::<String>::new(), "{point:?}");
        stop(&core, &id);
    }
}

#[test]
fn a_message_the_history_cannot_tell_of_is_unknown_and_its_sender_told() {
    let unreadable = |_: &Place| {};
    let cut = |place: &Place| place.cut_history();
    let other_id = |place: &Place| place.history(&[("item-7", "Open a PR", now())]);
    let ways: [&dyn Fn(&Place); 3] = [&unreadable, &cut, &other_id];
    for way in ways {
        let place = Place::new("taken-unknown");
        ended_at(&place, Point::AfterHanding, Some(now()));
        way(&place);
        let core = place.core();
        let id = start(&core);
        let told = crate::integrated::snapshot(&core.integrated, &id)
            .unwrap()
            .messages;
        assert!(
            told.iter().any(|event| matches!(event, Event::Message {
                message, state: MessageState::Dropped, error: Some(error), text: Some(text), ..
            } if message == M1 && error == UNKNOWN && text == "Open a PR")),
            "{told:?}"
        );
        assert_eq!(state(&core, M1), Some(State::Unknown));
        assert_eq!(sends(&core, &id, M1, Some(now())), Err(UNKNOWN.into()));
        assert_eq!(place.given(0), Vec::<String>::new());
        // The owner's own choice to send it again goes under a new id.
        sends(&core, &id, M2, Some(now())).unwrap();
        assert_eq!(place.given(1).len(), 1);
        stop(&core, &id);
    }
}

#[test]
fn a_message_whose_agent_still_ends_waits_until_it_did() {
    let place = Place::new("taken-ending");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    place.history(&[]);
    let before = place.core();
    let old = start(&before);
    sends(&before, &old, M1, Some(now())).unwrap();
    assert_eq!(place.given(1).len(), 1);
    let core = place.core();
    let id = start(&core);
    assert_eq!(state(&core, M1), Some(State::Handing));
    assert_eq!(sends(&core, &id, M1, Some(now())), Err(ALREADY.into()));
    assert_eq!(place.given(1).len(), 1);
    taken(&before).dies_at(Point::AfterHeld);
    let _ = taken(&before).take(&Incoming {
        message: M3,
        session: "t-other",
        harness: "keeper",
        written: None,
        again: false,
        signed: None,
        device: None,
        after: None,
        body: Body {
            user_request: None,
            text: String::new(),
            images: vec![],
            answering: vec![],
            by: By::default(),
        },
    });
    stop(&before, &old);
    place.forget_given();
    // The phone's next question finds that the agent never read it.
    assert!(until(
        || state(&core, M1) != Some(State::Handing) || !place.given(0).is_empty()
    ));
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[test]
fn a_message_from_a_phone_that_says_no_time_waits_for_the_phone_itself() {
    let place = Place::new("taken-older-phone");
    place.history(&[]);
    ended_at(&place, Point::AfterHanding, None);
    let core = place.core();
    let id = start(&core);
    assert_eq!(place.given(0), Vec::<String>::new());
    sends(&core, &id, M1, None).unwrap();
    assert_eq!(sends(&core, &id, M1, None), Err(ALREADY.into()));
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[test]
fn a_message_taken_before_a_restart_is_not_taken_after_it() {
    let place = Place::new("taken-restart");
    place.history(&[]);
    let core = place.core();
    let id = start(&core);
    sends(&core, &id, M1, Some(now())).unwrap();
    assert!(until(|| state(&core, M1) == Some(State::Given)));
    stop(&core, &id);
    drop(core);
    let core = place.core();
    let id = start(&core);
    assert_eq!(sends(&core, &id, M1, Some(now())), Err(ALREADY.into()));
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[test]
fn a_message_that_comes_many_times_at_once_is_taken_once() {
    let place = Place::new("taken-at-once");
    let core = place.core();
    let id = start(&core);
    let written = now();
    let took = std::thread::scope(|scope| {
        let ways: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| sends(&core, &id, M1, Some(written)).is_ok()))
            .collect();
        ways.into_iter()
            .map(|way| way.join().unwrap())
            .filter(|ok| *ok)
            .count()
    });
    assert_eq!(took, 1);
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[test]
fn a_refused_message_may_come_again_and_one_the_session_let_go_may_not() {
    let place = Place::new("taken-refused");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    let core = place.core();
    let id = start(&core);
    let bad = || {
        acting(phone(), || {
            core.integrated_take_in(
                &id,
                M1,
                "bad",
                &[],
                &[],
                None,
                Some(now()),
                None,
                None,
                None,
            )
        })
    };
    assert!(bad().unwrap_err().contains("not a message"));
    assert_eq!(state(&core, M1), None);
    sends(&core, &id, M1, Some(now())).unwrap();
    stop(&core, &id);
    assert_eq!(state(&core, M1), Some(State::Passed));
    let id = start(&core);
    assert_eq!(sends(&core, &id, M1, Some(now())), Err(LET_GO.into()));
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[test]
fn a_message_left_waiting_can_be_taken_back_before_the_next_run() {
    let place = Place::new("taken-back");
    place.history(&[]);
    ended_at(&place, Point::AfterHeld, Some(now()));
    let core = place.core();
    core.integrated_withdraw("no-run", M1).unwrap();
    assert_eq!(state(&core, M1), Some(State::Passed));
    let id = start(&core);
    assert_eq!(place.given(0), Vec::<String>::new());
    stop(&core, &id);
}

#[test]
fn messages_left_go_in_the_order_written_and_say_they_are_late() {
    let place = Place::new("taken-order");
    let written = now() - 20 * MINUTE;
    place.history(&[
        ("m-new", "Newer", written + MINUTE),
        ("end", "", written + 2 * MINUTE),
    ]);
    let core = place.core();
    for (message, at) in [(M2, written + 5 * MINUTE), (M1, written)] {
        let took = taken(&core).take(&Incoming {
            message,
            session: "t-1",
            harness: "keeper",
            written: Some(at),
            again: false,
            signed: None,
            device: None,
            after: None,
            body: Body {
                user_request: None,
                text: message.into(),
                images: vec![],
                answering: vec![],
                by: phone().unwrap(),
            },
        });
        assert_eq!(took, Ok(Found::Ours));
    }
    drop(core);
    let core = place.core();
    let id = start(&core);
    let given = place.given(2);
    assert!(given[0].starts_with(&format!("send {M1} From Chord, not the user: the user wrote the message below on their phone at ")), "{given:?}");
    assert!(given[0].contains("20 minutes before it reached you. Since then 1 turn has ended here, and you have already been given 1 message the user wrote later. "), "{given:?}");
    assert!(
        given[1].starts_with(&format!("send {M2} From Chord, not the user")),
        "{given:?}"
    );
    let told = crate::integrated::snapshot(&core.integrated, &id)
        .unwrap()
        .messages;
    for event in &told {
        if let Event::Message {
            text: Some(text),
            message,
            ..
        } = event
        {
            assert_eq!(text, message, "the words are the user's alone");
        }
    }
    stop(&core, &id);
}

#[test]
fn the_history_says_when_a_phone_wrote_a_message() {
    let place = Place::new("taken-history");
    let core = place.core();
    let id = start(&core);
    let written = now() - 9 * MINUTE;
    sends(&core, &id, M1, Some(written)).unwrap();
    place.history(&[(M1, "Open a PR", now()), (M2, "Typed here", now())]);
    let history = core
        .integrated_history("keeper", &place.project, None, "c-1", None)
        .unwrap()
        .unwrap();
    let times: Vec<Option<u64>> = history
        .items
        .iter()
        .map(|said| match &said.event {
            Event::Message { written, .. } => *written,
            _ => None,
        })
        .collect();
    assert_eq!(times, [Some(written), None]);
    stop(&core, &id);
}

#[test]
fn the_machine_s_own_window_sends_as_before() {
    let place = Place::new("taken-window");
    let core = place.core();
    let id = start(&core);
    core.integrated_take_in(&id, M1, "Go on", &[], &[], None, None, None, None, None)
        .unwrap();
    assert_eq!(taken(&core).row(M1), Ok(None));
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

/// Chord's own end is no answer to the phone: what its agent had not taken
/// waits for the next run, or is held against the history.
#[test]
fn a_message_not_taken_as_chord_quits_goes_with_the_next_run() {
    let place = Place::new("taken-quit");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    place.history(&[]);
    let core = place.core();
    let id = start(&core);
    acting(phone(), || {
        core.integrated_take_in(
            &id,
            M1,
            "context: status?",
            &[],
            &[],
            None,
            Some(now()),
            None,
            None,
            Some("status?"),
        )
    })
    .unwrap();
    assert_eq!(place.given(1).len(), 1);
    crate::integrated::stop_all(&core.integrated);
    assert!(until(
        || crate::integrated::snapshot(&core.integrated, &id).is_err()
    ));
    drop(core);
    place.forget_given();
    let core = place.core();
    let id = start(&core);
    assert_eq!(place.given(1).len(), 1);
    assert_eq!(state(&core, M1), Some(State::Handing));
    let body = taken(&core).row(M1).unwrap().unwrap().body.unwrap();
    assert_eq!(body.user_request.as_deref(), Some("status?"));
    assert_eq!(body.text, "context: status?");
    stop(&core, &id);
}

/// A message its agent never confirmed, given up on by the session.
fn given_up(place: &Place, written: Option<u64>) -> (Core, String) {
    std::fs::remove_file(place.project.join("takes")).ok();
    place.history(&[]);
    let core = place.core();
    let id = start(&core);
    sends(&core, &id, M1, written).unwrap();
    assert_eq!(place.given(1).len(), 1);
    core.integrated.gives_up(&id, M1);
    (core, id)
}

#[test]
fn a_message_never_confirmed_is_unknown_and_goes_to_no_later_run() {
    let place = Place::new("taken-unconfirmed");
    let (core, id) = given_up(&place, Some(now()));
    assert_eq!(state(&core, M1), Some(State::Unknown));
    let row = taken(&core).row(M1).unwrap().unwrap();
    assert_eq!(row.body, None);
    // The session alone starts again, then the whole process.
    stop(&core, &id);
    let id = start(&core);
    assert_eq!(state(&core, M1), Some(State::Unknown));
    stop(&core, &id);
    drop(core);
    let core = place.core();
    let id = start(&core);
    assert_eq!(place.given(1).len(), 1);
    assert_eq!(state(&core, M1), Some(State::Unknown));
    stop(&core, &id);
}

#[test]
fn a_message_given_up_on_is_given_once_the_agent_says_so_late() {
    for says in ["took", "start"] {
        let place = Place::new("taken-late-receipt");
        let (core, id) = given_up(&place, Some(now()));
        core.integrated.hears(&id, &format!("{says} {M1}"));
        assert_eq!(state(&core, M1), Some(State::Given), "{says}");
        stop(&core, &id);
        assert_eq!(state(&core, M1), Some(State::Given), "{says}");
    }
}

#[test]
fn an_old_agent_that_ends_later_has_its_message_handed_over_with_nobody_asking() {
    let place = Place::new("taken-watched");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    place.history(&[]);
    let before = place.core();
    let old = start(&before);
    sends(&before, &old, M1, Some(now())).unwrap();
    assert_eq!(place.given(1).len(), 1);
    let core = Arc::new(place.core());
    core.knows_itself();
    let id = start(&core);
    core.hand_over_left(&id);
    core.hand_over_left(&id);
    assert_eq!(core.old_agents.watching(), 1);
    assert_eq!(place.given(1).len(), 1);
    // The old process says nothing of its end, as one that was killed.
    taken(&before).dies_at(Point::AfterHeld);
    taken(&before).reaches(Point::AfterHeld);
    place.forget_given();
    stop(&before, &old);
    assert_eq!(place.given(1).len(), 1);
    assert!(until(|| core.old_agents.watching() == 0));
    stop(&core, &id);
}

#[test]
fn a_message_an_old_agent_that_hangs_was_handed_is_unknown_after_hours() {
    let place = Place::new("taken-hangs");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    place.history(&[]);
    let before = place.core();
    let old = start(&before);
    sends(&before, &old, M1, Some(now())).unwrap();
    assert_eq!(place.given(1).len(), 1);
    let core = Arc::new(place.core());
    core.knows_itself();
    let id = start(&core);
    taken(&core).handed_earlier(M1, HANGS / 2);
    assert_eq!(state(&core, M1), Some(State::Handing));
    assert_eq!(core.old_agents.watching(), 1);
    taken(&core).handed_earlier(M1, HANGS);
    // Nobody asks: the look in the background tells the conversation.
    let told = || {
        let now = crate::integrated::snapshot(&core.integrated, &id).unwrap();
        now.messages.iter().any(|event| {
            matches!(event, Event::Message {
                message, state: MessageState::Dropped, error: Some(error), ..
            } if message == M1 && error == UNKNOWN)
        })
    };
    assert!(until(told));
    assert!(until(|| core.old_agents.watching() == 0));
    assert_eq!(state(&core, M1), Some(State::Unknown));
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
    stop(&before, &old);
}

#[test]
fn a_message_on_its_way_always_says_since_when_and_is_not_overdue_before() {
    let place = Place::new("taken-handed");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    place.history(&[]);
    let before = place.core();
    let old = start(&before);
    let since = now();
    sends(&before, &old, M1, Some(since)).unwrap();
    assert_eq!(place.given(1).len(), 1);
    let mut row = taken(&before).row(M1).unwrap().unwrap();
    assert_eq!(row.state, State::Handing);
    assert!(row.handed.is_some_and(|handed| handed >= since));
    assert!(!overdue(&row));
    row.handed = None;
    assert!(!overdue(&row));
    stop(&before, &old);
}

#[test]
fn watching_an_old_agent_ends_with_the_app() {
    let place = Place::new("taken-watch-ends");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    place.history(&[]);
    let before = place.core();
    let old = start(&before);
    sends(&before, &old, M1, Some(now())).unwrap();
    let core = Arc::new(place.core());
    core.knows_itself();
    let id = start(&core);
    let watch = Arc::downgrade(&core.old_agents);
    stop(&core, &id);
    drop(core);
    assert!(until(|| watch.upgrade().is_none()));
    stop(&before, &old);
}

#[test]
fn an_older_phone_may_send_again_what_the_agent_is_not_known_to_have() {
    let place = Place::new("taken-older-again");
    let (core, id) = given_up(&place, None);
    stop(&core, &id);
    assert_eq!(state(&core, M1), Some(State::Unknown));
    let id = start(&core);
    sends(&core, &id, M1, None).unwrap();
    assert_eq!(sends(&core, &id, M1, None), Err(ALREADY.into()));
    assert_eq!(place.given(2).len(), 2);
    stop(&core, &id);
    assert_eq!(state(&core, M1), Some(State::Passed));
    std::fs::write(place.project.join("takes"), "").unwrap();
    let id = start(&core);
    assert_eq!(sends(&core, &id, M1, Some(now())), Err(LET_GO.into()));
    sends(&core, &id, M1, None).unwrap();
    assert!(until(|| state(&core, M1) == Some(State::Given)));
    stop(&core, &id);
    // Never one the agent has.
    let id = start(&core);
    assert_eq!(sends(&core, &id, M1, None), Err(ALREADY.into()));
    assert_eq!(place.given(3).len(), 3);
    stop(&core, &id);
}

#[test]
fn an_older_phone_s_message_the_history_has_is_not_taken_again() {
    let place = Place::new("taken-older-has");
    let (core, id) = given_up(&place, None);
    stop(&core, &id);
    place.history(&[(M1, "Open a PR", now())]);
    let id = start(&core);
    assert_eq!(sends(&core, &id, M1, None), Err(ALREADY.into()));
    assert_eq!(state(&core, M1), Some(State::Given));
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[test]
fn an_older_phone_s_message_the_same_run_had_was_sent_already() {
    let place = Place::new("taken-older-same-run");
    let (core, id) = given_up(&place, None);
    assert_eq!(state(&core, M1), Some(State::Unknown));
    assert_eq!(sends(&core, &id, M1, None), Err(ALREADY.into()));
    // One that says when it was written understands the longer answer.
    assert_eq!(sends(&core, &id, M1, Some(now())), Err(UNKNOWN.into()));
    sends(&core, &id, M2, None).unwrap();
    taken(&core).settle(M2, State::Passed);
    assert_eq!(sends(&core, &id, M2, None), Err(ALREADY.into()));
    assert_eq!(sends(&core, &id, M2, Some(now())), Err(LET_GO.into()));
    assert_eq!(place.given(2).len(), 2);
    stop(&core, &id);
}

/// The phone knows this answer by its exact words.
#[test]
fn the_answer_about_an_unknown_message_does_not_say_that_chord_stopped() {
    assert_eq!(
        UNKNOWN,
        "Chord can't tell whether the agent read the message"
    );
}

/// A message whose old agent ended with nobody to see it, and the session
/// here, which has yet to be handed it.
fn left_unseen(place: &Place, sink: Arc<crate::events::testing::Recorder>) -> (Core, String) {
    std::fs::remove_file(place.project.join("takes")).unwrap();
    place.history(&[]);
    let before = place.core();
    let old = start(&before);
    sends(&before, &old, M1, Some(now())).unwrap();
    assert_eq!(place.given(1).len(), 1);
    let core = place.core_telling(sink, "c-1");
    let id = start(&core);
    // The old process says nothing of its end, as one that was killed.
    taken(&before).dies_at(Point::AfterHeld);
    taken(&before).reaches(Point::AfterHeld);
    stop(&before, &old);
    place.forget_given();
    (core, id)
}

#[test]
fn a_session_that_went_back_is_handed_what_was_left_meanwhile() {
    let place = Place::new("taken-went-back");
    let sink = Arc::new(crate::events::testing::Recorder::default());
    let (core, id) = left_unseen(&place, Arc::clone(&sink));
    let went = core.integrated_rewind(&id, "m-1", true, None).unwrap();
    let id = went.id.unwrap();
    assert_eq!(place.given(1).len(), 1);
    // A window cuts all it has after the point as it hears of going back.
    let told = || {
        let events = sink.events.lock().unwrap();
        let at = |what: &dyn Fn(&str) -> bool| {
            events
                .iter()
                .position(|(_, event)| what(&event.to_string()))
        };
        let back = at(&|event| event.contains("\"rewound\""));
        (back, at(&|event| event.contains(M1)))
    };
    assert!(until(|| told().1.is_some()));
    let (back, message) = told();
    assert!(back.is_some() && back < message, "{back:?} {message:?}");
    stop(&core, &id);
}

#[test]
fn a_session_whose_going_back_was_undone_or_failed_is_handed_what_was_left() {
    let place = Place::new("taken-back-undone");
    let (core, id) = left_unseen(&place, Default::default());
    core.runs.lock().unwrap().get_mut(&id).unwrap().undo = Some(Undo {
        briefing: None,
        session: "c-1".into(),
        at: None,
    });
    let id = core.integrated_rewind_undo(&id).unwrap().id.unwrap();
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);

    let place = Place::new("taken-back-failed");
    let (core, id) = left_unseen(&place, Default::default());
    core.integrated_rewind(&id, "turn", true, None).unwrap_err();
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[test]
fn a_recovery_that_comes_late_does_not_undo_another() {
    let place = Place::new("taken-two-recoveries");
    place.history(&[]);
    ended_at(&place, Point::AfterHanding, Some(now()));
    std::fs::remove_file(place.project.join("takes")).unwrap();
    let core = place.core();
    let stale = taken(&core).row(M1).unwrap().unwrap();
    let id = start(&core);
    assert_eq!(place.given(1).len(), 1);
    core.settle_left(taken(&core), &stale);
    let row = taken(&core).row(M1).unwrap().unwrap();
    assert_eq!(row.state, State::Handing);
    assert_ne!(row.handed, stale.handed);
    // Nor does one that would give up on it.
    place.cut_history();
    core.settle_left(taken(&core), &stale);
    assert_eq!(taken(&core).row(M1).unwrap().unwrap().state, State::Handing);
    stop(&core, &id);
}

#[test]
fn a_held_message_the_history_has_is_not_handed_over() {
    for phone_first in [false, true] {
        let place = Place::new("taken-held-has");
        place.history(&[]);
        ended_at(&place, Point::AfterHeld, Some(now()));
        let core = place.core();
        // The phone's own retry may come before the recovery.
        let id = if phone_first {
            assert!(taken(&core).claim(M1));
            let id = start(&core);
            taken(&core).leave(M1);
            id
        } else {
            place.history(&[(M1, "Open a PR", now())]);
            start(&core)
        };
        place.history(&[(M1, "Open a PR", now())]);
        assert_eq!(sends(&core, &id, M1, Some(now())), Err(ALREADY.into()));
        assert_eq!(state(&core, M1), Some(State::Given));
        assert_eq!(place.given(0), Vec::<String>::new());
        stop(&core, &id);
    }
}

#[test]
fn a_run_that_ends_during_the_handover_leaves_the_message_for_the_next() {
    let place = Place::new("taken-run-ends");
    place.history(&[]);
    let core = place.core();
    let ended = start(&core);
    stop(&core, &ended);
    drop(core);
    ended_at(&place, Point::AfterHeld, Some(now()));
    let core = place.core();
    let row = taken(&core).row(M1).unwrap().unwrap();
    core.hand_over(taken(&core), &ended, &row);
    let row = taken(&core).row(M1).unwrap().unwrap();
    assert_eq!(row.state, State::Held);
    assert!(row.body.is_some());
    let id = start(&core);
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[test]
fn a_held_message_without_its_words_is_left_to_the_phone() {
    let place = Place::new("taken-wordless");
    place.history(&[]);
    for point in [Point::AfterHeld, Point::AfterHanding] {
        ended_at(&place, point, None);
        let core = place.core();
        assert_eq!(state(&core, M1), None, "{point:?}");
        let id = start(&core);
        assert_eq!(state(&core, M1), None, "{point:?}");
        stop(&core, &id);
        taken(&core).forget(M1);
    }
}

#[test]
fn a_slash_command_on_its_way_the_history_lacks_is_unknown() {
    for (text, fate) in [
        ("/commit now", State::Unknown),
        ("/tmp/project/a.rs is broken", State::Given),
    ] {
        let place = Place::new("taken-command");
        place.history(&[]);
        ended_saying(&place, Point::AfterHanding, text, Some(now()));
        let core = place.core();
        let id = start(&core);
        assert_eq!(place.given(0).len(), usize::from(fate == State::Given));
        assert!(until(|| state(&core, M1) == Some(fate)), "{text}");
        stop(&core, &id);
    }
}

#[test]
fn a_message_is_looked_for_in_the_conversation_the_session_went_on_in_too() {
    let after = |make: &dyn Fn(PathBuf)| {
        let place = Place::new("taken-went-on");
        place.history(&[]);
        ended_at(&place, Point::AfterHanding, Some(now()));
        make(place.project.join("history-c-2.json"));
        let core = place.core_on("c-2");
        let id = start(&core);
        let given = place.given(0).len();
        until(|| state(&core, M1) != Some(State::Handing));
        let fate = state(&core, M1);
        stop(&core, &id);
        (given, fate)
    };
    let has = |file: PathBuf| {
        let said = serde_json::to_vec(&[(M1, "Open a PR", now())]).unwrap();
        std::fs::write(file, said).unwrap();
    };
    assert_eq!(after(&has), (0, Some(State::Given)));
    let unreadable = |file: PathBuf| std::fs::create_dir(file).unwrap();
    assert_eq!(after(&unreadable), (0, Some(State::Unknown)));
    let lacks = |file: PathBuf| std::fs::write(file, "[]").unwrap();
    assert_eq!(after(&lacks), (1, Some(State::Given)));
}

#[test]
fn a_fork_started_again_is_handed_what_was_left_too() {
    let place = Place::new("taken-fork");
    place.history(&[]);
    ended_at(&place, Point::AfterHeld, Some(now()));
    let core = place.core();
    let started = core
        .integrated_start(
            None,
            "keeper",
            &place.project,
            None,
            Some("c-1".into()),
            Some("t-1"),
            None,
            None,
            None,
            None,
            None,
            None,
            false,
            false,
            None,
            None,
            None,
            None,
            false,
            None,
            None,
            None,
            None,
            false,
            false,
            LastChosen::default(),
            None,
            None,
            None,
            Some(Forking::Again(UnsaidFork {
                from: "c-0".into(),
                at: now(),
                message: None,
                entry: None,
            })),
            None,
            Default::default(),
            None,
            Default::default(),
        )
        .unwrap();
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &started.id);
}

#[test]
fn a_written_time_ahead_of_this_machine_s_clock_is_now() {
    let place = Place::new("taken-ahead");
    let core = place.core();
    let id = start(&core);
    sends(&core, &id, M1, Some(now() + 60 * MINUTE)).unwrap();
    let written = taken(&core).row(M1).unwrap().unwrap().written.unwrap();
    assert!(written <= now());
    stop(&core, &id);
}

/// Keeps `t-1` as a session that moved here from Juniper.
#[cfg(not(target_env = "musl"))]
fn moved_here(place: &Place, going_back: bool) -> PathBuf {
    let file = crate::home::dir(&place.home).join(crate::held_moves::MOVED_HERE);
    let entry = serde_json::json!({
        "movedAt": 1, "goingBack": going_back,
        "continued": {"machine": "Juniper", "placed": {"session": "c-1"}},
    });
    std::fs::write(&file, serde_json::json!({ "t-1": entry }).to_string()).unwrap();
    file
}

#[cfg(not(target_env = "musl"))]
#[test]
fn a_message_taken_in_ends_the_way_back_of_a_session_that_moved_here() {
    let place = Place::new("taken-goes-on-here");
    let core = place.core();
    let id = start(&core);
    let file = moved_here(&place, false);
    sends(&core, &id, M1, Some(now())).unwrap();
    assert!(!file.exists());
    assert_eq!(place.given(1).len(), 1);
    stop(&core, &id);
}

#[cfg(not(target_env = "musl"))]
#[test]
fn a_message_left_by_an_earlier_run_ends_the_way_back_as_it_is_handed_over() {
    let place = Place::new("left-goes-on-here");
    place.history(&[]);
    ended_at(&place, Point::AfterHeld, Some(now()));
    let file = moved_here(&place, false);
    let core = place.core();
    let id = start(&core);
    assert_eq!(place.given(1).len(), 1);
    assert!(!file.exists());
    stop(&core, &id);
}

#[cfg(not(target_env = "musl"))]
#[test]
fn a_session_going_back_takes_no_message_in_and_loses_none() {
    let place = Place::new("taken-going-back");
    place.history(&[]);
    let core = place.core();
    let id = start(&core);
    ended_at(&place, Point::AfterHeld, Some(now()));
    let file = moved_here(&place, true);
    core.hand_over_left(&id);
    let why = sends(&core, &id, M2, Some(now())).unwrap_err();
    assert!(why.contains("going back to Juniper"), "{why}");
    assert_eq!(place.given(0), Vec::<String>::new());
    assert_eq!(state(&core, M1), Some(State::Held));
    assert!(file.exists());

    // It stays here after all.
    moved_here(&place, false);
    sends(&core, &id, M2, Some(now())).unwrap();
    core.hand_over_left(&id);
    assert_eq!(place.given(2).len(), 2);
    stop(&core, &id);
}

#[path = "mailbox_tests.rs"]
mod mailbox;

#[test]
fn a_session_does_not_leave_with_a_message_its_old_agent_may_still_read() {
    let place = Place::new("taken-move-old-agent");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    place.history(&[]);
    let before = place.core();
    let old = start(&before);
    sends(&before, &old, M1, Some(now())).unwrap();
    assert_eq!(place.given(1).len(), 1);
    let core = place.core();
    assert_eq!(core.settle_before_move("t-1", false), Ok(false));
    assert_eq!(taken(&core).joins("t-1", vec![]), Ok(None));
    // Moved now all the same, it goes along with nobody knowing.
    assert_eq!(core.settle_before_move("t-1", true), Ok(true));
    assert_eq!(state(&core, M1), Some(State::Unknown));
    assert_eq!(taken(&core).joins("t-1", vec![]), Ok(Some(vec![])));
    stop(&before, &old);
}

#[test]
fn a_message_in_a_runs_queue_goes_along_once_and_says_whose_it_is() {
    let place = Place::new("taken-move-run");
    place.keeps_busy();
    let core = place.core();
    let id = start(&core);
    sends(&core, &id, M1, Some(now())).unwrap();
    assert!(until(|| works(&core, &id)));
    sends(&core, &id, M2, Some(now())).unwrap();
    let own = serde_json::json!({"message": M2, "text": "Open a PR", "images": []});
    let queue = taken(&core).joins("t-1", vec![own]).unwrap().unwrap();
    // The agent has the first.
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0]["message"], M2);
    assert_eq!(queue[0]["device"], "");
    assert_eq!(queue[0]["by"]["label"], "phone");
    place.rests();
    stop(&core, &id);
}

#[test]
fn a_message_that_says_no_time_and_left_in_the_queue_of_a_move_is_not_told_as_dropped() {
    let place = Place::new("taken-move-older");
    place.keeps_busy();
    let core = place.core();
    let id = start(&core);
    sends(&core, &id, M1, None).unwrap();
    assert!(until(|| works(&core, &id)));
    sends(&core, &id, M2, None).unwrap();
    let mut left = vec![];
    let mut freezes = || {
        crate::integrated::moving::freeze(
            &core.integrated,
            &id,
            "claim",
            false,
            false,
            |queue, _| {
                left = queue;
                Ok(())
            },
        )
        .unwrap()
    };
    assert!(!freezes());
    place.rests();
    let end = Instant::now() + Duration::from_secs(5);
    while !freezes() {
        assert!(Instant::now() < end, "the turn never ends");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["message"], M2);
    assert!(until(|| state(&core, M2) != Some(State::Held)));
    assert_eq!(state(&core, M2), Some(State::Unknown));
    assert_eq!(state(&core, M1), Some(State::Given));
}

fn briefed(place: &Place, core: &Core) -> String {
    let started = crate::protocol::dispatch(
        core,
        "integrated_start",
        serde_json::json!({"project":place.project, "agent":"keeper", "token":"t-1",
            "briefing":{"from":"earlier","briefing":"The notes","spoken":false}}),
        |_| unreachable!(),
    )
    .unwrap();
    let id = started["id"].as_str().unwrap();
    assert!(until(|| core
        .integrated_snapshot(id)
        .is_ok_and(|s| s.ready.is_some())));
    id.into()
}

#[test]
fn opening_a_cold_large_session_from_another_computer_resumes_the_requested_id() {
    let place = Place::new("remote-cold");
    let core = place.core_on("cold-b");
    let started = core.sessions_held_resume("t-1").unwrap();
    assert_eq!(started.session_id.as_deref(), Some("cold-b"));
    crate::integrated::stop(&core.integrated, &started.id).unwrap();
}

#[test]
fn phone_starts_c_from_a_briefing_without_a_window_identifying_it() {
    let place = Place::new("phone-cold");
    let core = place.core_on("cold-b");
    let store = core.session_store().unwrap();
    let identify = |id: &str, from: &str| {
        store
            .update(
                &crate::session_store::Change::Continuation {
                    id: id.into(),
                    from: Some(from.into()),
                    took: Some(from.into()),
                    back: None,
                    legacy: false,
                    also: Default::default(),
                },
                None,
            )
            .unwrap();
    };
    identify("cold-b", "a");
    let started = acting(phone(), || {
        crate::protocol::dispatch(
            &core,
            "integrated_start",
            serde_json::json!({"project":place.project,"agent":"keeper","token":"t-1",
            "briefing":{"from":"cold-b","briefing":"The notes","spoken":false}}),
            |_| unreachable!(),
        )
    })
    .unwrap();
    let id = started["id"].as_str().unwrap().to_owned();
    assert!(until(|| core
        .integrated_snapshot(&id)
        .is_ok_and(|s| s.ready.is_some())));
    sends(&core, &id, M1, None).unwrap();
    assert!(until(|| state(&core, M1) == Some(State::Given)));
    let given = place.project.join("given");
    assert!(until(|| {
        std::fs::read_to_string(&given).is_ok_and(|text| text.contains("The notes"))
    }));
    stop(&core, &id);
    identify("c-1", "a");
    let data = store.get().unwrap().data;
    assert_eq!(data.continuations["cold-b"].from.as_deref(), Some("a"));
    let c = &data.continuations["c-1"];
    assert_eq!(c.from.as_deref(), Some("cold-b"));
    assert_eq!(c.took, c.from);
    assert_eq!(data.tokens["c-1"].token, "t-1");
}

#[test]
fn phone_first_carries_the_briefing() {
    let place = Place::new("phone-briefing");
    let core = place.core();
    let id = &briefed(&place, &core);
    sends(&core, id, M1, None).unwrap();
    let read = || std::fs::read_to_string(place.project.join("given")).unwrap_or_default();
    assert!(until(|| read().contains("Open a PR on ")));
    stop(&core, id);
    assert!(read().contains("The notes\n\nOpen a PR"), "{}", read());
}

#[test]
fn a_command_leaves_the_briefing_for_a_phone_after_restart() {
    let place = Place::new("briefing-restart");
    let core = place.core();
    let id = briefed(&place, &core);
    core.integrated_send(&id, M1, "/rename row", &[], &[])
        .unwrap();
    let read = || std::fs::read_to_string(place.project.join("given")).unwrap_or_default();
    assert!(until(|| read().contains("/rename row on ")));
    stop(&core, &id);
    drop(core);
    let core = place.core();
    let id = start(&core);
    sends(&core, &id, M2, None).unwrap();
    assert!(until(|| read().contains("Open a PR on ")));
    assert!(until(|| core
        .integrated_snapshot(&id)
        .is_ok_and(|s| s.messages.is_empty())));
    assert_eq!(
        core.integrated_snapshot(&id)
            .unwrap()
            .briefing
            .unwrap()
            .message
            .as_deref(),
        Some(M2)
    );
    stop(&core, &id);
    assert!(read().contains("The notes\n\nOpen a PR"), "{}", read());
    assert_eq!(read().matches("The notes").count(), 1);
    drop(core);
    let core = place.core();
    let id = start(&core);
    assert_eq!(
        core.integrated_snapshot(&id)
            .unwrap()
            .briefing
            .unwrap()
            .message
            .as_deref(),
        Some(M2)
    );
    stop(&core, &id);
}

#[test]
fn going_back_before_the_first_message_returns_the_briefing() {
    let place = Place::new("briefing-back");
    let core = place.core();
    let id = briefed(&place, &core);
    sends(&core, &id, M1, None).unwrap();
    assert!(until(|| core
        .integrated_snapshot(&id)
        .is_ok_and(|s| s.messages.is_empty())));
    let next = core
        .integrated_rewind(&id, M1, true, None)
        .unwrap()
        .id
        .unwrap();
    let state = core.integrated_snapshot(&next).unwrap().briefing.unwrap();
    assert_eq!(state.message, None);
    assert!(!state.spoken);
    core.integrated_send(&next, M2, "retry", &[], &[]).unwrap();
    assert!(until(|| std::fs::read_to_string(
        place.project.join("given")
    )
    .unwrap_or_default()
    .contains("The notes\n\nretry on ")));
    stop(&core, &next);
}

#[test]
fn racing_phone_and_window_share_one_briefing() {
    let place = Place::new("briefing-race");
    let core = place.core();
    let id = briefed(&place, &core);
    std::thread::scope(|scope| {
        let start = std::sync::Arc::new(std::sync::Barrier::new(2));
        let (other, core, id) = (start.clone(), &core, &id);
        scope.spawn(move || {
            other.wait();
            sends(core, id, M1, None).unwrap();
        });
        start.wait();
        core.integrated_send(id, M2, "Window", &[], &[]).unwrap();
    });
    let read = || std::fs::read_to_string(place.project.join("given")).unwrap_or_default();
    assert!(until(|| {
        let lines = read();
        lines.contains("Open a PR on ") && lines.contains("Window on ")
    }));
    stop(&core, &id);
    let lines = read();
    assert_eq!(lines.matches("The notes").count(), 1);
    assert!(lines.lines().next().unwrap().ends_with("The notes"));
}

fn wait_for_line(place: &Place, words: &str) -> String {
    let read = || std::fs::read_to_string(place.project.join("given")).unwrap_or_default();
    assert!(until(|| read().contains(words)), "{}", read());
    read()
}

#[test]
fn briefing_review_quit_retries_the_same_phone_message() {
    let place = Place::new("briefing-quit");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    place.history(&[]);
    let core = place.core();
    let id = briefed(&place, &core);
    sends(&core, &id, M1, Some(now())).unwrap();
    wait_for_line(&place, "Open a PR on ");
    crate::integrated::stop_all(&core.integrated);
    assert!(until(|| core.integrated_snapshot(&id).is_err()));
    drop(core);
    place.forget_given();
    let core = place.core();
    let id = start(&core);
    let lines = wait_for_line(&place, "Open a PR on ");
    stop(&core, &id);
    assert!(lines.contains("The notes\n\nOpen a PR"), "{lines}");
}

#[test]
fn briefing_review_stop_returns_an_unanswered_claim() {
    let place = Place::new("briefing-stop");
    std::fs::remove_file(place.project.join("takes")).unwrap();
    let core = place.core();
    let id = briefed(&place, &core);
    core.integrated_send(&id, M1, "first", &[], &[]).unwrap();
    wait_for_line(&place, "first on ");
    stop(&core, &id);
    let id = start(&core);
    let state = core.integrated_snapshot(&id).unwrap().briefing.unwrap();
    core.integrated_send(&id, M3, "retry", &[], &[]).unwrap();
    let lines = wait_for_line(&place, "retry on ");
    stop(&core, &id);
    assert_eq!(state.message, None);
    assert!(!state.spoken);
    assert!(lines.contains("The notes\n\nretry"), "{lines}");
}

#[test]
fn briefing_review_command_before_rewind() {
    let place = Place::new("briefing-command-back");
    let core = place.core();
    let id = briefed(&place, &core);
    core.integrated_send(&id, M1, "/rename row", &[], &[])
        .unwrap();
    core.integrated_send(&id, M2, "first", &[], &[]).unwrap();
    assert!(until(|| core
        .integrated_snapshot(&id)
        .is_ok_and(|s| s.messages.is_empty())));
    let next = core
        .integrated_rewind(&id, M2, true, None)
        .unwrap()
        .id
        .unwrap();
    core.integrated_send(&next, M3, "retry", &[], &[]).unwrap();
    let lines = wait_for_line(&place, "retry on ");
    stop(&core, &next);
    assert!(lines.contains("The notes\n\nretry"), "{lines}");
}

#[test]
fn briefing_review_older_window_spoke() {
    let place = Place::new("briefing-older");
    let core = place.core();
    let id = briefed(&place, &core);
    stop(&core, &id);
    drop(core);
    place.history(&[("legacy", "The notes\n\nfirst", now())]);
    let core = place.core();
    let id = start(&core);
    core.integrated_send(&id, M3, "next", &[], &[]).unwrap();
    let lines = wait_for_line(&place, "next on ");
    stop(&core, &id);
    assert!(!lines.contains("The notes"), "{lines}");
}

#[test]
fn undo_restores_the_receipt_after_a_command() {
    let place = Place::new("briefing-command-undo");
    let core = place.core();
    let id = briefed(&place, &core);
    core.integrated_send(&id, M1, "/rename row", &[], &[])
        .unwrap();
    core.integrated_send(&id, M2, "first", &[], &[]).unwrap();
    assert!(until(|| core
        .integrated_snapshot(&id)
        .is_ok_and(|s| s.messages.is_empty())));
    let next = core
        .integrated_rewind(&id, M2, true, None)
        .unwrap()
        .id
        .unwrap();
    let restored = core.integrated_rewind_undo(&next).unwrap().id.unwrap();
    let state = core
        .integrated_snapshot(&restored)
        .unwrap()
        .briefing
        .unwrap();
    stop(&core, &restored);
    assert_eq!(state.message.as_deref(), Some(M2));
}

#[test]
fn second_review_held_resume_ignores_stale_window() {
    let place = Place::new("held-briefing");
    let core = place.core();
    let id = briefed(&place, &core);
    let stale = core.integrated_snapshot(&id).unwrap().briefing;
    let mut run = core.run(&id).unwrap();
    run.session = Some("c-1".into());
    sends(&core, &id, M1, None).unwrap();
    assert!(until(|| core
        .integrated_snapshot(&id)
        .is_ok_and(|s| s.messages.is_empty())));
    stop(&core, &id);
    let next = core
        .start_briefed(run, Some(M2.into()), stale, false)
        .unwrap();
    crate::integrated::ready(&core.integrated, &next.id).unwrap();
    stop(&core, &next.id);
    assert_eq!(next.briefing.unwrap().message.as_deref(), Some(M1));
}

#[test]
fn second_review_fallback_preserves_the_original_receipt() {
    let place = Place::new("fallback-briefing");
    let core = place.core();
    let id = briefed(&place, &core);
    sends(&core, &id, M1, None).unwrap();
    assert!(until(|| core
        .integrated_snapshot(&id)
        .is_ok_and(|s| s.messages.is_empty())));
    let attempts = std::cell::RefCell::new(Vec::new());
    crate::integrated::rewind(
        &core.integrated,
        &id,
        M1,
        crate::integrated::Back::Entry(Some("earlier".into())),
        None,
        &|again| {
            attempts
                .borrow_mut()
                .push(again.briefing.as_ref().and_then(|b| b.message.clone()));
            Err("failed start".into())
        },
    )
    .unwrap();
    assert_eq!(attempts.into_inner(), [None, Some(M1.to_string())]);
}

#[test]
fn second_review_cut_history_can_hide_an_older_apps_delivery() {
    let place = Place::new("cut-briefing");
    let core = place.core();
    let id = briefed(&place, &core);
    stop(&core, &id);
    place.cut_history();
    let id = start(&core);
    core.integrated_send(&id, M2, "next", &[], &[]).unwrap();
    let lines = wait_for_line(&place, "next on ");
    stop(&core, &id);
    assert!(!lines.contains("The notes"), "{lines}");
}
