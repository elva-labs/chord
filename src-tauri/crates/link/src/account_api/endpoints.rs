//! One method per endpoint, in the order and groups the design lists them.

use super::{check_kind, check_record_id, record_path, ApiClient, Call, Error};
use crate::account_crypto::wire::{
    Account, AccountKeys, AccountSettings, AnswerPairing, AnswerPhonePairing, Asset, AssetList,
    BeginAsset, BeginSegment, Changes, ClaimMessage, CommitResult, CreateKeys, CreateNotification,
    DeclinePairing, DepositMessage, Device, DeviceList, DeviceTicket, Download, EvictResult,
    EvictTranscripts, FinishPairing, HistoryList, Id, JoinPhonePairing, Message, MessagePage,
    Notification, OpenPhonePairing, Pairing, PairingList, PhonePairing, PhonePairingOffer,
    PhonePairingSecret, PhonePairingStatus, PushRegistered, PushRegistration, PutRecord, Record,
    RecordPage, RefuseMessage, RegisterDevice, RelayConfig, RemovalPage, RemoveDevice,
    RequestDeviceTicket, RevealPhonePairing, RotateKeys, SealedAccountKey, SignOutEverywhere,
    StartPairing, TakeBackMessage, Transcript, TranscriptPage, UpdateDevice, Upload, WriteResult,
    MESSAGE_IDS,
};
use crate::account_signin::http::Method;

/// What `GET /v1/history` lists: the whole account, a kind, or one record
/// of a kind, a page at a time.
#[derive(Debug, Clone, Copy, Default)]
pub struct HistoryQuery<'a> {
    pub kind: Option<&'a str>,
    /// A record of `kind`; it needs the kind.
    pub id: Option<&'a str>,
    /// At most this many entries; the API takes at most 500.
    pub limit: Option<u32>,
    /// The `next` of the page before.
    pub cursor: Option<&'a str>,
}

/// The account.
impl ApiClient<'_> {
    /// `GET /v1/account`.
    pub fn account(&self) -> Result<Account, Error> {
        self.call(Call::get("account".into()))
    }

    /// `PUT /v1/account/settings`.
    pub fn put_account_settings(
        &self,
        settings: &AccountSettings,
    ) -> Result<AccountSettings, Error> {
        self.call(Call::change(Method::Put, "account/settings".into()).json(settings)?)
    }

    /// `POST /v1/account/sign-out-everywhere`, with a signed removal of
    /// each registered device, or of none.
    pub fn sign_out_everywhere(&self, everywhere: &SignOutEverywhere) -> Result<(), Error> {
        self.call_empty(
            Call::change(Method::Post, "account/sign-out-everywhere".into()).json(everywhere)?,
        )
    }

    /// `POST /v1/account/reset`.
    pub fn reset_account(&self) -> Result<(), Error> {
        self.call_empty(Call::change(Method::Post, "account/reset".into()))
    }

    /// `DELETE /v1/account`. It needs a sign-in made in the last ten
    /// minutes.
    pub fn delete_account(&self) -> Result<(), Error> {
        self.call_empty(Call::change(Method::Delete, "account".into()))
    }
}

/// Malformed optional proofs cannot authorize an advance. Leave the keyring
/// available for explicit setup and for a machine already at this epoch.
fn read_keys(body: &[u8]) -> Result<AccountKeys, Error> {
    use serde::Deserialize;
    serde_json::from_slice(body)
        .or_else(|_| {
            let mut keys: serde_json::Value = serde_json::from_slice(body)?;
            if let Some(history) = keys.get_mut("rotations").and_then(|v| v.as_array_mut()) {
                for step in history.iter_mut().filter_map(|v| v.as_object_mut()) {
                    if step.get("device_proof").is_some_and(|proof| {
                        crate::account_crypto::wire::RotationDeviceProof::deserialize(proof)
                            .is_err()
                    }) {
                        step.remove("device_proof");
                    }
                }
            }
            serde_json::from_value(keys)
        })
        .map_err(|_| Error::Invalid("an answer that is not the endpoint's type"))
}

/// The keys.
impl ApiClient<'_> {
    /// `GET /v1/account/keys`, with the rotation statements for every epoch
    /// above `after_epoch`, or all of them.
    pub fn account_keys(&self, after_epoch: Option<u32>) -> Result<AccountKeys, Error> {
        let call = Call::get("account/keys".into())
            .query("after_epoch", after_epoch)
            .listing();
        let response = self.exchange(&call)?;
        read_keys(&response.body)
    }

    /// `PUT /v1/account/keys`, made by the first machine. Another machine
    /// that got there first is [`Error::KeysExist`].
    pub fn create_account_keys(&self, keys: &CreateKeys) -> Result<Device, Error> {
        self.call(Call::change(Method::Put, "account/keys".into()).json(keys)?)
    }

    /// `POST /v1/account/keys/rotate`.
    pub fn rotate_account_keys(&self, rotation: &RotateKeys) -> Result<AccountKeys, Error> {
        self.call(Call::change(Method::Post, "account/keys/rotate".into()).json(rotation)?)
    }

    /// `GET /v1/devices/me/sealed-key`.
    pub fn sealed_account_key(&self) -> Result<SealedAccountKey, Error> {
        self.call(Call::get("devices/me/sealed-key".into()))
    }
}

/// The devices.
impl ApiClient<'_> {
    /// `GET /v1/devices`.
    pub fn devices(&self) -> Result<DeviceList, Error> {
        self.call(Call::get("devices".into()))
    }

    /// `POST /v1/devices`.
    pub fn register_device(&self, device: &RegisterDevice) -> Result<Device, Error> {
        self.call(Call::change(Method::Post, "devices".into()).json(device)?)
    }

    /// `PATCH /v1/devices/me`.
    pub fn update_this_device(&self, update: &UpdateDevice) -> Result<Device, Error> {
        self.call(Call::change(Method::Patch, "devices/me".into()).json(update)?)
    }

    /// `PATCH /v1/devices/<id>`: another device of the account, which takes
    /// a label alone. A device that is gone answers
    /// [`Error::NotFound`](crate::account_api::Error).
    pub fn update_device(&self, device: &Id, update: &UpdateDevice) -> Result<Device, Error> {
        self.call(Call::change(Method::Patch, format!("devices/{device}")).json(update)?)
    }

    /// `DELETE /v1/devices/me`. [`crate::account_removals`] signs the
    /// removal it carries.
    pub fn remove_this_device(&self, removal: &RemoveDevice) -> Result<(), Error> {
        self.call_empty(Call::change(Method::Delete, "devices/me".into()).json(removal)?)
    }

    /// `DELETE /v1/devices/<id>`. [`crate::account_removals`] signs the
    /// removal it carries.
    pub fn remove_device(&self, device: &Id, removal: &RemoveDevice) -> Result<(), Error> {
        self.call_empty(Call::change(Method::Delete, format!("devices/{device}")).json(removal)?)
    }

    /// `GET /v1/devices/removals?after=<seq>`: the signed removal
    /// statements after `after`, in order, each with its removing device's
    /// certificate, at most `limit` of them (100 unless given, and the API
    /// takes at most 100). `next` is the `after` of the next page, absent
    /// on the last.
    pub fn removals(&self, after: u32, limit: Option<u32>) -> Result<RemovalPage, Error> {
        self.call(
            Call::get("devices/removals".into())
                .query("after", Some(after))
                .query("limit", limit)
                .listing(),
        )
    }
}

/// The relay.
impl ApiClient<'_> {
    /// `GET /v1/relay`: where and how this device connects to the relay,
    /// and whether it may.
    pub fn relay(&self) -> Result<RelayConfig, Error> {
        let mut call = Call::get("relay".into());
        call.timeout = std::time::Duration::from_secs(5);
        self.asking_once().call(call)
    }
}

/// The records and the change feed.
impl ApiClient<'_> {
    /// `GET /v1/records`: one page of the account's records, or of one
    /// kind's, from the `next` of the page before. A page can hold no
    /// records and still carry a cursor; the listing ends at the page
    /// without one.
    pub fn records(&self, kind: Option<&str>, after: Option<&str>) -> Result<RecordPage, Error> {
        kind.map(check_kind).transpose()?;
        self.call(
            Call::get("records".into())
                .query("kind", kind)
                .query("after", after)
                .listing(),
        )
    }

    /// `GET /v1/records/<kind>/<id>`.
    pub fn record(&self, kind: &str, id: &str) -> Result<Record, Error> {
        self.call(Call::get(record_path("records", kind, id)?))
    }

    /// `PUT /v1/records/<kind>/<id>`. A version other than the current one
    /// is [`Error::Conflict`] with the record as it is now.
    pub fn put_record(
        &self,
        kind: &str,
        id: &str,
        record: &PutRecord,
    ) -> Result<WriteResult, Error> {
        let path = record_path("records", kind, id)?;
        self.call(Call::change(Method::Put, path).json(record)?)
    }

    /// `GET /v1/history`: one page of the versions kept. A page can hold no
    /// entries and still carry a cursor.
    pub fn history(&self, query: &HistoryQuery<'_>) -> Result<HistoryList, Error> {
        if query.id.is_some() && query.kind.is_none() {
            return Err(Error::NotSent("a record id without its kind"));
        }
        query.kind.map(check_kind).transpose()?;
        query.id.map(check_record_id).transpose()?;
        self.call(
            Call::get("history".into())
                .query("kind", query.kind)
                .query("id", query.id)
                .query("limit", query.limit)
                .query("cursor", query.cursor)
                .listing(),
        )
    }

    /// `GET /v1/history/<kind>/<id>/<version>`.
    pub fn history_record(&self, kind: &str, id: &str, version: u64) -> Result<Record, Error> {
        let path = record_path("history", kind, id)?;
        self.call(Call::get(format!("{path}/{version}")))
    }

    /// `GET /v1/changes?since=<n>`: the changes after `since`, at most
    /// `limit` of them (200 unless given, and the API takes at most 500).
    /// `more` says whether more follow; a page can hold none and still move
    /// the position on.
    pub fn changes(&self, since: u64, limit: Option<u32>) -> Result<Changes, Error> {
        self.call(
            Call::get("changes".into())
                .query("since", Some(since))
                .query("limit", limit)
                .listing(),
        )
    }
}

/// The phone pairings, the desktop's side. The reveal and the answer are
/// made again only with the same bytes, which the API answers as it
/// answered the first.
impl ApiClient<'_> {
    /// `POST /v1/phone-pairings`. An id in use is [`Error::PairingClosed`].
    pub fn open_phone_pairing(&self, open: &OpenPhonePairing) -> Result<PhonePairing, Error> {
        self.call(Call::change(Method::Post, "phone-pairings".into()).json(open)?)
    }

    /// `GET /v1/phone-pairings/<id>`, with the join once there is one.
    pub fn phone_pairing(&self, pairing: &Id) -> Result<PhonePairing, Error> {
        self.call(Call::get(format!("phone-pairings/{pairing}")))
    }

    /// `POST /v1/phone-pairings/<id>/reveal`.
    pub fn reveal_phone_pairing(
        &self,
        pairing: &Id,
        reveal: &RevealPhonePairing,
    ) -> Result<PhonePairing, Error> {
        let path = format!("phone-pairings/{pairing}/reveal");
        self.call(Call::change(Method::Post, path).json(reveal)?.repeatable())
    }

    /// `POST /v1/phone-pairings/<id>/answer`.
    pub fn answer_phone_pairing(
        &self,
        pairing: &Id,
        answer: &AnswerPhonePairing,
    ) -> Result<PhonePairing, Error> {
        let path = format!("phone-pairings/{pairing}/answer");
        self.call(Call::change(Method::Post, path).json(answer)?.repeatable())
    }

    /// `POST /v1/phone-pairings/<id>/cancel`.
    pub fn cancel_phone_pairing(&self, pairing: &Id) -> Result<PhonePairing, Error> {
        let path = format!("phone-pairings/{pairing}/cancel");
        self.call(Call::change(Method::Post, path))
    }
}

/// The phone pairings, the phone's side, which takes no token. The join is
/// made again only with the same bytes, which the API answers as it
/// answered the first.
impl ApiClient<'_> {
    /// `GET /v1/phone-pairings/<id>/offer`.
    pub fn phone_pairing_offer(&self, pairing: &Id) -> Result<PhonePairingOffer, Error> {
        self.call(Call::get(format!("phone-pairings/{pairing}/offer")).anonymous())
    }

    /// `POST /v1/phone-pairings/<id>/join`.
    pub fn join_phone_pairing(&self, pairing: &Id, join: &JoinPhonePairing) -> Result<(), Error> {
        let path = format!("phone-pairings/{pairing}/join");
        self.call_empty(
            Call::change(Method::Post, path)
                .json(join)?
                .repeatable()
                .anonymous(),
        )
    }

    /// `POST /v1/phone-pairings/<id>/poll`, a read.
    pub fn poll_phone_pairing(
        &self,
        pairing: &Id,
        secret: &PhonePairingSecret,
    ) -> Result<PhonePairingStatus, Error> {
        let path = format!("phone-pairings/{pairing}/poll");
        self.call(
            Call::change(Method::Post, path)
                .json(secret)?
                .repeatable()
                .anonymous(),
        )
    }

    /// `POST /v1/phone-pairings/<id>/finish`. It deletes the pairing, so a
    /// second call finds none and is not made here.
    pub fn finish_phone_pairing(
        &self,
        pairing: &Id,
        secret: &PhonePairingSecret,
    ) -> Result<Device, Error> {
        let path = format!("phone-pairings/{pairing}/finish");
        self.call(Call::change(Method::Post, path).json(secret)?.anonymous())
    }
}

/// The pairings.
impl ApiClient<'_> {
    /// `POST /v1/pairings`, made by the joining machine.
    pub fn start_pairing(&self, start: &StartPairing) -> Result<Pairing, Error> {
        self.call(Call::change(Method::Post, "pairings".into()).json(start)?)
    }

    /// `GET /v1/pairings`: those pending or answered.
    pub fn pairings(&self) -> Result<PairingList, Error> {
        self.call(Call::get("pairings".into()))
    }

    /// `GET /v1/pairings/<id>`.
    pub fn pairing(&self, pairing: &Id) -> Result<Pairing, Error> {
        self.call(Call::get(format!("pairings/{pairing}")))
    }

    /// `POST /v1/pairings/<id>/answer`.
    pub fn answer_pairing(&self, pairing: &Id, answer: &AnswerPairing) -> Result<Pairing, Error> {
        let path = format!("pairings/{pairing}/answer");
        self.call(Call::change(Method::Post, path).json(answer)?)
    }

    /// `POST /v1/pairings/<id>/decline`, with a signed removal of the
    /// joining device.
    pub fn decline_pairing(
        &self,
        pairing: &Id,
        decline: &DeclinePairing,
    ) -> Result<Pairing, Error> {
        let path = format!("pairings/{pairing}/decline");
        self.call(Call::change(Method::Post, path).json(decline)?)
    }

    /// `POST /v1/pairings/<id>/finish`, made by the joining machine.
    pub fn finish_pairing(&self, pairing: &Id, finish: &FinishPairing) -> Result<Pairing, Error> {
        let path = format!("pairings/{pairing}/finish");
        self.call(Call::change(Method::Post, path).json(finish)?)
    }
}

/// The transcripts.
impl ApiClient<'_> {
    /// `GET /v1/transcripts`: one page of the account's transcripts, removed
    /// ones included, without their segments.
    pub fn transcripts(&self, after: Option<&str>) -> Result<TranscriptPage, Error> {
        self.call(
            Call::get("transcripts".into())
                .query("after", after)
                .listing(),
        )
    }

    /// `GET /v1/transcripts/<session>`, with its committed segments.
    pub fn transcript(&self, session: &Id) -> Result<Transcript, Error> {
        self.call(Call::get(format!("transcripts/{session}")).listing())
    }

    /// `POST /v1/transcripts/<session>/segments`: the presigned address to
    /// put the segment to. Beginning the same segment again answers with
    /// the same upload and a new address.
    pub fn begin_segment(&self, session: &Id, segment: &BeginSegment) -> Result<Upload, Error> {
        let path = format!("transcripts/{session}/segments");
        self.call(Call::change(Method::Post, path).json(segment)?.repeatable())
    }

    /// `POST /v1/transcripts/<session>/segments/<n>/commit`. Committing it
    /// again changes nothing of the segment and answers with the transcript
    /// as it is. `evicted` lists only the sessions that call removed.
    pub fn commit_segment(&self, session: &Id, seq: u32) -> Result<CommitResult, Error> {
        let path = format!("transcripts/{session}/segments/{seq}/commit");
        self.call(Call::change(Method::Post, path).listing().repeatable())
    }

    /// `GET /v1/transcripts/<session>/segments/<n>`: the presigned address
    /// to fetch the segment from.
    pub fn segment(&self, session: &Id, seq: u32) -> Result<Download, Error> {
        self.call(Call::get(format!("transcripts/{session}/segments/{seq}")))
    }

    /// `DELETE /v1/transcripts/<session>`.
    pub fn delete_transcript(&self, session: &Id) -> Result<(), Error> {
        self.call_empty(Call::change(
            Method::Delete,
            format!("transcripts/{session}"),
        ))
    }

    /// `POST /v1/transcripts/evict`.
    pub fn evict_transcripts(&self, evict: &EvictTranscripts) -> Result<EvictResult, Error> {
        self.call(Call::change(Method::Post, "transcripts/evict".into()).json(evict)?)
    }
}

/// The assets.
impl ApiClient<'_> {
    /// `GET /v1/assets`: the committed assets.
    pub fn assets(&self) -> Result<AssetList, Error> {
        self.call(Call::get("assets".into()))
    }

    /// `POST /v1/assets`: the presigned address to put the asset to.
    /// Beginning the same asset again answers with the same upload and a
    /// new address.
    pub fn begin_asset(&self, asset: &BeginAsset) -> Result<Upload, Error> {
        self.call(
            Call::change(Method::Post, "assets".into())
                .json(asset)?
                .repeatable(),
        )
    }

    /// `POST /v1/assets/<id>/commit`.
    pub fn commit_asset(&self, asset: &Id) -> Result<Asset, Error> {
        let path = format!("assets/{asset}/commit");
        self.call(Call::change(Method::Post, path).repeatable())
    }

    /// `GET /v1/assets/<id>`: the presigned address to fetch it from.
    pub fn asset(&self, asset: &Id) -> Result<Download, Error> {
        self.call(Call::get(format!("assets/{asset}")))
    }

    /// `DELETE /v1/assets/<id>`.
    pub fn delete_asset(&self, asset: &Id) -> Result<(), Error> {
        self.call_empty(Call::change(Method::Delete, format!("assets/{asset}")))
    }
}

/// The device tickets.
impl ApiClient<'_> {
    /// `POST /v1/device-tickets`, which carries no token. It is made once:
    /// the API takes each time from a device once.
    pub fn device_ticket(&self, request: &RequestDeviceTicket) -> Result<DeviceTicket, Error> {
        self.call(
            Call::change(Method::Post, "device-tickets".into())
                .anonymous()
                .json(request)?,
        )
    }
}

impl ApiClient<'_> {
    pub fn create_notification(&self, event: &CreateNotification) -> Result<Notification, Error> {
        self.call(Call::change(Method::Post, "notifications".into()).json(event)?)
    }
    pub fn notification_seen(&self, id: &Id) -> Result<(), Error> {
        self.call_empty(Call::change(
            Method::Post,
            format!("notifications/{id}/seen"),
        ))
    }
    pub fn resolve_notification(&self, id: &Id) -> Result<(), Error> {
        self.call_empty(Call::change(
            Method::Post,
            format!("notifications/{id}/resolve"),
        ))
    }
}

impl ApiClient<'_> {
    pub fn notification(&self, id: &Id) -> Result<Notification, Error> {
        self.call(Call::get(format!("notifications/{id}")))
    }
    pub fn notifications(
        &self,
        after: Option<&Id>,
    ) -> Result<chord_account_wire::NotificationPage, Error> {
        self.call(
            Call::get("notifications".into())
                .query("after", after)
                .listing(),
        )
    }
}

impl ApiClient<'_> {
    pub fn register_push(&self, registration: &PushRegistration) -> Result<PushRegistered, Error> {
        self.call(Call::change(Method::Put, "push/registration".into()).json(registration)?)
    }

    pub fn unregister_push(&self) -> Result<(), Error> {
        self.call_empty(Call::change(Method::Delete, "push/registration".into()))
    }
}

/// The messages a phone leaves for a computer. The phone's two requests
/// carry no token: they are signed, and are sent again with the same bytes
/// until they are answered.
impl ApiClient<'_> {
    /// `POST /v1/messages`.
    pub fn deposit_message(&self, message: &DepositMessage) -> Result<Message, Error> {
        self.call(
            Call::change(Method::Post, "messages".into())
                .anonymous()
                .json(message)?,
        )
    }

    /// `POST /v1/messages/<id>/take-back`.
    pub fn take_back_message(&self, id: &Id, request: &TakeBackMessage) -> Result<Message, Error> {
        self.call(
            Call::change(Method::Post, format!("messages/{id}/take-back"))
                .anonymous()
                .json(request)?,
        )
    }

    /// `GET /v1/messages`, as a computer: one page of what waits for it.
    pub fn messages(&self, after: Option<&Id>) -> Result<MessagePage, Error> {
        self.call(Call::get("messages".into()).query("after", after).listing())
    }

    /// `GET /v1/messages?ids=`, as a phone: how its messages stand, at most
    /// [`MESSAGE_IDS`] of them. One the account does not hold is left out.
    pub fn message_states(&self, ids: &[Id]) -> Result<Vec<Message>, Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        if ids.len() > MESSAGE_IDS {
            return Err(Error::NotSent("too many messages were named"));
        }
        let ids: Vec<String> = ids.iter().map(Id::to_string).collect();
        let page: MessagePage = self.call(
            Call::get("messages".into())
                .query("ids", Some(ids.join(",")))
                .listing(),
        )?;
        Ok(page.messages)
    }

    /// `GET /v1/messages/<id>/parts/<n>`, as the computer a waiting message
    /// is for: where its part `part`, from 1, is read.
    pub fn message_part(&self, id: &Id, part: u32) -> Result<Download, Error> {
        self.call(Call::get(format!("messages/{id}/parts/{part}")))
    }

    /// `POST /v1/messages/<id>/claim`. Its answer is the same however often
    /// this computer claims the message.
    pub fn claim_message(&self, id: &Id, claim: &ClaimMessage) -> Result<Message, Error> {
        let path = format!("messages/{id}/claim");
        self.call(Call::change(Method::Post, path).json(claim)?.repeatable())
    }

    /// `POST /v1/messages/<id>/refuse`.
    pub fn refuse_message(&self, id: &Id, refuse: &RefuseMessage) -> Result<Message, Error> {
        let path = format!("messages/{id}/refuse");
        self.call(Call::change(Method::Post, path).json(refuse)?.repeatable())
    }
}
