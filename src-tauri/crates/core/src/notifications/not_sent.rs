//! That a message a phone sent goes to no agent, which its phone is told
//! where it is not connected to hear it. It is no wait: it goes on standing
//! once its session is gone, and nothing on this machine answers it.
use super::*;
use crate::taken::Row;
use chord_link::account_inbox::{NotSent, Why};
use std::time::Duration;

pub(super) struct Unsent {
    pub(super) check_input: bool,
    expires: u64,
    from: Id,
    message: Id,
    session: String,
    /// The folder of its session's project, where the session runs here.
    path: Option<String>,
    why: Why,
}

impl Unsent {
    pub(super) fn left(&self, now: u64) -> Duration {
        Duration::from_millis(self.expires.saturating_sub(now))
    }
}

impl Account {
    fn wants_not_sent(&self, unsent: &Unsent) -> bool {
        let host = self.host.to_string();
        let mut phones = self.phones.iter();
        let Some(phone) = phones.find(|phone| phone.phone == Some(unsent.from)) else {
            return false;
        };
        let off = phone.projects.get(&host).filter(|off| !off.is_empty());
        let muted = || {
            let ids = (self.projects)(unsent.path.as_deref()?)?;
            Some(ids.iter().any(|id| off.is_some_and(|off| off.contains(id))))
        };
        phone.on && !phone.machines.contains(&host) && (off.is_none() || muted() != Some(true))
    }
}

impl Host {
    /// The message `message` of the phone `from` goes to no agent.
    pub(crate) fn not_sent(&self, from: &Id, message: &Id, session: &str, why: Why) {
        if session.len() > NOTIFICATION_TOKEN_BYTES || session.chars().any(char::is_control) {
            return;
        }
        let path = self.project_of(session);
        let mut quiet = self.quiet.lock().unwrap();
        if self.account.lock().unwrap().is_none() && !quiet.discovering {
            return;
        }
        let unsent = Unsent {
            check_input: quiet.idle.is_some(),
            expires: self.now() + 3_600_000,
            from: *from,
            message: *message,
            session: session.into(),
            path,
            why,
        };
        quiet.not_sent.push(unsent);
        drop(quiet);
        if let Err(error) = self.wake_pending() {
            eprintln!("chord: a phone is not told of a message yet: {error}");
        }
    }

    pub(crate) fn row_not_sent(&self, row: &Row, why: Why) {
        if let Some((from, message)) = row.by_phone() {
            self.not_sent(&from, &message, &row.session, why);
        }
    }

    /// Queues what waits, unless the user is at this machine.
    pub(super) fn flush_not_sent(
        &self,
        quiet: &mut Quiet,
        activity: Option<bool>,
        now: u64,
    ) -> Result<()> {
        quiet.not_sent.retain(|one| one.expires > now);
        let account = self.account.lock().unwrap().clone();
        let mut index = 0;
        while let Some(one) = quiet.not_sent.get_mut(index) {
            if one.check_input {
                match activity {
                    // It came after the input was read.
                    None => break,
                    Some(true) => {
                        quiet.not_sent.remove(index);
                        continue;
                    }
                    Some(false) => one.check_input = false,
                }
            }
            let Some(account) = &account else {
                index += 1;
                continue;
            };
            if account.wants_not_sent(one) {
                let not_sent = NotSent {
                    message: one.message,
                    host: account.host,
                    session: one.session.clone(),
                    why: one.why,
                };
                let content = not_sent.content(now / 1000);
                self.write(|tx| {
                    let id = outbox::new_id()?;
                    self.enqueue(tx, account, id, &content, now)
                })?;
            }
            quiet.not_sent.remove(index);
        }
        Ok(())
    }
}

#[cfg(test)]
impl Host {
    /// Has what is told kept here, as while the account is not read yet.
    pub(crate) fn keeps_not_sent(&self) {
        self.quiet.lock().unwrap().discovering = true;
    }

    /// The messages told of, each with its phone, its session and why.
    pub(crate) fn told_not_sent(&self) -> Vec<(Id, Id, String, Why)> {
        let quiet = self.quiet.lock().unwrap();
        let told = quiet.not_sent.iter();
        told.map(|one| (one.from, one.message, one.session.clone(), one.why))
            .collect()
    }
}
