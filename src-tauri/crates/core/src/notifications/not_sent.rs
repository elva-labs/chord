//! That a message a phone sent goes to no agent, which its phone is told
//! where it is not connected to hear it. It is no wait: it goes on standing
//! once its session is gone, and nothing on this machine answers it.
use super::*;
use crate::taken::Row;
use chord_link::account_inbox::{NotSent, Why};
use std::time::Duration;

/// How long a phone is still told that its message goes to no agent.
pub(crate) const NOT_SENT_MS: u64 = 3_600_000;

pub(super) struct Unsent {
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
        self.tell_not_sent((from, message), session, why, self.now() + NOT_SENT_MS);
    }

    /// Takes what is still to be told from `taken`, and says there when it is
    /// told.
    pub(crate) fn tells_of(&self, taken: &Arc<crate::taken::Taken>) {
        let _ = self.taken.set(Arc::downgrade(taken));
    }

    fn taken(&self) -> Option<Arc<crate::taken::Taken>> {
        self.taken.get()?.upgrade()
    }

    /// Tells what an earlier process settled and ended before it told.
    pub(crate) fn tell_untold(&self) {
        let Some(taken) = self.taken() else {
            return;
        };
        match taken.untold() {
            Ok(untold) => {
                for (row, untold) in untold {
                    if let Some((from, message)) = row.by_phone() {
                        let of = (&from, &message);
                        self.tell_not_sent(of, &row.session, untold.why, untold.until);
                    }
                }
            }
            Err(error) => eprintln!("chord: a phone is not told of its messages: {error}"),
        }
    }

    fn tell_not_sent(&self, of: (&Id, &Id), session: &str, why: Why, expires: u64) {
        let (from, message) = of;
        if session.len() > NOTIFICATION_TOKEN_BYTES || session.chars().any(char::is_control) {
            return;
        }
        let path = self.project_of(session);
        let mut quiet = self.quiet.lock().unwrap();
        if self.account.lock().unwrap().is_none() && !quiet.discovering {
            return;
        }
        let unsent = Unsent {
            expires,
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

    /// Queues what waits, also while the user is at this machine: it is of
    /// what they wrote on their phone.
    pub(super) fn flush_not_sent(&self, quiet: &mut Quiet, now: u64) -> Result<()> {
        quiet.not_sent.retain(|one| one.expires > now);
        let account = self.account.lock().unwrap().clone();
        let Some(account) = &account else {
            return Ok(());
        };
        while let Some(one) = quiet.not_sent.first() {
            if self.sharing(account.account)
                && !self.chat_tokens.lock().unwrap().contains(&one.session)
                && account.wants_not_sent(one)
            {
                let not_sent = NotSent {
                    message: one.message,
                    host: account.host,
                    session: one.session.clone(),
                    why: one.why,
                };
                let content = not_sent.content(now / 1000);
                self.write(|tx| {
                    let id = outbox::new_id()?;
                    self.enqueue(tx, account, id, &content, None, now)
                })?;
            }
            // It waits in the outbox from here on, or its phone wants no such
            // notice.
            let told = quiet.not_sent.remove(0);
            if let Some(taken) = self.taken() {
                taken.told(&crate::mailbox::message_id(&told.message));
            }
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

    /// Reads the account and tells what is kept.
    pub(crate) fn finds_its_account(&self) {
        super::tests::configure(self);
        self.flush().unwrap();
    }

    /// The messages told of, each with its phone, its session and why.
    pub(crate) fn told_not_sent(&self) -> Vec<(Id, Id, String, Why)> {
        let quiet = self.quiet.lock().unwrap();
        let told = quiet.not_sent.iter();
        told.map(|one| (one.from, one.message, one.session.clone(), one.why))
            .collect()
    }
}
