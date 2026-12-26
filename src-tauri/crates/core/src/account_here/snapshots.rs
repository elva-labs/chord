//! Temporary work transfer and durable cleanup for both streams.
use super::{streams::upload_base, Inner};
use crate::{
    account_api::{self, Api},
    account_crypto::wire::Id,
    account_sync::Engine,
    work_snapshot::{self, SnapshotLimits, SnapshotOutcome, WorkSnapshot},
};
use std::{path::Path, sync::Arc};
impl Inner {
    pub(super) fn clean_transfers(self: &Arc<Self>) {
        let now = self.time.now();
        let Some(engine) = self.slot().engine.clone() else {
            return;
        };
        let Ok(tasks) = engine.stream_tasks(now) else {
            return;
        };
        if tasks.pending_deletes.is_empty() {
            return;
        }
        {
            let mut slot = self.slot();
            if slot.cleaning {
                return;
            }
            slot.cleaning = true;
        }
        let inner = self.clone();
        let run = move || {
            let mut failed = false;
            for id in tasks.pending_deletes {
                let Ok(Some(_lease)) = engine.claim_pending_stream_delete(id, now) else {
                    continue;
                };
                if delete_stream_checked(engine.api(), &id).is_ok() {
                    let _ = engine.remove_pending_delete_streams(&[id]);
                } else {
                    failed = true;
                    break;
                }
            }
            let count = tasks.delete_retry.1;
            let retry = if failed {
                (
                    Some(now.saturating_add(1000u64 << count.min(8))),
                    count.saturating_add(1),
                )
            } else {
                (None, 0)
            };
            let _ = engine.finish_stream_deletes(tasks.delete_retry, Some(retry));
        };
        if std::thread::Builder::new()
            .name("move-cleanup".into())
            .spawn(move || {
                run();
                inner.slot().cleaning = false;
            })
            .is_err()
        {
            self.slot().cleaning = false;
        }
    }
    pub(super) fn delete_before_sign_out(&self) {
        let Some(engine) = self.slot().engine.clone() else {
            return;
        };
        let now = self.time.now();
        let (done, wait) = std::sync::mpsc::channel();
        let limit = std::time::Duration::from_secs(2);
        let deadline = std::time::Instant::now() + limit;
        // Leave the journal intact for another sign-in if the server is slow.
        let _ = std::thread::Builder::new()
            .name("account-cleanup".into())
            .spawn(move || {
                for id in engine.pending_delete_streams().unwrap_or_default() {
                    if std::time::Instant::now() >= deadline {
                        break;
                    }
                    let Ok(Some(_lease)) = engine.claim_delete_on_sign_out(id, now) else {
                        continue;
                    };
                    if std::time::Instant::now() >= deadline {
                        break;
                    }
                    if delete_stream_checked(engine.api(), &id).is_ok() {
                        let _ = engine.remove_pending_delete_streams(&[id]);
                    }
                }
                let _ = done.send(());
            });
        let _ = wait.recv_timeout(limit);
    }
}
pub(super) fn collect(checkout: &Path) -> Result<SnapshotOutcome, String> {
    work_snapshot::build(checkout, &[], SnapshotLimits::default(), None)
        .map_err(|_| "Could not collect the latest work.".into())
}

pub(super) fn for_move(
    engine: &Engine,
    built: SnapshotOutcome,
    now: u64,
    stream: Id,
    active: &dyn Fn() -> bool,
) -> Result<Option<WorkSnapshot>, String> {
    let (size, too_large, left_out, left_out_more) = match built {
        SnapshotOutcome::NothingToCarry => return Ok(None),
        SnapshotOutcome::Unchanged => return Err("Missing work snapshot.".into()),
        SnapshotOutcome::HeldBack {
            left_out,
            left_out_more,
            ..
        } => (0, false, left_out, left_out_more),
        SnapshotOutcome::TooLarge {
            compressed_size,
            left_out,
            left_out_more,
            ..
        } => (compressed_size, true, left_out, left_out_more),
        SnapshotOutcome::Ready(ready) => {
            let keys = engine.epoch_keys().map_err(|e| e.to_string())?;
            let _lease = engine.lease_stream(stream).map_err(|e| e.to_string())?;
            if !active() {
                return Err("The move was taken back.".into());
            }
            let uploaded = upload_base(
                engine.api(),
                &keys,
                &engine.account_id(),
                &stream,
                1,
                &ready.segments,
            )
            .map_err(|failure| format!("Could not upload the latest work. {}", failure))?;
            return Ok(Some(WorkSnapshot {
                stream: Some(stream.to_string()),
                head: Some(uploaded.head_hex),
                at: now,
                size: uploaded.ciphertext_bytes,
                too_large: false,
                left_out: ready.left_out,
                left_out_more: ready.left_out_more,
            }));
        }
    };
    Ok(Some(WorkSnapshot {
        stream: None,
        head: None,
        at: now,
        size,
        too_large,
        left_out,
        left_out_more,
    }))
}
pub(super) fn delete_stream_checked(api: &Api, stream: &Id) -> Result<(), account_api::Error> {
    match api.delete_transcript(stream) {
        Ok(()) | Err(account_api::Error::NotFound) => Ok(()),
        Err(other) => Err(other),
    }
}
