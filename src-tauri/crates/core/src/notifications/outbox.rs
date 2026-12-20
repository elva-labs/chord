//! One operation per event. Reserve an attempt before leaving SQLite, so
//! a lost reply and a process dying during a write have the same outcome.
use super::*;
use rusqlite::OptionalExtension;

pub(crate) enum Operation {
    Create(CreateNotification),
    Seen(Id),
    Resolve(Id),
}
pub(crate) enum Answer {
    Ok,
    Retry,
    After(std::time::Duration),
    Drop,
}
pub(crate) trait Sender {
    fn send(&self, op: Operation) -> Answer;
}

const HOUR: i64 = 3_600_000;
const LIFE: i64 = NOTIFICATION_SECONDS as i64 * 1000;

pub(super) fn enqueue(
    tx: &Transaction,
    account: Id,
    event: &CreateNotification,
    host: Id,
    now: i64,
) -> Result<()> {
    tx.execute(
        "INSERT INTO outbox(id,account,host,created,sealed,operation,due)
        VALUES(?,?,?,?,?,'create',?)",
        params![
            event.id.to_string(),
            account.to_string(),
            host.to_string(),
            now,
            event.sealed.as_slice(),
            now
        ],
    )?;
    Ok(())
}

/// A create never attempted can disappear. Once attempted it may arrive
/// even after a timeout, so only a resolve can safely overtake it.
pub(super) fn advance(tx: &Transaction, id: &str, resolve: bool) -> Result<()> {
    tx.execute(
        "DELETE FROM outbox WHERE id=? AND operation='create' AND tries=0",
        [id],
    )?;
    tx.execute(
        "UPDATE outbox SET operation=CASE WHEN ? OR operation='create' THEN 'resolve' ELSE 'seen' END,
         sealed=NULL,due=0,tries=0 WHERE id=? AND operation IS NOT 'resolve'",
        params![resolve, id],
    )?;
    Ok(())
}

struct Attempt {
    seq: i64,
    op: String,
    message: Operation,
}

fn reserve(
    tx: &Transaction,
    account: Id,
    host: Id,
    now: i64,
    keys: Option<&EpochKeys>,
) -> Result<Option<Attempt>> {
    tx.execute(
        "DELETE FROM outbox WHERE host=? AND (account<>? OR created+?<=?)",
        params![host.to_string(), account.to_string(), LIFE, now],
    )?;
    tx.execute(
        "DELETE FROM outbox WHERE host=? AND operation='create' AND tries=0 AND created+?<=?",
        params![host.to_string(), HOUR, now],
    )?;
    tx.execute(
        "UPDATE outbox SET operation='resolve',sealed=NULL,tries=0,due=0
        WHERE host=? AND operation='create' AND created+?<=?",
        params![host.to_string(), HOUR, now],
    )?;
    let Some((seq, id, mut op, mut sealed, tries)) = tx
        .query_row(
            "SELECT seq,id,operation,sealed,tries FROM outbox
        WHERE host=? AND operation IS NOT NULL AND due<=? ORDER BY due,seq LIMIT 1",
            params![host.to_string(), now],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<Vec<u8>>>(3)?,
                    row.get::<_, u32>(4)?,
                ))
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    let id: Id = serde_json::from_value(id.into()).map_err(|_| rusqlite::Error::InvalidQuery)?;
    // Only an unattempted create can change bytes under its id.
    if let (Some(keys), Some(bytes)) = (keys, sealed.as_ref()) {
        use crate::account_crypto::envelope::{epoch_of, open_notification};
        if epoch_of(bytes).ok() != Some(keys.latest().epoch()) {
            let fresh = (tries == 0)
                .then(|| {
                    let body = open_notification(keys, &account, &id, &host, bytes).ok()?;
                    seal_notification(keys, &account, &id, &body).ok()
                })
                .flatten();
            if fresh.is_none() {
                op = "resolve".into()
            }
            tx.execute(
                "UPDATE outbox SET operation=?,sealed=? WHERE seq=?",
                params![op, fresh, seq],
            )?;
            sealed = fresh;
        }
    }
    let message = match (op.as_str(), sealed) {
        ("create", Some(bytes)) => Operation::Create(CreateNotification {
            id,
            sealed: Bytes(bytes),
        }),
        ("seen", _) => Operation::Seen(id),
        ("resolve", _) => Operation::Resolve(id),
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let delay = 1000i64 << tries.min(8);
    tx.execute(
        "UPDATE outbox SET tries=tries+1,due=? WHERE seq=?",
        params![now + delay, seq],
    )?;
    Ok(Some(Attempt { seq, op, message }))
}

impl Host {
    pub(super) fn next_due(&self, host: Id) -> Result<Option<u64>> {
        self.db.lock().unwrap().query_row(
            "SELECT min(CASE operation WHEN 'create' THEN min(due,created+?1)
           WHEN 'resolve' THEN min(due,created+?2) WHEN 'seen' THEN min(due,created+?2)
           ELSE created+?2 END) FROM outbox WHERE host=?3",
            params![HOUR, LIFE, host.to_string()],
            |r| r.get::<_, Option<i64>>(0).map(|due| due.map(|t| t as u64)),
        )
    }
    pub(crate) fn drain(&self, account: Id, host: Id, sender: &dyn Sender) -> Result<()> {
        for _ in 0..16 {
            let Some(attempt) = self.transaction(|tx| {
                let held = self.held.lock().unwrap();
                let keys = match held.as_ref() {
                    Some((id, Some(keys))) if *id == account => Some(keys),
                    Some(_) => return Ok(None),
                    None => None,
                };
                reserve(tx, account, host, self.now() as i64, keys)
            })?
            else {
                break;
            };
            let reply = sender.send(attempt.message);
            // A concurrent answer can replace the reserved operation.
            self.transaction(|tx| {
                let query = match reply {
                    Answer::Retry => return Ok(()),
                    Answer::After(delay) => {
                        let due=self.now().saturating_add(delay.as_millis().clamp(1000,i64::MAX as u128) as u64).min(i64::MAX as u64);
                        tx.execute("UPDATE outbox SET due=? WHERE seq=? AND operation=?",params![due as i64,attempt.seq,attempt.op])?;
                        return Ok(());
                    }
                    Answer::Drop => "DELETE FROM outbox WHERE seq=? AND operation=?",
                    Answer::Ok if attempt.op == "resolve" => "DELETE FROM outbox WHERE seq=? AND operation=?",
                    Answer::Ok => "UPDATE outbox SET sealed=NULL,operation=NULL,tries=0 WHERE seq=? AND operation=?",
                };
                tx.execute(query, params![attempt.seq, attempt.op])?;
                Ok(())
            })?;
        }
        Ok(())
    }
}
