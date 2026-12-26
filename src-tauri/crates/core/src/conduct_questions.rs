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

impl Core {
    /// The window can no longer receive answers to the questions it put.
    pub fn conduct_window_closed(&self) {
        self.close_questions(|_| true);
    }

    pub(crate) fn put_question(
        &self,
        conductor: &str,
        question: Question,
    ) -> Result<Value, String> {
        let mut open = self.questions.lock().unwrap();
        let Some(run) = self.live_run(&question.session) else {
            return Ok(Value::Null);
        };
        if !question.request.starts_with("conduct-")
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
        if let Some(host) = &self.integrated.notifications {
            let _ = host.conduct(&run, &question.session, &question.request, &question.line);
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
        if self.live_run(&q.question.session).as_deref() != Some(run) {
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
            let q = open.remove(at);
            drop(open);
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
        Ok(())
    }
}
