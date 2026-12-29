use super::*;
use crate::account_crypto::wire::{read_records, RECORD_HEADER_BYTES};
use crate::relay::records::{
    data_plaintext, Incoming, Outgoing, Packer, Unpacker, FRAME_RECORDS_CAPACITY,
};

const ASK_BYTES: &str = "050000001b 0101 000102030405060708090a0b0c0d0e0f 01 0106 c0a80109 0000";
const OFFER_BYTES: &str = "
    050000006d 0102 000102030405060708090a0b0c0d0e0f 101112131415161718191a1b1c1d1e1f
    202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f
    404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f
    000f 01 0106 c0a801fe c001";

fn fixture(hex: &str) -> Vec<u8> {
    hex::decode(hex.split_whitespace().collect::<String>()).unwrap()
}

fn decode(bytes: &[u8]) -> Option<Record> {
    let mut records = read_records(bytes);
    let first = records.next()?.ok()?;
    if records.next().is_some() {
        return None;
    }
    Record::decode(first)
}

fn body(bytes: &[u8]) -> Option<Record> {
    Record::decode(DataRecord {
        kind: RecordType::from(5),
        bytes,
    })
}

#[test]
fn ask_and_offer_have_fixed_encodings_in_both_directions() {
    let ask_id = std::array::from_fn(|i| i as u8);
    let ask = Record::Ask {
        ask_id,
        address: Ipv4Addr::new(192, 168, 1, 9),
    };
    let offer = Record::Offer {
        ask_id,
        link_id: std::array::from_fn(|i| 16 + i as u8),
        secret: Box::new(Zeroizing::new(std::array::from_fn(|i| 32 + i as u8))),
        public_key: std::array::from_fn(|i| 64 + i as u8),
        seconds: 15,
        address: SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 254), 49153),
    };
    for (record, expected) in [(ask, ASK_BYTES), (offer, OFFER_BYTES)] {
        let bytes = fixture(expected);
        assert!(record.encode().unwrap().as_slice() == bytes);
        assert!(decode(&bytes) == Some(record));
    }
}

#[test]
fn moving_a_decoded_offer_keeps_its_secret_in_one_zeroizing_allocation() {
    let mut bytes = fixture(OFFER_BYTES);
    let offer = decode(&bytes).unwrap();
    let Record::Offer { secret, .. } = &offer else {
        panic!("expected an offer");
    };
    let allocation = secret.as_ptr();
    bytes.fill(0);
    let moved = Box::new(offer);
    let Record::Offer { secret, .. } = &*moved else {
        panic!("expected an offer");
    };
    let stored: &Zeroizing<[u8; 32]> = secret;
    assert!(stored.as_ptr() == allocation);
    assert!(stored.iter().copied().eq(32..64));
}

#[test]
fn invalid_outbound_records_are_refused() {
    let public = Ipv4Addr::new(203, 0, 113, 1);
    let ask = Record::Ask {
        ask_id: [0; 16],
        address: public,
    };
    assert!(ask.encode().is_none());
    let private = Ipv4Addr::new(192, 168, 1, 2);
    for (ip, port, seconds) in [
        (public, 1024, 1),
        (private, 1023, 1),
        (private, 1024, 0),
        (private, 1024, 16),
    ] {
        let offer = Record::Offer {
            ask_id: [0; 16],
            link_id: [0; 16],
            secret: Box::new(Zeroizing::new([0; 32])),
            public_key: [0; 32],
            seconds,
            address: SocketAddrV4::new(ip, port),
        };
        assert!(offer.encode().is_none());
    }
}

#[test]
fn cut_envelopes_and_bodies_and_unknown_or_extra_fields_are_refused() {
    for example in [ASK_BYTES, OFFER_BYTES] {
        let mut bytes = fixture(example);
        for end in 0..bytes.len() {
            assert!(decode(&bytes[..end]).is_none());
        }
        let payload = &bytes[RECORD_HEADER_BYTES..];
        for end in 0..payload.len() {
            assert!(body(&payload[..end]).is_none());
        }
        for (index, value) in [
            (0, 2),
            (1, 0),
            (1, 255),
            (payload.len() - 9, 0),
            (payload.len() - 9, 255),
            (payload.len() - 8, 2),
            (payload.len() - 7, 5),
            (payload.len() - 7, 255),
            (payload.len() - 6, 8),
        ] {
            let mut bad = payload.to_vec();
            bad[index] = value;
            assert!(body(&bad).is_none());
        }
        let mut extra = payload.to_vec();
        extra.push(0);
        assert!(body(&extra).is_none());
        bytes[0] = 4;
        assert!(decode(&bytes).is_none());
        bytes[0] = 5;
        bytes[1..5].fill(255);
        assert!(decode(&bytes).is_none());
    }
}

#[test]
fn the_ask_has_no_port_and_the_offer_has_a_high_port_and_a_short_lifetime() {
    let mut ask = fixture(ASK_BYTES);
    *ask.last_mut().unwrap() = 1;
    assert!(decode(&ask).is_none());

    let mut offer = fixture(OFFER_BYTES);
    let port = offer.len() - 2;
    let seconds = offer.len() - 11;
    for (lifetime, number, accepted) in [
        (1u16, 1024u16, true),
        (15, 65535, true),
        (0, 1024, false),
        (16, 1024, false),
        (65535, 1024, false),
        (1, 0, false),
        (1, 1023, false),
    ] {
        offer[seconds..seconds + 2].copy_from_slice(&lifetime.to_be_bytes());
        offer[port..].copy_from_slice(&number.to_be_bytes());
        assert_eq!(decode(&offer).is_some(), accepted);
    }
}

#[test]
fn unknown_addresses_are_skipped_only_within_the_declared_count_and_size() {
    let ask = fixture(ASK_BYTES);
    let payload = &ask[RECORD_HEADER_BYTES..];
    let (fixed, list) = payload.split_at(18);
    let address = &list[1..];
    let two = [fixed, &[2], address, address].concat();
    assert!(body(&two).is_none());
    assert!(body(&[fixed, &[1, 2, 0]].concat()).is_none());
    assert!(body(&[fixed, &[2], address, &[2, 1]].concat()).is_none());
    let mut extended = [
        fixed,
        &[3, 2, 255],
        &[0; 255],
        address,
        &[3, 226],
        &[0; 226],
    ]
    .concat();
    assert_eq!(extended.len(), 512);
    assert!(body(&extended) == decode(&ask));
    let length = extended.len() - 227;
    extended[length] += 1;
    extended.push(0);
    assert!(body(&extended).is_none());
}

#[test]
fn the_older_reader_skips_both_records_and_keeps_adjacent_lines_and_parts() {
    let mut packer = Packer::default();
    let large = "x".repeat(FRAME_RECORDS_CAPACITY);
    let line = |text: &str| Outgoing::Message(text.into()).encode();
    packer.push(&fixture(ASK_BYTES));
    packer.push(&line("hello"));
    packer.push(&line(&large));
    packer.push(&fixture(OFFER_BYTES));
    packer.push(&line("next"));
    let mut reader = Unpacker::default();
    let mut lines = Vec::new();
    for frame in packer.take_all() {
        lines.extend(reader.read(&data_plaintext(&frame)).unwrap());
    }
    assert_eq!(
        lines,
        vec![
            Incoming::Line("hello".into()),
            Incoming::Line(large),
            Incoming::Line("next".into())
        ]
    );
}
