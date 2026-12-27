//! Where an Auto session asks its reviewer about a command the rules leave
//! unresolved. The request waits among the others that wait on something,
//! so whatever settles one of those settles it, and dropping it ends the
//! review. A verdict changes nothing by itself: the request is judged again
//! from the start, and only then may a valid allow stand for the user's.

use super::*;
use crate::{
    command_effects::{Lookup, Platform},
    command_review::Evidence,
    conversation_policy::{Policy, Reviewed},
    review_worker::{Answered, Consulted, Host, Running, Trouble, LIMIT, SHOW_AFTER},
    reviewer::{AskUser, Failure},
};
use std::{
    sync::{mpsc::Sender, Arc},
    time::Duration,
};

/// How a review ended, until the request is judged with it.
pub(super) struct Settled {
    running: Box<Running>,
    result: Result<Answered, Trouble>,
}

pub(super) const CHANGED: &str = "What this command depends on changed while it was being checked.";

/// What reviewing a request came to.
pub(super) enum Review {
    /// There is no reviewer, so the rules' answer stands.
    Rules,
    Wait(Box<Running>),
    /// The review is there for what has to hold as the answer is sent.
    Allow(Reviewed, Box<Running>),
    Ask(String, Option<(Reviewed, Duration)>),
}

fn reviewer_outage() -> Event {
    Event::Notice {
        reviewer_outage: Some(uuid::Uuid::new_v4().to_string()),
        level: NoticeLevel::Warning,
        message: concat!(
            "Auto is using rules only. No reviewer is available on this machine. ",
            "Chord will ask about unfamiliar commands."
        )
        .into(),
    }
}

impl AcpDriver {
    pub(super) fn open_reviews(&mut self, host: Arc<Host>, wake: Sender<Instant>) {
        self.desk.get_mut().open(host, wake);
        self.prepare_review();
    }

    /// Gets the reviewer ready where this session may soon ask it.
    pub(super) fn prepare_review(&self) {
        if self
            .policy_state()
            .is_some_and(|state| state.effective == Policy::Auto)
        {
            self.desk.borrow_mut().prepare();
        } else {
            self.desk.borrow_mut().leave_auto();
        }
    }

    /// The user wrote: what they want now is what a command is held to.
    pub(super) fn review_requested(&mut self, text: &str) {
        self.desk.get_mut().requested(text);
        self.reassess();
    }

    /// Has a request under review judged afresh, by what holds now.
    pub(super) fn reassess(&mut self) {
        let desk = self.desk.get_mut();
        desk.changed();
        for waiting in &mut self.waiting {
            if let WaitFor::Review(running, _) = &mut waiting.reason {
                running.outdated();
                desk.look();
            }
        }
    }

    /// Whether an update changed what a review was asked about, or ended
    /// the call it is for.
    pub(super) fn review_moved(
        &self,
        id: &str,
        input: bool,
        params: &Value,
        asked: &permissions::Evidence,
    ) -> bool {
        if params["toolCall"]["toolCallId"] != id {
            return false;
        }
        if !input {
            return true;
        }
        self.open_call(id)
            .and_then(|call| call.evidence.as_deref())
            .is_some_and(|evidence| {
                let mut evidence = evidence.clone();
                evidence.observe(&params["toolCall"]);
                !evidence.matches_card(asked)
            })
    }

    /// Judges the requests whose review ended, ran out of time or no longer
    /// asks what holds, and has the rows of the others say they wait.
    pub(super) fn settle_reviews(&mut self, out: &mut Reading) {
        let now = (self.now)();
        let mut answers = Vec::new();
        while let Some(answer) = self.desk.get_mut().answered() {
            answers.push(answer);
        }
        let mut ready = Vec::new();
        for mut waiting in std::mem::take(&mut self.waiting) {
            let WaitFor::Review(running, _) = &mut waiting.reason else {
                self.waiting.push(waiting);
                continue;
            };
            let answer = answers.iter().position(|(ticket, _)| running.is(*ticket));
            if !self.desk.get_mut().is_of_this_turn(running) {
                out.writes
                    .push(acp_rpc::answer(&waiting.id, asks::cancelled()));
                continue;
            }
            let check = if running.stale {
                Check::Reassess(waiting.deadline)
            } else if answer.is_some() || waiting.deadline <= now {
                Check::Reviewed
            } else {
                if !running.shown && now.saturating_duration_since(running.since) >= SHOW_AFTER {
                    running.shown = true;
                    if let Some(call) = text(&waiting.params["toolCall"]["toolCallId"]) {
                        self.checking.insert(call.clone());
                        out.events.push(Event::PermissionChecking { call });
                    }
                }
                self.waiting.push(waiting);
                continue;
            };
            // What comes once the time is over is not waited for any more.
            let result = answer
                .map(|at| answers.swap_remove(at).1)
                .filter(|_| waiting.deadline > now)
                .unwrap_or_else(|| {
                    let why = AskUser::new(Failure::TimedOut, "it did not answer within 3 seconds");
                    Err(why.into())
                });
            ready.push((waiting, check, result));
        }
        for (waiting, check, result) in ready {
            let WaitFor::Review(running, _) = waiting.reason else {
                continue;
            };
            if check == Check::Reviewed {
                self.settled.replace(Some(Settled { running, result }));
            } else {
                self.desk.get_mut().reassessing = Some(running.pin.clone());
            }
            self.judge_permission(waiting.id, &waiting.params, out, check);
            self.settled.take();
            self.desk.get_mut().reassessing = None;
        }
    }

    /// Ends what the rows say of reviews that are over, where neither a
    /// decision nor a card in `out` does.
    pub(super) fn tell_checked(&mut self, out: &mut Reading) {
        let waiting = &self.waiting;
        self.checking.retain(|call| {
            let reviewed = waiting.iter().any(|waiting| {
                matches!(waiting.reason, WaitFor::Review(..))
                    && waiting.params["toolCall"]["toolCallId"] == **call
            });
            let told = out.events.iter().any(|event| match event {
                Event::PermissionDecision { call: of, .. } => of == call,
                Event::PermissionAsked { call: of, .. } => of.as_ref() == Some(call),
                _ => false,
            });
            if !reviewed && !told {
                let call = call.clone();
                out.events.insert(0, Event::PermissionChecked { call });
            }
            reviewed
        });
    }

    /// Asks the reviewer about a command, or reads what it answered. The
    /// caller has just judged the request by the rules, which found nothing
    /// known against it and something not known. The time a review has runs
    /// from when judging the request `began`.
    pub(super) fn consult(
        &self,
        request: &PendingPermission,
        snapshot: &permissions::Snapshot,
        check: Check,
        began: Instant,
        out: &mut Reading,
    ) -> Review {
        let now = (self.now)();
        let mut desk = self.desk.borrow_mut();
        let settled = self.settled.take();
        let (pin, news) = desk.selected(now, settled.as_ref().map(|s| &s.running.pin));
        if news {
            out.events.push(reviewer_outage());
        }
        if desk
            .reassessing
            .as_ref()
            .is_some_and(|old| Some(old) != pin.as_ref())
        {
            return Review::Ask(
                "The reviewer changed while checking this command.".into(),
                None,
            );
        }
        let Some(pin) = pin else {
            return Review::Rules;
        };
        let question = self.review_question(request, snapshot, desk.request(), &pin);
        let reviewed = |reason: &str, cached, usage| Reviewed {
            route: pin.route.clone(),
            account: pin.account.clone(),
            model: pin.model.clone(),
            reason: reason.to_string(),
            cached,
            usage,
        };
        if let Some(Settled { running, result }) = settled {
            let took = now.saturating_duration_since(running.since);
            if running.pin != pin
                || !desk.is_chosen(&running)
                || question.as_ref().map(|asked| asked.key) != Ok(running.key)
            {
                return Review::Ask(CHANGED.into(), None);
            }
            return match result {
                Ok(answered) => {
                    if !answered.kept {
                        desk.succeeds(&pin);
                        desk.keep(running.key, now, &answered);
                    }
                    let Answered {
                        answer,
                        usage,
                        kept,
                        ..
                    } = answered;
                    let reviewed = reviewed(&answer.reason, kept, usage);
                    if answer.allow {
                        Review::Allow(reviewed, running)
                    } else {
                        Review::Ask(answer.reason, Some((reviewed, took)))
                    }
                }
                Err(Trouble::Moved) => {
                    desk.changed();
                    if desk.automatic() {
                        desk.prepare();
                    }
                    Review::Ask(CHANGED.into(), None)
                }
                Err(Trouble::Failed { why, standing }) => {
                    let news =
                        !running.was_rushed(&why) && desk.fails(&pin, why.clone(), standing, now);
                    let why = crate::command_review::plain(&why.reason);
                    if desk.automatic() {
                        if desk.selected(now, None).1 {
                            out.events.push(reviewer_outage());
                        }
                        desk.prepare();
                    } else if news {
                        out.events.push(Event::Notice {
                            reviewer_outage: None,
                            level: NoticeLevel::Warning,
                            message: format!(
                                "Auto's reviewer {} could not answer: {why}. Chord asks you instead and uses no other model.",
                                pin.model
                            ),
                        });
                    }
                    let why = format!("The reviewer could not answer: {why}.");
                    let reviewed = reviewed(&why, false, None);
                    Review::Ask(why, Some((reviewed, took)))
                }
            };
        }
        let question = match question {
            Ok(question) => question,
            Err(why) => return Review::Ask(why.into(), None),
        };
        let since = match check {
            Check::Reassess(deadline) => deadline.checked_sub(LIMIT).unwrap_or(began),
            _ => began,
        };
        let busy = self
            .waiting
            .iter()
            .any(|waiting| matches!(&waiting.reason, WaitFor::Review(running, _) if !running.kept));
        match desk.consult(pin.clone(), question, since, now, busy) {
            Consulted::Started(running) => Review::Wait(running),
            Consulted::Ask(why) => Review::Ask(why, None),
        }
    }

    /// Why an allow can no longer be sent, looked at right before it is.
    pub(super) fn lapsed(&self, running: &Running) -> Option<&'static str> {
        if !self.desk.borrow().is_chosen(running) {
            return Some(CHANGED);
        }
        ((self.now)() >= running.since + LIMIT)
            .then_some("There was no time left to check this command.")
    }

    fn review_question(
        &self,
        request: &PendingPermission,
        snapshot: &permissions::Snapshot,
        words: Option<&str>,
        pin: &crate::reviewer::Pin,
    ) -> Result<crate::command_review::Question, &'static str> {
        let unclear = "Chord could not verify all the effects of this request.";
        let proposed = request.evidence.proposed(&self.project).ok_or(unclear)?;
        let host = self.analysis_host();
        if host.projects.is_empty() {
            return Err(unclear);
        }
        let shell = match (&host.lookup, host.platform) {
            _ if !proposed.text => "none".into(),
            (
                Lookup::Session {
                    interpreter: Some(shell),
                },
                _,
            ) => shell
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            (_, Platform::Windows) => "unknown Windows shell".into(),
            _ => "unknown POSIX shell".into(),
        };
        let (effects, unresolved) = snapshot.known();
        let call = &request.params["toolCall"];
        Evidence {
            command: proposed.command,
            shell,
            // The roots are resolved already.
            cwd: dunce::canonicalize(&proposed.cwd).map_err(|_| unclear)?,
            roots: &host.projects,
            effects,
            unresolved,
            request: words,
            environment: &self.environment,
            identity: json!([call["name"], call["kind"], request.fingerprints]),
        }
        .question(pin)
    }
}

/// Puts who reviewed a command beside the decision just recorded.
pub(super) fn attribute(out: &mut Reading, reviewed: Reviewed, took: Duration) {
    if let Some(Event::PermissionDecision { decision, .. }) = out.events.last_mut() {
        decision.review = Some(reviewed);
        decision.elapsed_ms = took.as_millis() as u64;
    }
}

#[cfg(test)]
#[path = "acp_review_tests.rs"]
mod tests;
