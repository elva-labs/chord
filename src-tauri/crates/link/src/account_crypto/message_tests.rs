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
        parts: deposit.parts.clone(),
        part_sizes: deposit.part_sizes.clone(),
        uploads: vec![],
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
        images: vec![],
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
        &[],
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
        &[],
    )
    .unwrap()
    .deposit;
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
    let written = 1_800_000_000;
    let deposit = seal_message(&keys(), &phone, &ids.place(), written, &content("hi"), &[])
        .unwrap()
        .deposit;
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
        seal_message(&keys(), &phone(), &ids.place(), 1, &long, &[]),
        Err(Error::Malformed("message length"))
    );
}

#[test]
fn a_content_of_a_later_version_is_not_read() {
    let ids = Ids::of(&vector());
    let later = MessageContent {
        version: MESSAGE_IMAGES_VERSION + 1,
        ..content("hi")
    };
    let json = serde_json::to_vec(&later).unwrap();
    let sealed = seal_message_with(&mut rng::os(), &keys(), &ids.place(), &json).unwrap();
    assert_eq!(
        open_content(&keys(), &ids.place(), &sealed),
        Err(Error::Malformed("message version"))
    );
}

fn image(bytes: &[u8]) -> Image<'_> {
    Image {
        media_type: "image/png",
        bytes,
    }
}

fn sealed_with(images: &[Image<'_>]) -> Result<Sealed, Error> {
    let ids = Ids::of(&vector());
    seal_message(&keys(), &phone(), &ids.place(), 1, &content("hi"), images)
}

#[test]
fn a_message_with_parts_seals_signs_and_opens_as_the_service_s_vector_does() {
    let vector = vector();
    let ids = Ids::of(&vector);
    let mut parts = vec![];
    for (name, number) in [("part_1", 1), ("part_2", 2)] {
        let sealed = seal_part_with(
            &mut rng::Fixed::new(&bytes(&vector[name]["nonce"])),
            &keys(),
            &ids.place(),
            number,
            &bytes(&vector[name]["content"]),
        )
        .unwrap();
        assert_eq!(sealed, bytes(&vector[name]["envelope"]), "{name}");
        parts.push(sealed);
    }
    let sealed = seal_message_with(
        &mut rng::Fixed::new(&bytes(&vector["message_images"]["nonce"])),
        &keys(),
        &ids.place(),
        &bytes(&vector["message_images"]["content"]),
    )
    .unwrap();
    assert_eq!(sealed, bytes(&vector["message_images"]["envelope"]));
    let deposit = sign_deposit(
        &mut rng::Fixed::new(&bytes(&vector["deposit_with_parts"]["ml_dsa_rnd"])),
        &phone(),
        &ids.place(),
        vector["written"].as_u64().unwrap(),
        sealed,
        &parts,
    );
    assert_eq!(
        serde_json::to_value(&deposit).unwrap(),
        vector["deposit_with_parts"]["request"]
    );
    let read = open_content(&keys(), &ids.place(), deposit.sealed.as_slice()).unwrap();
    assert_eq!(read.version, MESSAGE_IMAGES_VERSION);
    let images = open_images(&keys(), &ids.place(), &read, &parts).unwrap();
    let whole = [
        bytes(&vector["part_1"]["content"]),
        bytes(&vector["part_2"]["content"]),
    ]
    .concat();
    let opened: Vec<u8> = images.iter().flat_map(|image| image.to_vec()).collect();
    assert_eq!(opened, whole);
}

#[test]
fn images_are_cut_into_parts_numbered_through_the_message() {
    let ids = Ids::of(&vector());
    let large: Vec<u8> = (0..MESSAGE_PART_CONTENT_BYTES + 5)
        .map(|at| (at % 251) as u8)
        .collect();
    let small = [9; 10];
    let sealed = sealed_with(&[image(&large), image(&small)]).unwrap();
    assert_eq!(sealed.parts.len(), 3);
    assert_eq!(sealed.parts[0].len() as u64, wire_part_bytes());
    let deposit = &sealed.deposit;
    let key = phone().dsk_public();
    assert_eq!(verify_message(&ids.account, &key, &listed(deposit)), Ok(()));
    let read = open_content(&keys(), &ids.place(), deposit.sealed.as_slice()).unwrap();
    assert_eq!(check_parts(&read, &deposit.part_sizes), Ok(()));
    let images = open_images(&keys(), &ids.place(), &read, &sealed.parts).unwrap();
    assert_eq!(images[0].as_slice(), large);
    assert_eq!(images[1].as_slice(), small);

    // A part in the place of another opens as nothing.
    let mut swapped = sealed.parts.clone();
    swapped.swap(1, 2);
    assert!(open_images(&keys(), &ids.place(), &read, &swapped).is_err());
    let mut altered = sealed.parts.clone();
    altered[1][40] ^= 1;
    assert!(open_images(&keys(), &ids.place(), &read, &altered).is_err());
    let short = &sealed.parts[..2];
    assert!(open_images(&keys(), &ids.place(), &read, short).is_err());
}

/// The bytes of the largest sealed part, which is as large as a part may be.
fn wire_part_bytes() -> u64 {
    let bytes = 917_504 + 45;
    assert!(bytes <= super::super::wire::MESSAGE_PART_BYTES);
    bytes
}

#[test]
fn the_size_of_a_part_the_service_changed_does_not_verify() {
    let ids = Ids::of(&vector());
    let sealed = sealed_with(&[image(b"one"), image(b"two")]).unwrap();
    let message = listed(&sealed.deposit);
    let key = phone().dsk_public();
    let mut size = message.clone();
    size.part_sizes[0] += 1;
    let mut hash = message.clone();
    hash.parts.swap(0, 1);
    let mut fewer = message.clone();
    fewer.parts.pop();
    fewer.part_sizes.pop();
    let mut unsized_part = message.clone();
    unsized_part.part_sizes.pop();
    for changed in [size, hash, fewer, unsized_part] {
        assert!(verify_message(&ids.account, &key, &changed).is_err());
    }
}

#[test]
fn images_a_message_cannot_hold_are_not_sealed() {
    let too_long = Err(Error::Malformed("message length"));
    let one = [1; 1];
    assert_eq!(sealed_with(&[image(&one); MESSAGE_PARTS + 1]), too_long);
    assert!(sealed_with(&[image(&one); MESSAGE_PARTS]).is_ok());
    let large = vec![1; 17 * MESSAGE_PART_CONTENT_BYTES];
    assert!(sealed_with(&[image(&large)]).is_ok());
    let large = vec![1; 19 * MESSAGE_PART_CONTENT_BYTES];
    assert_eq!(sealed_with(&[image(&large)]), too_long);
    assert!(sealed_with(&[image(&[])]).is_err());
}

#[test]
fn images_that_do_not_fit_the_parts_are_told_before_a_part_is_read() {
    let mut read = MessageContent {
        version: MESSAGE_IMAGES_VERSION,
        images: vec![
            MessageImage {
                media_type: "image/png".into(),
                size: 100,
                parts: 2,
            },
            MessageImage {
                media_type: "image/png".into(),
                size: 5,
                parts: 1,
            },
        ],
        ..content("hi")
    };
    assert_eq!(check_parts(&read, &[100, 100, 57]), Ok(()));
    for sizes in [&[100, 100][..], &[100, 100, 57, 57], &[49, 49, 57], &[]] {
        assert!(check_parts(&read, sizes).is_err(), "{sizes:?}");
    }
    read.images[0].parts = u32::MAX;
    assert!(check_parts(&read, &[100, 100, 57]).is_err());
}
