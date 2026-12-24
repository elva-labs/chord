use serde_json::Value;

use super::super::device::DeviceSecrets;
use super::super::keyring::EpochKey;
use super::super::wire::{MessageKind, MessageState};
use super::*;

fn vector() -> Value {
    serde_json::from_str(include_str!("message-vector.json")).unwrap()
}

fn bytes(value: &Value) -> Vec<u8> {
    hex::decode(value.as_str().unwrap()).unwrap()
}

fn id(value: &Value) -> Id {
    Id::from(<[u8; 16]>::try_from(bytes(value)).unwrap())
}

struct Ids {
    account: Id,
    message: Id,
    from: Id,
    to: Id,
}

impl Ids {
    fn of(vector: &Value) -> Self {
        Ids {
            account: id(&vector["account"]),
            message: id(&vector["id"]),
            from: id(&vector["from"]),
            to: id(&vector["to"]),
        }
    }

    fn place(&self) -> MessagePlace<'_> {
        MessagePlace {
            account: &self.account,
            message: &self.message,
            from: &self.from,
            to: &self.to,
        }
    }
}

fn keys() -> EpochKeys {
    EpochKeys::from_keys(vec![
        EpochKey::from_bytes(1, &mut [1; 32]),
        EpochKey::from_bytes(2, &mut [0x22; 32]),
    ])
    .unwrap()
}

/// The keys of the phone in the vector.
fn phone() -> DeviceKeys {
    DeviceKeys::from_secrets(&DeviceSecrets {
        dsk_ed25519: [0x42; 32].into(),
        dsk_ml_dsa: [0x43; 32].into(),
        dxk: [0x44; 32].into(),
    })
}

fn listed(deposit: &DepositMessage) -> Message {
    Message {
        id: deposit.id,
        from: deposit.from,
        to: deposit.to,
        state: MessageState::Waiting,
        written: deposit.written,
        created: deposit.written,
        expires: deposit.written + 1,
        take_back: false,
        sealed: Some(deposit.sealed.clone()),
        signature: Some(deposit.signature.clone()),
        parts: vec![],
        reason: None,
    }
}

fn content(text: &str) -> MessageContent {
    MessageContent {
        version: MESSAGE_CONTENT_VERSION,
        kind: MessageKind::Message,
        session: "a session".into(),
        text: text.into(),
        at: "2027-01-15T09:00:00+01:00".into(),
        after: None,
        answer: None,
    }
}

#[test]
fn a_message_seals_and_signs_as_the_service_s_vector_does() {
    let vector = vector();
    let ids = Ids::of(&vector);
    let sealed = seal_message_with(
        &mut rng::Fixed::new(&bytes(&vector["message"]["nonce"])),
        &keys(),
        &ids.place(),
        &bytes(&vector["message"]["content"]),
    )
    .unwrap();
    assert_eq!(sealed, bytes(&vector["message"]["envelope"]));
    let written = vector["written"].as_u64().unwrap();
    let deposit = sign_deposit(
        &mut rng::Fixed::new(&bytes(&vector["deposit"]["ml_dsa_rnd"])),
        &phone(),
        &ids.place(),
        written,
        sealed,
    );
    assert_eq!(
        serde_json::to_value(&deposit).unwrap(),
        vector["deposit"]["request"]
    );
    let take_back = sign_take_back_with(
        &mut rng::Fixed::new(&bytes(&vector["take_back"]["ml_dsa_rnd"])),
        &phone(),
        &ids.place(),
        written,
    );
    assert_eq!(
        serde_json::to_value(&take_back).unwrap(),
        vector["take_back"]["request"]
    );
}

#[test]
fn a_refusal_seals_as_the_service_s_vector_does() {
    let vector = vector();
    let ids = Ids::of(&vector);
    let to = Id::from([0x51; 16]);
    for (name, refusal) in [
        ("refusal", refusal(RefusalReason::SessionGone, None)),
        (
            "refusal_moved",
            refusal(RefusalReason::SessionMoved, Some(to)),
        ),
    ] {
        let sealed = seal_reason_with(
            &mut rng::Fixed::new(&bytes(&vector[name]["nonce"])),
            &keys(),
            &ids.account,
            &ids.message,
            &ids.to,
            &refusal,
        )
        .unwrap();
        assert_eq!(sealed, bytes(&vector[name]["envelope"]), "{name}");
        let opened = open_reason(&keys(), &ids.account, &ids.message, &ids.to, &sealed);
        assert_eq!(opened, Ok(refusal));
    }
}

#[test]
fn a_message_opens_only_for_its_own_id_phone_and_computer() {
    let ids = Ids::of(&vector());
    let deposit = seal_message(
        &keys(),
        &phone(),
        &ids.place(),
        1_800_000_000,
        &content("hi"),
    )
    .unwrap();
    let sealed = deposit.sealed.as_slice();
    let opened = open_content(&keys(), &ids.place(), sealed).unwrap();
    assert_eq!(opened.text, "hi");
    let other = Id::from([9; 16]);
    for place in [
        MessagePlace {
            message: &other,
            ..ids.place()
        },
        MessagePlace {
            from: &other,
            ..ids.place()
        },
        MessagePlace {
            to: &other,
            ..ids.place()
        },
        MessagePlace {
            account: &other,
            ..ids.place()
        },
    ] {
        assert_eq!(open_content(&keys(), &place, sealed), Err(Error::Open));
    }
}

#[test]
fn a_message_another_device_wrote_or_the_service_changed_does_not_verify() {
    let ids = Ids::of(&vector());
    let phone = phone();
    let deposit =
        seal_message(&keys(), &phone, &ids.place(), 1_800_000_000, &content("hi")).unwrap();
    let message = listed(&deposit);
    let key = phone.dsk_public();
    assert_eq!(verify_message(&ids.account, &key, &message), Ok(()));
    let mut later = message.clone();
    later.written += 1;
    let mut moved = message.clone();
    moved.to = Id::from([9; 16]);
    let mut swapped = message.clone();
    swapped.sealed.as_mut().unwrap().0[40] ^= 1;
    for changed in [later, moved, swapped] {
        assert_eq!(
            verify_message(&ids.account, &key, &changed),
            Err(Error::Signature)
        );
    }
    let another = DeviceKeys::generate().dsk_public();
    assert_eq!(
        verify_message(&ids.account, &another, &message),
        Err(Error::Signature)
    );
    let mut bare = message;
    bare.signature = None;
    assert!(verify_message(&ids.account, &key, &bare).is_err());
}

#[test]
fn words_too_long_for_an_envelope_are_not_sealed() {
    let ids = Ids::of(&vector());
    let long = content(&"a".repeat(MESSAGE_ENVELOPE_BYTES));
    assert_eq!(
        seal_message(&keys(), &phone(), &ids.place(), 1, &long),
        Err(Error::Malformed("message length"))
    );
}

#[test]
fn a_content_of_a_later_version_is_not_read() {
    let ids = Ids::of(&vector());
    let later = MessageContent {
        version: MESSAGE_CONTENT_VERSION + 1,
        ..content("hi")
    };
    let deposit = seal_message(&keys(), &phone(), &ids.place(), 1, &later).unwrap();
    assert_eq!(
        open_content(&keys(), &ids.place(), deposit.sealed.as_slice()),
        Err(Error::Malformed("message version"))
    );
}
