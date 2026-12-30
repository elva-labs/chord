//! The transition from an armed move to a stopped process runs under the
//! lock used to admit messages, answer requests and hand over queued work.
#![cfg_attr(target_env = "musl", allow(dead_code))]

use super::*;

pub(super) const MOVING: &str = "This session is moving.";

pub(super) struct Arm {
    id: String,
    until: Instant,
    interrupted: bool,
}

impl Machine {
    pub(super) fn moving(&self) -> bool {
        self.arm.is_some() && self.frozen
    }
}

pub(crate) fn disarm(sessions: &Sessions, id: &str, claim: &str) {
    if let Ok(live) = sessions.get(id) {
        let mut machine = live.machine.lock().expect("machine lock");
        if !machine.frozen && machine.arm.as_ref().is_some_and(|arm| arm.id == claim) {
            machine.arm = None;
            let mut out = vec![];
            live.release(&mut machine, &mut out);
            live.emit(&out);
        }
    }
}

fn expire(live: std::sync::Weak<Live>, claim: String) {
    loop {
        let until = {
            let Some(live) = live.upgrade() else { return };
            let mut machine = live.machine.lock().expect("machine lock");
            let Some(arm) = &machine.arm else { return };
            if machine.frozen || arm.id != claim {
                return;
            }
            if arm.until <= Instant::now() {
                machine.arm = None;
                let mut out = vec![];
                live.release(&mut machine, &mut out);
                live.emit(&out);
                return;
            }
            arm.until
        };
        std::thread::sleep(until.saturating_duration_since(Instant::now()));
    }
}

/// Each poll renews the arm. A frozen run never expires on a timer.
#[cfg(test)]
pub(crate) fn freeze(
    sessions: &Sessions,
    id: &str,
    claim: &str,
    now: bool,
    children_busy: bool,
    save: impl FnOnce(Vec<Value>, &[Event]) -> Result<(), String>,
) -> Result<bool, String> {
    freeze_for(sessions, id, claim, now, children_busy, true, save)
}

pub(crate) fn freeze_for(
    sessions: &Sessions,
    id: &str,
    claim: &str,
    now: bool,
    children_busy: bool,
    takes_command_results: bool,
    save: impl FnOnce(Vec<Value>, &[Event]) -> Result<(), String>,
) -> Result<bool, String> {
    let live = sessions.get(id)?;
    let mut machine = live.machine.lock().expect("machine lock");
    if machine.frozen || machine.ended || machine.going_back || live.stopping.load(Ordering::SeqCst)
    {
        return Err("The session is stopping or moving.".into());
    }
    let until = Instant::now() + Duration::from_secs(30);
    if let Some(arm) = &mut machine.arm {
        if arm.id != claim {
            return Err(MOVING.into());
        }
        arm.until = until;
    } else {
        machine.arm = Some(Arm {
            id: claim.into(),
            until,
            interrupted: false,
        });
        let weak = Arc::downgrade(&live);
        let claim = claim.to_owned();
        std::thread::spawn(move || expire(weak, claim));
    }
    let snap = machine.tracker.snapshot();
    // A turn that waits on the user moves with what it asks. A request put
    // back after a restart holds no turn up.
    let waiting = snap.requests.iter().any(|e| {
        matches!(
            e,
            Event::PermissionAsked {
                before_restart: false,
                ..
            } | Event::QuestionAsked {
                before_restart: false,
                ..
            }
        )
    });
    // A message the agent has and did not name yet is about to start a
    // turn, and would run in both places if it was queued as well.
    let handed = !snap.turn
        && machine
            .tracker
            .pending
            .iter()
            .any(|message| !machine.held.iter().any(|held| held.message == *message));
    if machine.held.iter().any(|message| message.command) {
        return Err("A queued command needs to finish before the session can move.".into());
    }
    if children_busy
        || machine.running.is_some()
        || !snap.commands.is_empty()
        || !machine.answering.is_empty()
        || handed
        || (!waiting && (snap.turn || machine.tracker.compacting || !snap.tasks.is_empty()))
    {
        let arm = machine.arm.as_mut().expect("armed");
        if now && snap.turn && !waiting && !arm.interrupted {
            arm.interrupted = true;
            drop(machine);
            control(sessions, id, &Control::Interrupt)?;
        }
        return Ok(false);
    }
    // Those marked late went to the agent, so they are not sent again.
    let mut queue: Vec<Value> = machine
        .tracker
        .pending
        .iter()
        .filter_map(|message| machine.tracker.told.get(message))
        .map(|event| {
            let mut entry = serde_json::to_value(event).map_err(|e| e.to_string())?;
            let sent = entry["message"]
                .as_str()
                .and_then(|id| machine.sent.get(id));
            if let Some(request) = entry["message"]
                .as_str()
                .and_then(|id| machine.wrote.get(id))
                .and_then(|wrote| wrote.request.as_deref())
            {
                entry["userRequest"] = request.into();
            }
            if entry["written"].is_null() {
                entry["written"] = sent.copied().into();
            }
            Ok::<_, String>(entry)
        })
        .collect::<Result<_, _>>()?;
    let results = machine.driver.command_queue()?;
    let stays = !takes_command_results && !results.is_empty();
    queue.extend(results);
    save(queue, &snap.requests)?;
    if stays {
        live.emit(&[Event::Notice {
            level: NoticeLevel::Warning,
            message: "The other computer’s version of Chord cannot take this session’s saved command results. They will stay here.".into(),
            reviewer_outage: None,
        }]);
    }
    machine.frozen = true;
    if let Some(keeping) = &mut machine.tracker.keeping {
        keeping.leaving = Some(Shutdown::Move);
    }
    live.stopping.store(true, Ordering::SeqCst);
    live.writer.lock().expect("writer lock").take();
    drop(machine);
    live.kill();
    if !live.wait_gone(Instant::now() + live.deadlines.stop_grace + Duration::from_secs(10)) {
        return Err("Could not confirm that the session stopped.".into());
    }
    Ok(true)
}

/// Replaying a queued message is not a reply to a restored request. It
/// keeps the time `written` it was first sent, where that is known.
#[allow(clippy::too_many_arguments)]
pub(crate) fn replay(
    sessions: &Sessions,
    id: &str,
    message: &str,
    text: &str,
    images: &[Image],
    sender: Option<MessageSender>,
    written: Option<u64>,
    request: Option<&str>,
) -> Result<(), String> {
    let request = request.filter(|_| sender.is_none());
    deliver_as(
        sessions,
        id,
        message,
        text,
        images,
        &[],
        None,
        crate::integrated::Author::of(sender.as_ref()),
        sender,
        request,
        None,
    )?;
    if let (Some(at), Ok(live)) = (written, sessions.get(id)) {
        let mut machine = live.machine.lock().expect("machine lock");
        if let Some(sent) = machine.sent.get_mut(message) {
            *sent = at.min(*sent);
        }
    }
    Ok(())
}

/// Says in the session's conversation what became of its queue.
pub(crate) fn warn(sessions: &Sessions, id: &str, message: String) {
    if let Ok(live) = sessions.get(id) {
        let machine = live.machine.lock().expect("machine lock");
        if !machine.ended {
            live.emit(&[Event::Notice {
                level: NoticeLevel::Warning,
                message,
                reviewer_outage: None,
            }]);
        }
    }
}
