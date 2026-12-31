//! Window questions live for one run and one showing. Their answers use the
//! permission mailbox, but only the conducting window can perform the work.
use crate::integrated::{Choice, Given, Put, Unused};
use crate::Core;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Start,
    Round,
    Gate,
    Settings,
    Trust,
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub choice: Choice,
    pub label: String,
    pub remembers: Option<String>,
    pub message: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// Only the desktop card's display data. The window retains the action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<Value>,
    pub request: String,
    pub call: String,
    pub session: String,
    pub from: String,
    pub project: String,
    pub prompt: String,
    pub account: Option<String>,
    pub harness: Option<String>,
    pub worktree: bool,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
    #[serde(default, rename = "roundId", skip_serializing_if = "Option::is_none")]
    pub round_id: Option<String>,
    #[serde(default)]
    pub caller: String,
    pub title: String,
    pub fact: String,
    pub line: String,
    pub choices: Vec<Offer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Open {
    #[serde(flatten)]
    pub question: Question,
    pub mark: String,
    #[serde(skip)]
    pub run: String,
    #[serde(skip)]
    pub conductor: String,
}

/// Only the result is needed until the conducting window acknowledges it.
/// Keys name the conductor, call and single showing, in that order.
pub(crate) type Receipts = std::collections::HashMap<(String, String, String), Choice>;

impl Question {
    pub(crate) fn matches_gate(&self, row: &crate::sessions_held::HeldRow) -> bool {
        self.kind == Kind::Folder
            && row.needs_trust
            && !row.terminal
            && row.run.is_none()
            && self.from == row.project
            && self.session == row.token
            && row.trust_gate.as_deref().is_some_and(|gate| {
                self.card.as_ref().and_then(|card| card["gate"].as_str()) == Some(gate)
            })
    }
}
impl Core {
    pub(crate) fn claim_question(
        &self,
        owner: &str,
        call: &str,
        request: Option<&str>,
        received: bool,
    ) -> Value {
        if self.close_questions(|q| {
            q.conductor == owner
                && q.question.call == call
                && request.is_none_or(|r| r == q.question.request)
        }) {
            return json!(true);
        }
        let key = (
            owner.to_owned(),
            call.to_owned(),
            request.unwrap_or_default().to_owned(),
        );
        let mut receipts = self.phone_choices.lock().unwrap();
        // The reply itself can be lost. Keep the winning answer until
        // the page confirms receipt or withdraws its showing.
        let result = if received {
            receipts.remove(&key)
        } else {
            receipts.get(&key).copied()
        };
        match result {
            Some(choice) => json!({"phone": choice}),
            None => json!("missing"),
        }
    }

    /// The window can no longer receive answers to the questions it put.
    pub fn conduct_window_closed(&self) {
        self.close_questions(|_| true);
        self.phone_choices.lock().unwrap().clear();
    }

    pub(crate) fn put_question(
        &self,
        conductor: &str,
        question: Question,
    ) -> Result<Value, String> {
        let mut open = self.questions.lock().unwrap();
        let run = if question.kind == Kind::Folder {
            // The folder gate precedes a run. Address this showing alone.
            format!("folder-{}", question.request)
        } else if let Some(run) = self.live_run(&question.session) {
            run
        } else {
            return Ok(Value::Null);
        };
        if matches!(question.kind, Kind::Settings | Kind::Trust | Kind::Folder)
            != question.card.is_some()
            || question.choices.is_empty()
            || !question.request.starts_with("conduct-")
            || question.choices.iter().any(|o| {
                o.message
                    || !matches!(o.choice, Choice::Allow | Choice::Deny | Choice::AllowAlways)
                    || (o.choice == Choice::AllowAlways
                        && (question.kind != Kind::Start || o.remembers.is_none()))
            })
        {
            return Err("invalid conduct question".into());
        }
        if open
            .iter()
            .any(|q| q.question.request == question.request || q.question.call == question.call)
        {
            return Err("already asking".into());
        }
        if question.card.is_none() {
            if let Some(host) = &self.integrated.notifications {
                let _ = host.conduct(&run, &question.session, &question.request, &question.line);
            }
        }
        open.push(Open {
            question,
            run,
            conductor: conductor.into(),
            mark: uuid::Uuid::new_v4().simple().to_string(),
        });
        drop(open);
        self.tell_sessions_held();
        Ok(json!(true))
    }

    pub(crate) fn close_questions(&self, matches: impl Fn(&Open) -> bool) -> bool {
        let mut open = self.questions.lock().unwrap();
        let before = open.len();
        open.retain(|q| {
            if !matches(q) {
                return true;
            }
            if let Some(host) = &self.integrated.notifications {
                let _ = host.resolve(&q.question.session, Some(&q.question.request));
            }
            false
        });
        let changed = open.len() != before;
        drop(open);
        if changed {
            self.tell_sessions_held()
        }
        changed
    }

    /// The sheet settled this showing. A waiver grants no permission to
    /// start another session. Keep the receipt just as for a card answer.
    pub(crate) fn finish_gate_question(
        &self,
        lead: &str,
        gate: i64,
        round: &str,
        waived: bool,
    ) -> bool {
        let mut open = self.questions.lock().unwrap();
        let mut taken = Vec::new();
        open.retain(|q| {
            let ask = &q.question;
            if ask.kind == Kind::Gate
                && ask.session == lead
                && ask.gate == Some(gate)
                && ask.round_id.as_deref() == Some(round)
            {
                taken.push(q.clone());
                false
            } else {
                true
            }
        });
        let choice = if waived { Choice::Deny } else { Choice::Allow };
        for q in &taken {
            self.keep_choice(q, choice);
        }
        drop(open);
        let answered = !taken.is_empty();
        for q in taken {
            self.publish_choice(q, choice);
        }
        answered
    }

    fn keep_choice(&self, q: &Open, choice: Choice) {
        self.phone_choices.lock().unwrap().insert(
            (
                q.conductor.clone(),
                q.question.call.clone(),
                q.question.request.clone(),
            ),
            choice,
        );
    }

    fn publish_choice(&self, q: Open, choice: Choice) {
        let request = &q.question.request;
        if let Some(host) = &self.integrated.notifications {
            let _ = host.resolve(&q.question.session, Some(request));
        }
        self.sink.emit(
            crate::hub::CONDUCT_ASKING,
            json!({
                "id": q.question.call, "conductor": q.conductor, "session": q.question.session,
                "asking": false, "request": request, "choice": choice
            }),
        );
        self.tell_sessions_held();
    }

    pub(crate) fn conduct_choice(
        &self,
        run: &str,
        request: &str,
        given: &Given,
        put: &Put,
        take: bool,
    ) -> Result<(), Unused> {
        let mut open = self.questions.lock().unwrap();
        let at = open
            .iter()
            .position(|q| q.run == run && q.question.request == request && q.mark == put.mark)
            .ok_or(Unused::Over)?;
        let q = &open[at];
        if q.question.kind == Kind::Folder {
            if !self
                .held_rows()
                .iter()
                .any(|row| q.question.matches_gate(row))
            {
                return Err(Unused::Over);
            }
        } else if self.live_run(&q.question.session).as_deref() != Some(run) {
            return Err(Unused::Over);
        }
        let Given::Choice(choice, None) = given else {
            return Err(Unused::Refused("expected one choice".into()));
        };
        if !q.question.choices.iter().any(|o| o.choice == *choice) {
            return Err(Unused::Refused(
                "that choice was not offered for this request".into(),
            ));
        }
        if take {
            self.goes_on_here(run).map_err(Unused::Busy)?;
            let q = open.remove(at);
            self.keep_choice(&q, *choice);
            drop(open);
            self.publish_choice(q, *choice);
        }
        Ok(())
    }
}
