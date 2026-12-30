//! Only a run launched here can introduce a wait. Window rows supply
//! names and conversation bindings, never the decision to notify.
use super::*;
use crate::activity::Author;
use crate::integrated::{CommandState, Event, MessageSender, MessageState, Outcome};
use crate::needs_user;
use crate::sessions_held::HeldRow;
use chord_link::wait_line::WaitLine;
use std::time::SystemTime;

/// A turn can take input from more than one writer.
#[derive(Default)]
struct Turn {
    user: bool,
    wrote: bool,
    session: bool,
    other: bool,
    terminal_prompt: bool,
}

impl Turn {
    fn session_only(&self) -> bool {
        self.session && !self.user && !self.wrote && !self.other
    }
}

#[derive(PartialEq)]
enum Input {
    Submitted,
    Taken,
    Card,
}

pub(super) struct Run {
    session: Session,
    conversation: Option<String>,
    terminal: bool,
    turn: Turn,
    submitted: std::collections::VecDeque<Author>,
    messages: HashMap<String, (Author, Option<String>)>,
    owner: Option<String>,
    terminal_request: Option<String>,
    since: Option<SystemTime>,
    closing: Option<(SystemTime, String)>,
}

impl Run {
    /// Only words from the user settle a standing question. A card
    /// answer participates in the turn but settles only its pending line.
    fn input(&mut self, host: &Host, author: Author, input: Input) -> Result<bool> {
        if author == Author::User {
            if input != Input::Submitted {
                self.turn.user = true;
            }
            if input == Input::Card {
                needs_user::discard(&host.home, &self.session.token);
                return Ok(false);
            }
            host.wrote(&self.session.token)?;
            if self.since.is_some() || self.turn.terminal_prompt {
                self.turn.wrote = true;
                self.since = self.since.map(|_| SystemTime::now());
            }
            return Ok(true);
        }
        if input == Input::Taken {
            if author == Author::Session {
                self.turn.session = true;
            } else {
                self.turn.other = true;
            }
        }
        Ok(false)
    }

    fn taken(&mut self, message: &str, host: &Host) -> Result<bool> {
        let Some((author, owner)) = self.messages.remove(message) else {
            return Ok(false);
        };
        if owner.is_some() {
            self.owner = owner;
        }
        self.input(host, author, Input::Taken)
    }

    fn destination(&self) -> Session {
        let mut session = self.session.clone();
        if self.owner.is_some() {
            session.starter.clone_from(&self.owner);
        }
        session
    }
}

impl Host {
    pub(crate) fn conduct(&self, id: &str, token: &str, request: &str, line: &str) -> Result<()> {
        let mut runs = self.runs.lock().unwrap();
        let Some(run) = runs
            .get_mut(id)
            .filter(|r| !r.terminal && r.session.token == token)
        else {
            return Ok(());
        };
        let mut session = run.session.clone();
        session.starter = None;
        self.wait(Wait {
            session,
            kind: NotificationKind::Permission,
            request: request.into(),
            text: Some(line.into()),
            presentation: None,
        })
    }

    /// The folder of the project the session `token` runs in here.
    pub(super) fn project_of(&self, token: &str) -> Option<String> {
        let runs = self.runs.lock().unwrap();
        let run = runs.values().find(|run| run.session.token == token);
        run.map(|run| run.session.project.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start(
        &self,
        id: &str,
        token: &str,
        project: &str,
        title: Option<&str>,
        starter: Option<&str>,
        conversation: Option<&str>,
        terminal: bool,
        harness: &str,
    ) {
        if token.is_empty()
            || !matches!(
                crate::remote_path::route(project),
                crate::remote_path::Route::Local(_)
            )
        {
            return;
        }
        let mut runs = self.runs.lock().unwrap();
        let starter = starter.filter(|s| !s.is_empty()).map(|parent| {
            runs.values()
                .find(|r| r.conversation.as_deref() == Some(parent))
                .map(|r| r.session.token.clone())
                .unwrap_or_else(|| parent.to_string())
        });
        if Path::new(project) == self.chats {
            let _ = self.remember_chat(token);
        }
        let session = Session {
            token: token.into(),
            project: project.into(),
            harness: harness.into(),
            title: title.unwrap_or_default().into(),
            starter,
        };
        needs_user::discard(&self.home, token);
        self.idle_stops.lock().unwrap().remove(token);
        runs.insert(
            id.into(),
            Run {
                session,
                conversation: conversation.map(str::to_owned),
                terminal,
                turn: Turn::default(),
                submitted: Default::default(),
                messages: HashMap::new(),
                owner: None,
                terminal_request: None,
                since: None,
                closing: None,
            },
        );
    }

    pub(crate) fn names(&self, rows: &[HeldRow]) {
        let mut runs = self.runs.lock().unwrap();
        for row in rows {
            for run in runs
                .values_mut()
                .filter(|r| r.session.token == row.token && r.session.project == row.project)
            {
                run.session.title = row.title.clone().unwrap_or_default();
                if row.conversation.is_some() {
                    run.conversation.clone_from(&row.conversation);
                }
                // An outside caller has no Chord conversation to notify.
                if let Some(starter) = row.starter.as_ref().filter(|s| !s.is_empty()) {
                    run.session.starter = Some(starter.clone());
                }
            }
        }
    }

    /// The turn visible at a snapshot's position in the event stream.
    pub(crate) fn turn_question(&self, id: &str) -> Option<WaitLine> {
        let runs = self.runs.lock().unwrap();
        self.question_for(&runs.get(id)?.session.token)
    }

    /// A reconnect can find a question after its run has stopped.
    pub(crate) fn questions(&self) -> Result<BTreeMap<String, String>> {
        let db = self.db.lock().unwrap();
        let mut query = db.prepare(
            "SELECT session,question FROM waits WHERE question IS NOT NULL
                        AND session NOT IN (SELECT token FROM chat_tokens)",
        )?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    fn question_for(&self, token: &str) -> Option<WaitLine> {
        let line: String = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT question FROM waits WHERE session=? AND question IS NOT NULL",
                [token],
                |row| row.get(0),
            )
            .ok()?;
        WaitLine::of(&line)
    }

    /// A launch prompt goes on the command line, without a pty write.
    pub(crate) fn initial_prompt(&self, id: &str, author: Author) {
        if let Some(run) = self.runs.lock().unwrap().get_mut(id) {
            run.submitted.push_back(author);
        }
    }

    /// Serialize Enter with prompt reports. A failed write must not
    /// change the author of the next prompt. User commands can have no hook.
    pub(crate) fn terminal_input(
        &self,
        id: &str,
        author: Author,
        write: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut runs = self.runs.lock().unwrap();
        write()?;
        if let Some(run) = runs.get_mut(id).filter(|r| r.terminal) {
            if author == Author::User {
                run.submitted.clear();
                let _ = run.input(self, author, Input::Submitted);
            } else {
                run.submitted.push_back(author);
            }
        }
        Ok(())
    }

    fn wrote(&self, token: &str) -> Result<()> {
        needs_user::discard(&self.home, token);
        if self.question_for(token).is_some() {
            self.resolve(token, Some(""))?;
        }
        Ok(())
    }

    /// An explicit stop settles a turn question. An idle shutdown keeps it.
    pub(crate) fn stopped(&self, id: &str, idle: bool, requested: bool) {
        let mut runs = self.runs.lock().unwrap();
        if let Some(run) = runs.remove(id) {
            let token = run.session.token;
            needs_user::discard(&self.home, &token);
            if requested {
                let _ = self.resolve(&token, Some(""));
            }
            if idle {
                self.idle_stops.lock().unwrap().insert(token);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn integrated(&self, id: &str, event: &Event) -> Result<Option<WaitLine>> {
        self.integrated_event(id, event, &mut None)
    }

    pub(crate) fn integrated_event(
        &self,
        id: &str,
        event: &Event,
        settles: &mut Option<bool>,
    ) -> Result<Option<WaitLine>> {
        let mut runs = self.runs.lock().unwrap();
        let Some(run) = runs.get_mut(id) else {
            return Ok(None);
        };
        let token = &run.session.token;
        match event {
            Event::Ready { session_id, .. } => run.conversation = Some(session_id.clone()),
            Event::Message {
                message,
                author,
                sender,
                state,
                ..
            } => match state {
                MessageState::Sent | MessageState::Queued => {
                    let sender = sender.as_ref().and_then(Option::as_ref);
                    let author = author.unwrap_or_else(|| Author::of(sender));
                    let owner = match sender {
                        Some(MessageSender::Session { token, .. }) => Some(token.clone()),
                        _ => None,
                    };
                    *settles = Some(run.input(self, author, Input::Submitted)?);
                    run.messages.insert(message.clone(), (author, owner));
                }
                MessageState::Taken => *settles = Some(run.taken(message, self)?),
                _ => {
                    run.messages.remove(message);
                }
            },
            Event::Command {
                state: CommandState::Queued | CommandState::Running,
                ..
            } => *settles = Some(run.input(self, Author::User, Input::Submitted)?),
            Event::TurnStarted { messages } => {
                run.since = Some(SystemTime::now());
                run.closing = None;
                let mut wrote = false;
                for message in messages {
                    wrote |= run.taken(message, self)?;
                }
                *settles = Some(wrote);
                // A background task can start a turn without an answer.
                let token = &run.session.token;
                if self.question_for(token).is_none() {
                    self.resolve(token, Some(""))?;
                }
            }
            Event::Text {
                parent: None,
                text,
                done: true,
                ..
            } if !text.trim().is_empty() => {
                run.closing = Some((
                    SystemTime::now(),
                    if text.len() > 2048 {
                        format!("…{}", &text[text.ceil_char_boundary(text.len() - 2045)..])
                    } else {
                        text.clone()
                    },
                ));
            }
            Event::PermissionAsked {
                request,
                before_restart: false,
                ..
            }
            | Event::QuestionAsked {
                request,
                before_restart: false,
                ..
            } if !request.is_empty() => {
                let kind = if matches!(event, Event::QuestionAsked { .. }) {
                    if run.session.starter.is_some() || run.owner.is_some() {
                        return Ok(None);
                    }
                    NotificationKind::Question
                } else {
                    NotificationKind::Permission
                };
                let text = crate::wait_words::line(event, None, false, Some(&run.session.project))
                    .map(|line| line.as_str().to_string());
                let mut presentation = None;
                if let Event::QuestionAsked {
                    mark, parent: None, ..
                } = event
                {
                    presentation = run.since.and_then(|since| {
                        crate::presentations::recent(&self.home, token, since, SystemTime::now())
                            .map(|(_, shown)| shown)
                    });
                    if let Some(shown) = &mut presentation {
                        shown["run"] = id.into();
                        shown["instance"] = serde_json::json!(self.instance.get());
                        shown["mark"] = serde_json::json!(mark);
                        shown["asked"] = serde_json::json!(event);
                    }
                }
                self.wait(Wait {
                    presentation,
                    session: run.destination(),
                    kind,
                    request: request.clone(),
                    text,
                })?;
            }
            Event::Answered { request, .. } | Event::Withdrawn { request } => {
                if matches!(event, Event::Answered { .. }) {
                    run.input(self, Author::User, Input::Card)?;
                    run.since = run.since.map(|_| SystemTime::now());
                }
                self.resolve(&run.session.token, Some(request))?;
            }
            Event::TurnEnded { outcome, .. } => {
                return self.finish(run, *outcome);
            }
            Event::Ended { .. } => {
                needs_user::discard(&self.home, token);
                self.resolve(token, None)?;
                runs.remove(id);
            }
            _ => (),
        }
        Ok(None)
    }

    fn approval(&self, session: &Session, text: String) -> Result<()> {
        let open: bool = self.db.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM waits WHERE session=? AND turn IS NULL)",
            [&session.token],
            |row| row.get(0),
        )?;
        if open {
            return Ok(());
        }
        self.resolve(&session.token, Some(""))?;
        self.wait(Wait {
            session: session.clone(),
            kind: NotificationKind::Permission,
            request: format!("team-approval-{}", uuid::Uuid::new_v4()),
            text: Some(text),
            presentation: None,
        })
    }

    /// A lead may already be idle when its reviewer finishes. Keep one
    /// request until all approvals that wait for the user are settled.
    pub(crate) fn team_approvals(&self, rows: &[HeldRow]) -> Result<()> {
        let runs = self.runs.lock().unwrap();
        let pending = {
            let db = self.db.lock().unwrap();
            let mut query = db.prepare(
                "SELECT session,request FROM waits WHERE request GLOB 'team-approval-*'",
            )?;
            let found = query.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            found.collect::<Result<HashMap<_, _>>>()?
        };
        for row in rows {
            let waiting = row
                .team_run
                .as_ref()
                .is_some_and(|team| team.lead == row.token && !team.waiting.is_empty());
            if let Some(request) = pending.get(&row.token) {
                if !waiting {
                    self.resolve(&row.token, Some(request))?;
                }
            } else if waiting
                && row.running != Some(true)
                && row.conduct.is_empty()
                && self.enabled()
            {
                if let Some(run) = row
                    .run
                    .as_ref()
                    .and_then(|id| runs.get(id))
                    .filter(|r| r.session.token == row.token && r.session.starter.is_none())
                {
                    if let Some(line) = &row.waits_for {
                        self.approval(&run.session, line.as_str().to_owned())?;
                    }
                }
            }
        }
        Ok(())
    }

    fn finish(&self, run: &mut Run, outcome: Outcome) -> Result<Option<WaitLine>> {
        let statement = needs_user::take(&self.home, &run.session.token);
        // A stop can follow a background task without a prompt, or repeat
        // a turn end already reported by the harness.
        if run.terminal
            && !run.turn.terminal_prompt
            && run.terminal_request.is_none()
            && statement.is_none()
        {
            return Ok(None);
        }
        let done = outcome == Outcome::Done;
        let cancelled = outcome == Outcome::Interrupted && statement.is_some();
        let turn = std::mem::take(&mut run.turn);
        let child = run.session.starter.is_some();
        let suppressed = done && statement.is_some() && turn.session_only();
        let question = statement.filter(|_| done && (child || !turn.session_only()));
        run.terminal_request = None;
        let since = run.since.take().filter(|_| done);
        // Finished alerts follow the harness's normal turn rules. Any
        // reported terminal prompt starts one, including a task completion.
        let delegated = run.owner.take().is_some();
        let finished = turn.terminal_prompt || (turn.user && !delegated);
        if (finished || question.is_some()) && !child && !cancelled && !suppressed {
            if self.enabled() || question.is_some() {
                if let Ok(Some(state)) = crate::run::state_at_once(&self.home, &run.session.token) {
                    if let Some(line) = state.approval_wait().filter(|_| {
                        crate::settings::agents_on(&crate::adapter::Registry::default(), &self.home)
                    }) {
                        self.approval(&run.session, line)?;
                        return Ok(None);
                    }
                }
            }
            let presentation = since.filter(|_| question.is_none()).and_then(|since| {
                let (presented, mut shown) = crate::presentations::recent(
                    &self.home,
                    &run.session.token,
                    since,
                    SystemTime::now(),
                )?;
                if let Some((_, closing)) = run.closing.take().filter(|(at, _)| *at >= presented) {
                    shown["closing"] = closing.into();
                }
                shown["finishedAt"] = serde_json::json!(SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis());
                Some(shown)
            });
            self.wait(Wait {
                presentation,
                session: run.session.clone(),
                kind: if question.is_some() {
                    NotificationKind::Question
                } else {
                    NotificationKind::Finished
                },
                request: String::new(),
                text: question.as_ref().map(|line| line.as_str().to_owned()),
            })?;
        } else if self.question_for(&run.session.token).is_none() {
            self.write(|tx| Self::end_turn(tx, &run.session.token))?;
        }
        Ok(question)
    }

    #[cfg(test)]
    pub(crate) fn terminal(
        &self,
        event: &str,
        payload: &serde_json::Value,
    ) -> Result<Option<WaitLine>> {
        self.terminal_event(event, &mut payload.clone())
    }

    pub(crate) fn terminal_event(
        &self,
        event: &str,
        payload: &mut serde_json::Value,
    ) -> Result<Option<WaitLine>> {
        let mut runs = self.runs.lock().unwrap();
        if event == crate::pty::SESSION_ENDED {
            if let Some(run) = payload["id"].as_str().and_then(|id| runs.remove(id)) {
                needs_user::discard(&self.home, &run.session.token);
                self.resolve(&run.session.token, None)?;
            }
            return Ok(None);
        }
        if event == crate::api::SESSION_IDENTIFIED {
            if let Some(run) = payload["ptyId"].as_str().and_then(|id| runs.get_mut(id)) {
                run.conversation = payload["sessionId"].as_str().map(str::to_owned);
            }
            return Ok(None);
        }
        let Some(session) = payload["sessionId"].as_str() else {
            return Ok(None);
        };
        let Some(run) = runs
            .values_mut()
            .find(|r| r.terminal && r.conversation.as_deref() == Some(session))
        else {
            return Ok(None);
        };
        match payload["kind"].as_str() {
            Some("prompt") => {
                let author = if payload["automatic"] == true {
                    Author::Harness
                } else {
                    run.submitted
                        .pop_front()
                        .or_else(|| serde_json::from_value(payload["author"].clone()).ok())
                        .unwrap_or_default()
                };
                payload["author"] = serde_json::json!(author);
                // A new prompt can be the only report of an interruption.
                needs_user::discard(&self.home, &run.session.token);
                run.turn = Turn {
                    terminal_prompt: true,
                    ..Default::default()
                };
                payload["settlesQuestion"] = run.input(self, author, Input::Taken)?.into();
                if let Some(request) = run.terminal_request.take() {
                    self.resolve(&run.session.token, Some(&request))?;
                }
                if self.question_for(&run.session.token).is_none() {
                    self.resolve(&run.session.token, Some(""))?;
                }
            }
            Some("permission") if run.terminal_request.is_none() => {
                let request = uuid::Uuid::new_v4().to_string();
                self.wait(Wait {
                    session: run.session.clone(),
                    presentation: None,
                    kind: NotificationKind::Permission,
                    request: request.clone(),
                    text: None,
                })?;
                run.terminal_request = Some(request);
            }
            Some("stop" | "failed" | "idle") => {
                let outcome = match payload["kind"].as_str() {
                    Some("failed") => Outcome::Failed,
                    Some("stop") if payload["cut"] != true => Outcome::Done,
                    _ => Outcome::Interrupted,
                };
                return self.finish(run, outcome);
            }
            Some("delegated") => {
                run.turn = Turn::default();
                needs_user::discard(&self.home, &run.session.token);
                if self.question_for(&run.session.token).is_none() {
                    self.resolve(&run.session.token, None)?;
                }
            }
            _ => (),
        }
        Ok(None)
    }

    /// The window supplies its complete inventory. Runs can start before
    /// the first row naming them arrives.
    pub(crate) fn reconcile(&self, rows: &[HeldRow]) -> Result<()> {
        self.prune(rows)?;
        if self.inventory.set(()).is_ok() {
            if let Some(worker) = self.sender.get() {
                worker.unpark()
            }
        }
        Ok(())
    }

    fn prune(&self, rows: &[HeldRow]) -> Result<()> {
        let runs = self.runs.lock().unwrap();
        let chats: std::collections::HashSet<_> = rows
            .iter()
            .filter(|row| Path::new(&row.project) == self.chats)
            .map(|row| row.token.clone())
            .chain(
                runs.values()
                    .filter(|r| Path::new(&r.session.project) == self.chats)
                    .map(|r| r.session.token.clone()),
            )
            .collect();
        // An older host may have queued a create. Retire that event before
        // delivery starts, without changing the desktop's outstanding wait.
        if self.inventory.get().is_none() && !chats.is_empty() {
            self.write(|tx| {
                let mut query =
                    tx.prepare("SELECT event FROM waits WHERE session=? AND event IS NOT NULL")?;
                for token in &chats {
                    for id in query.query_map([token], |row| row.get::<_, String>(0))? {
                        outbox::advance(tx, &id?, true)?;
                    }
                }
                Ok(())
            })?;
        }
        for token in chats {
            self.remember_chat(&token)?;
        }
        let held: std::collections::HashSet<_> = rows
            .iter()
            .map(|r| r.token.as_str())
            .chain(runs.values().map(|r| r.session.token.as_str()))
            .collect();
        let mut idle = self.idle_stops.lock().unwrap();
        idle.retain(|token| held.contains(token.as_str()));
        let live: std::collections::HashSet<_> = rows
            .iter()
            .filter(|r| r.run.is_some() || r.waits.is_some() || idle.contains(&r.token))
            .map(|r| r.token.as_str())
            .chain(runs.values().map(|r| r.session.token.as_str()))
            .collect();
        let gone = {
            let db = self.db.lock().unwrap();
            let mut query = db.prepare(
                "SELECT token,0 FROM turns UNION SELECT session,question IS NULL FROM waits",
            )?;
            let tokens = query
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))?
                .collect::<Result<Vec<_>>>()?;
            tokens
                .into_iter()
                .filter(|(t, wait)| {
                    if *wait {
                        !live.contains(t.as_str())
                    } else {
                        !held.contains(t.as_str())
                    }
                })
                .map(|(token, _)| token)
                .collect::<Vec<_>>()
        };
        if gone.is_empty() {
            return Ok(());
        }
        let mut quiet = self.quiet.lock().unwrap();
        self.write(|tx| {
            for token in &gone {
                Self::end(tx, token, None)?;
                if !held.contains(token.as_str()) {
                    tx.execute("DELETE FROM turns WHERE token=?", [token])?;
                }
            }
            Ok(())
        })?;
        quiet
            .pending
            .retain(|p| !gone.contains(&p.wait.session.token));
        Ok(())
    }

    pub(crate) fn annotate(&self, rows: &mut [HeldRow]) -> Result<()> {
        let db = self.db.lock().unwrap();
        let mut turns = db.prepare(
            "SELECT last,turns.seen,question FROM turns LEFT JOIN waits
              ON waits.session=turns.token AND waits.question IS NOT NULL WHERE token=?",
        )?;
        let mut asks = db.prepare(
            "SELECT request,seen FROM waits
             WHERE (conversation=?1 OR session=?1) AND turn IS NULL ORDER BY rowid",
        )?;
        for row in rows {
            row.requests.clear();
            row.seen_requests.clear();
            row.event_turn = None;
            row.seen_event_turn = None;
            if let Some((last, seen, question)) = turns
                .query_map([&row.token], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                })?
                .next()
                .transpose()?
            {
                if row.waits.is_none() {
                    if let Some(line) = question.as_deref().and_then(WaitLine::of) {
                        row.waits = Some(crate::sessions_held::Waits::Question);
                        row.waits_for = Some(line);
                    }
                }
                row.event_turn = Some(last as u64);
                row.seen_event_turn = (seen > 0).then_some(seen as u64);
            }
            for ask in asks.query_map([&row.token], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
            })? {
                let (request, seen) = ask?;
                if seen {
                    row.seen_requests.push(request.clone());
                }
                row.requests.push(request);
            }
        }
        Ok(())
    }
}
