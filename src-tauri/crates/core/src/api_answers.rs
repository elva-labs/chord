//! Answers phones give to requests, taken from a phone's own connection and
//! from the account's mailbox. Whichever way one comes, it is used at most
//! once, and only for the very request it was given to: the same request,
//! run and instance, put to the user that same time.

use chord_link::account_crypto::wire::{AnswerGiven, Id, PermissionChoice, RefusalReason};
use chord_link::account_mail::{Claimed, Phone, Reply};

use super::Core;
use crate::caller::{acting, By};
use crate::integrated::{give, still_put, Choice, Given, Put, Unused, OVER};
use crate::mailbox::{message_id, names, stops, timely, Mailbox, Opened, WentOn};
use crate::taken::{Signed, State, Taken};

const NOT_ITS_OWN: &str = "the answer was signed by another device than the one connected";

const NOT_TOLD: &str = "Chord can't tell whether that answer was used";

const ANOTHER_TIME: &str = "that answer is too old, or the phone's clock is wrong";

const TAKEN_BACK: &str = "that answer was taken back";

/// An answer that names the one time its request was put, from a window or
/// over a phone's own connection.
pub(crate) struct Sent<'a> {
    pub request: &'a str,
    pub given: Given<'a>,
    /// The mark the request was put with.
    pub mark: &'a str,
    /// What the account knows the answer by, for one the phone leaves there
    /// too.
    pub signed: Option<(&'a str, &'a Signed)>,
}

fn choice(choice: PermissionChoice) -> Choice {
    match choice {
        PermissionChoice::Allow => Choice::Allow,
        PermissionChoice::AllowSession => Choice::AllowSession,
        PermissionChoice::AllowAlways => Choice::AllowAlways,
        PermissionChoice::Deny => Choice::Deny,
        PermissionChoice::Cancel => Choice::Cancel,
    }
}

fn given(given: &AnswerGiven) -> Given<'_> {
    match given {
        AnswerGiven::Permission {
            choice: of,
            message,
        } => Given::Choice(choice(*of), message.as_deref()),
        AnswerGiven::Question { answers } => Given::Answers(answers.as_deref()),
    }
}

/// How an answer from the mailbox stands after a visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stands {
    Settled,
    /// It is looked at again by a later visit.
    Waits,
}

impl Core {
    fn check_answer(
        &self,
        run: &str,
        request: &str,
        given: &Given,
        put: &Put,
    ) -> Result<(), Unused> {
        if request.starts_with("conduct-") {
            self.conduct_choice(run, request, given, put, false)
        } else {
            still_put(&self.integrated, run, request, given, put)
        }
    }
    fn give_answer(&self, run: &str, request: &str, given: Given, put: &Put) -> Result<(), Unused> {
        if request.starts_with("conduct-") {
            self.conduct_choice(run, request, &given, put, true)
        } else {
            give(&self.integrated, run, request, given, Some(put))
        }
    }

    /// Keeps the id of one time this process is served by, which phones
    /// name in their answers.
    pub(crate) fn serves_as(&self, instance: &str) {
        let mut instances = self.instances.lock().unwrap_or_else(|e| e.into_inner());
        instances.insert(instance.to_string());
        if let Some(host) = &self.integrated.notifications {
            let _ = host.instance.set(instance.to_owned());
        }
    }

    /// Gives the run `id` an answer that names the one time its request was
    /// put.
    pub(crate) fn integrated_answer_put(&self, id: &str, sent: &Sent) -> Result<(), String> {
        let put = Put {
            mark: sent.mark,
            mailed: false,
            opens: sent.signed.is_none(),
        };
        // An answer to a closed card must not end the opportunity to undo a move.
        if sent.request.starts_with("conduct-") {
            self.check_answer(id, sent.request, &sent.given, &put)?;
        }
        self.goes_on_here(id)?;
        let (Some((answer, signed)), Some(taken)) = (sent.signed, &self.integrated.taken) else {
            return Ok(self.give_answer(id, sent.request, sent.given, &put)?);
        };
        if crate::caller::device().as_ref() != Some(&signed.from) || !names(answer, signed) {
            return Err(NOT_ITS_OWN.into());
        }
        let _hold = taken
            .hold_answer(answer)
            .ok_or("that answer is being given")?;
        match taken.answer(answer)? {
            Some(known) if known.signed.from != signed.from => return Err(NOT_ITS_OWN.into()),
            Some(known) => match known.state {
                State::Given => return Ok(()),
                State::Held => {}
                State::Passed | State::Refused => return Err(OVER.into()),
                _ => return Err(NOT_TOLD.into()),
            },
            None if taken.row(answer)?.is_some() => return Err(TAKEN_BACK.into()),
            None => {}
        }
        if !timely(signed.written) {
            return Err(ANOTHER_TIME.into());
        }
        let session = crate::integrated::token(&self.integrated, id).ok_or(OVER)?;
        self.check_answer(id, sent.request, &sent.given, &put)?;
        taken.answer_came(answer, &session, sent.request, signed)?;
        if !self.claims_answer(answer, signed) {
            taken.answer_goes(answer, State::Held, State::Passed)?;
            return Err(TAKEN_BACK.into());
        }
        // The phone hears of one that can't be used now, and has the
        // request to answer again.
        self.use_answer(taken, id, answer, sent.request, sent.given, &put)
            .map_err(|unused| {
                if matches!(unused, Unused::Busy(_)) {
                    let _ = taken.answer_goes(answer, State::Held, State::Refused);
                }
                unused.into()
            })
    }

    /// Gives the request a held answer. One that can't be used now is held
    /// again. Once it was handed to the request it never is again, also
    /// where what came of it could not be written down.
    fn use_answer(
        &self,
        taken: &Taken,
        run: &str,
        answer: &str,
        request: &str,
        given: Given,
        put: &Put,
    ) -> Result<(), Unused> {
        taken
            .answer_goes(answer, State::Held, State::Handing)
            .map_err(Unused::Busy)?;
        #[cfg(test)]
        if taken.dead() {
            return Err(Unused::Refused("the process ended".into()));
        }
        let used = self.give_answer(run, request, given, put);
        let state = match &used {
            Ok(()) => State::Given,
            Err(Unused::Over) => State::Passed,
            Err(Unused::Busy(_)) => State::Held,
            Err(Unused::Refused(_)) => State::Refused,
        };
        if let Err(error) = taken.answer_goes(answer, State::Handing, state) {
            eprintln!("chord: {error}");
            taken.answer_ended_unwritten(answer, state);
        }
        used
    }

    /// Whether the answer could be used now by the request it names.
    fn answers_open(&self, reply: &Reply) -> Result<(), Unused> {
        let answer = &reply.answer;
        let known = {
            let instances = self.instances.lock().unwrap_or_else(|e| e.into_inner());
            instances.contains(&answer.instance)
        };
        if !known || self.live_run(reply.session.trim()).as_ref() != Some(&answer.run) {
            return Err(Unused::Over);
        }
        let put = Put {
            mark: &answer.asked,
            mailed: true,
            opens: false,
        };
        self.check_answer(&answer.run, &answer.request, &given(&answer.given), &put)
    }

    /// Takes an answer from the mailbox as far as it can go now. It is
    /// claimed only while its request is open, and used only once the
    /// account said that it is this machine's and that its phone was not
    /// removed. `listed` says that the mailbox still has it. An error leaves
    /// it for the next visit.
    pub(crate) fn answer_mailed(
        &self,
        mailbox: &Mailbox,
        taken: &Taken,
        opened: &dyn Opened,
        reply: &Reply,
        listed: bool,
    ) -> Result<Stands, String> {
        let answer = message_id(&reply.id);
        let Some(_hold) = taken.hold_answer(&answer) else {
            return Ok(Stands::Waits);
        };
        let known = taken.answer(&answer)?;
        let claimed = !listed && known.as_ref().is_some_and(|known| known.claimed);
        let refuse = |reason| {
            if !claimed {
                opened.refuse(&reply.id, reason, None)?;
            }
            taken.answer_waits_no_more(&answer);
            Ok(Stands::Settled)
        };
        if known
            .as_ref()
            .is_some_and(|known| known.signed.from != reply.from.to_string())
        {
            return refuse(RefusalReason::Unreadable);
        }
        match known.as_ref().map(|known| known.state) {
            Some(State::Held) => {}
            Some(State::Passed | State::Refused) => return refuse(RefusalReason::RequestOver),
            Some(_) => {
                // Used already, so only its claim is owed.
                if !claimed {
                    opened.claim(&reply.id, &reply.from, reply.written)?;
                    taken.answer_claimed(&answer)?;
                }
                taken.answer_waits_no_more(&answer);
                return Ok(Stands::Settled);
            }
            // Taken back before it came.
            None if taken.row(&answer)?.is_some() => return refuse(RefusalReason::RequestOver),
            None => {}
        }
        let over = |state| {
            if known.is_some() {
                taken.answer_goes(&answer, State::Held, state)?;
            }
            Ok::<_, String>(())
        };
        // The account ends one that is too old by itself.
        if !timely(reply.written) {
            over(State::Passed)?;
            return Ok(Stands::Settled);
        }
        match opened.phone(&reply.from)? {
            Phone::Allowed(_) => {}
            Phone::Gone => {
                over(State::Passed)?;
                return Ok(Stands::Settled);
            }
            Phone::Withheld => return Ok(Stands::Waits),
        }
        // A move under way may be undone, and its request then is open.
        let session = reply.session.trim();
        if self.held_for_move(session).is_some() {
            return Ok(Stands::Waits);
        }
        match self.went_on(session) {
            WentOn::Here => {}
            WentOn::Unsettled => return Ok(Stands::Waits),
            WentOn::To(_) => {
                let done = refuse(RefusalReason::RequestOver)?;
                over(State::Passed)?;
                return Ok(done);
            }
        }
        match self.answers_open(reply) {
            Ok(()) => {}
            Err(Unused::Busy(_)) => return Ok(Stands::Waits),
            Err(Unused::Over) => {
                let done = refuse(RefusalReason::RequestOver)?;
                over(State::Passed)?;
                return Ok(done);
            }
            Err(Unused::Refused(_)) => {
                let done = refuse(RefusalReason::Unreadable)?;
                over(State::Refused)?;
                return Ok(done);
            }
        }
        // One on its way back to the machine it came from may stay after all.
        if self.goes_on_here(&reply.answer.run).is_err() {
            return Ok(Stands::Waits);
        }
        let signed = Signed {
            from: reply.from.to_string(),
            written: reply.written,
        };
        taken.answer_came(&answer, session, &reply.answer.request, &signed)?;
        taken.answer_waits(&answer, reply);
        if !claimed {
            let claim = opened.claim(&reply.id, &reply.from, reply.written)?;
            if claim == Claimed::NoMailbox {
                return Ok(Stands::Waits);
            }
            taken.answer_claimed(&answer)?;
            if stops(claim) {
                taken.answer_goes(&answer, State::Held, State::Passed)?;
                return Ok(Stands::Settled);
            }
        }
        self.answer_at_last(mailbox, taken, reply, &answer)
    }

    /// Uses an answer that is this machine's, where its phone is one of the
    /// account's and other devices may open this machine as it goes.
    fn answer_at_last(
        &self,
        mailbox: &Mailbox,
        taken: &Taken,
        reply: &Reply,
        answer: &str,
    ) -> Result<Stands, String> {
        let label = match mailbox.phone_now(&reply.from)? {
            Phone::Allowed(label) => label,
            Phone::Gone => {
                taken.answer_goes(answer, State::Held, State::Passed)?;
                return Ok(Stands::Settled);
            }
            Phone::Withheld => return Ok(Stands::Waits),
        };
        if !mailbox.is_open() {
            return Ok(Stands::Waits);
        }
        let by = By {
            client: String::new(),
            label,
        };
        let of = &reply.answer;
        let put = Put {
            mark: &of.asked,
            mailed: true,
            opens: false,
        };
        let used = acting(Some(by), || {
            self.use_answer(taken, &of.run, answer, &of.request, given(&of.given), &put)
        });
        Ok(match used {
            Err(Unused::Busy(_)) => Stands::Waits,
            _ => Stands::Settled,
        })
    }

    /// Has an answer its phone took back given to no request, whichever way
    /// it still comes. `None` where nothing is known of it as an answer, and
    /// an error where it was used or that can't be told.
    pub(crate) fn take_back_answer(
        &self,
        taken: &Taken,
        answer: &str,
    ) -> Option<Result<(), String>> {
        let known = match taken.answer(answer) {
            Ok(known) => known?,
            Err(error) => return Some(Err(error)),
        };
        Some(match known.state {
            State::Passed | State::Refused => Ok(()),
            State::Held => taken.answer_goes(answer, State::Held, State::Passed),
            _ => Err("that answer was used already".into()),
        })
    }

    /// The same, for one the account says was asked back.
    pub(crate) fn take_back_answer_mailed(&self, taken: &Taken, id: &Id) {
        let answer = message_id(id);
        if let Some(_hold) = taken.hold_answer(&answer) {
            let _ = self.take_back_answer(taken, &answer);
        }
    }
}
