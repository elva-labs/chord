//! Only a run launched here can introduce a wait. Window rows supply
//! names and conversation bindings, never the decision to notify.
use super::*;
use crate::integrated::{Event, MessageSender, MessageState};
use crate::sessions_held::HeldRow;
use std::time::SystemTime;

enum Author {
    User,
    Session(String),
}

pub(super) struct Run {
    session: Session,
    conversation: Option<String>,
    terminal: bool,
    user: bool,
    messages: HashMap<String, Author>,
    owner: Option<String>,
    terminal_request: Option<String>,
    since: Option<SystemTime>,
    closing: Option<(SystemTime, String)>,
}

impl Run {
    /// A queued message can be withdrawn or dropped. Its author only
    /// matters when the harness actually takes it.
    fn taken(&mut self, message: &str) {
        match self.messages.remove(message) {
            Some(Author::User) => self.user = true,
            Some(Author::Session(token)) => self.owner = Some(token),
            None => (),
        }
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
        self.idle_stops.lock().unwrap().remove(token);
        runs.insert(
            id.into(),
            Run {
                session,
                conversation: conversation.map(str::to_owned),
                terminal,
                user: false,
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

    /// Release the run without completing a turn or resolving a kept question.
    pub(crate) fn stopped(&self, id: &str, idle: bool) {
        let mut runs = self.runs.lock().unwrap();
        if let Some(run) = runs.remove(id).filter(|_| idle) {
            self.idle_stops.lock().unwrap().insert(run.session.token);
        }
    }

    pub(crate) fn integrated(&self, id: &str, event: &Event) -> Result<()> {
        let mut runs = self.runs.lock().unwrap();
        let Some(run) = runs.get_mut(id) else {
            return Ok(());
        };
        let token = &run.session.token;
        match event {
            Event::Ready { session_id, .. } => run.conversation = Some(session_id.clone()),
            Event::Message {
                message,
                sender,
                state,
                ..
            } => match state {
                MessageState::Sent | MessageState::Queued => {
                    if let Some(Some(MessageSender::Session { token, .. })) = sender {
                        run.messages
                            .insert(message.clone(), Author::Session(token.clone()));
                    } else if !matches!(sender, Some(Some(_))) {
                        if run.since.is_some() {
                            run.since = Some(SystemTime::now());
                        }
                        run.messages.insert(message.clone(), Author::User);
                    }
                }
                MessageState::Taken => run.taken(message),
                _ => {
                    run.messages.remove(message);
                }
            },
            Event::TurnStarted { messages } => {
                run.since = Some(SystemTime::now());
                run.closing = None;
                self.resolve(token, Some(""))?;
                for message in messages {
                    run.taken(message);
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
                        return Ok(());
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
                    run.user = true;
                    run.since = run.since.map(|_| SystemTime::now());
                }
                self.resolve(token, Some(request))?;
            }
            Event::TurnEnded { outcome, .. } => {
                if !matches!(outcome, crate::integrated::Outcome::Done) {
                    run.since = None;
                }
                self.finish(run)?
            }
            Event::Ended { .. } => {
                self.resolve(token, None)?;
                runs.remove(id);
            }
            _ => (),
        }
        Ok(())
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

    fn finish(&self, run: &mut Run) -> Result<()> {
        run.terminal_request = None;
        let since = run.since.take();
        let delegated = run.owner.take().is_some() || run.session.starter.is_some();
        if std::mem::take(&mut run.user) && !delegated {
            if self.enabled() {
                if let Ok(Some(state)) = crate::run::state_at_once(&self.home, &run.session.token) {
                    if let Some(line) = state.approval_wait().filter(|_| {
                        crate::settings::agents_on(&crate::adapter::Registry::default(), &self.home)
                    }) {
                        return self.approval(&run.session, line);
                    }
                }
            }
            let presentation = since.and_then(|since| {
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
                kind: NotificationKind::Finished,
                request: String::new(),
                text: None,
            })
        } else {
            self.write(|tx| Self::end_turn(tx, &run.session.token))
        }
    }

    pub(crate) fn terminal(&self, event: &str, payload: &serde_json::Value) -> Result<()> {
        let mut runs = self.runs.lock().unwrap();
        if event == crate::pty::SESSION_ENDED {
            if let Some(run) = payload["id"].as_str().and_then(|id| runs.remove(id)) {
                self.resolve(&run.session.token, None)?;
            }
            return Ok(());
        }
        if event == crate::api::SESSION_IDENTIFIED {
            if let Some(run) = payload["ptyId"].as_str().and_then(|id| runs.get_mut(id)) {
                run.conversation = payload["sessionId"].as_str().map(str::to_owned);
            }
            return Ok(());
        }
        let Some(session) = payload["sessionId"].as_str() else {
            return Ok(());
        };
        let Some(run) = runs
            .values_mut()
            .find(|r| r.terminal && r.conversation.as_deref() == Some(session))
        else {
            return Ok(());
        };
        match payload["kind"].as_str() {
            Some("prompt") => {
                self.resolve(&run.session.token, None)?;
                run.terminal_request = None;
                run.user = true;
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
            Some("stop" | "failed" | "idle") if run.user || run.terminal_request.is_some() => {
                self.finish(run)?
            }
            Some("delegated") => {
                run.user = false;
                self.resolve(&run.session.token, None)?;
            }
            _ => (),
        }
        Ok(())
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
            let mut query =
                db.prepare("SELECT token,0 FROM turns UNION SELECT session,1 FROM waits")?;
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
        let mut turns = db.prepare("SELECT last,seen FROM turns WHERE token=?")?;
        let mut asks = db.prepare(
            "SELECT request,seen FROM waits
             WHERE (conversation=?1 OR session=?1) AND turn IS NULL ORDER BY rowid",
        )?;
        for row in rows {
            row.requests.clear();
            row.seen_requests.clear();
            row.event_turn = None;
            row.seen_event_turn = None;
            if let Some((last, seen)) = turns
                .query_map([&row.token], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
                })?
                .next()
                .transpose()?
            {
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
