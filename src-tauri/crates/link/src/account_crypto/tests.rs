use serde_json::{json, Value};

use super::derive::{hkdf32, wrap_key_latest, wrap_key_older, WRAP_LATEST_INFO, WRAP_OLDER_INFO};
use super::device::{self, certify, verify_certificate, DeviceKeys, DeviceSecrets};
use super::envelope::{
    self, content_key, epoch_of, open_asset, open_label, open_record, open_segment, open_tombstone,
    pad_label, pad_record, padme, seal_asset_with, seal_compressed_segment_with, seal_label_with,
    seal_record_with, seal_segment_with, seal_tombstone_with, segment_sha256, transcript_head,
    unpad_label, unpad_record, RecordPlace, SegmentPlace, MAX_ARCHIVE,
};
use super::hybrid::verify_hybrid;
use super::key::{AccountKey, KeyTextError};
use super::keyring::{self, EpochKey, EpochKeys};
use super::pairing::{self, Joiner, PairingCode, PairingError, PairingIds};
use super::rng::Fixed;
use super::rotation::{
    self, open_sealed_key, plan, rotate_with, ChainEnd, LeftOut, RemovedDevices,
};
use super::wire::{
    AccountKeys, AnswerPairing, Bytes, Device, DeviceCertificate, DeviceList, HybridSignature, Id,
    Platform, RotationStatement,
};
use super::*;

#[path = "relay_tests.rs"]
mod relay_tests;

fn unhex(text: &str) -> Vec<u8> {
    hex::decode(text).expect("hex")
}

fn arr<const N: usize>(text: &str) -> [u8; N] {
    unhex(text).try_into().expect("length")
}

fn id(byte: u8) -> Id {
    Id::from([byte; 16])
}

fn fill(byte: u8, len: usize) -> Vec<u8> {
    vec![byte; len]
}

/// A generator made of the given runs of bytes.
fn fixed(runs: &[&[u8]]) -> Fixed {
    Fixed::new(&runs.concat())
}

const ACCOUNT: [u8; 16] = [0xa0; 16];

fn account() -> Id {
    Id::from(ACCOUNT)
}

fn test_key() -> AccountKey {
    AccountKey::from_bytes(&mut arr("000102030405060708090a0b0c0d0e0f"))
}

fn test_keys() -> EpochKeys {
    let mut rng = fixed(&[&fill(0x11, 32), &fill(0x22, 32)]);
    let keys = EpochKeys::first_with(&mut rng).next_with(&mut rng);
    assert!(rng.is_empty());
    keys
}

/// Device keys from their three seeds.
fn device_keys_from(dsk_ed25519: [u8; 32], dsk_ml_dsa: [u8; 32], dxk: [u8; 32]) -> DeviceKeys {
    DeviceKeys::from_secrets(&DeviceSecrets {
        dsk_ed25519: dsk_ed25519.into(),
        dsk_ml_dsa: dsk_ml_dsa.into(),
        dxk: dxk.into(),
    })
}

fn flip_each_bit(bytes: &[u8], mut check: impl FnMut(&[u8])) {
    for index in 0..bytes.len() * 8 {
        let mut changed = bytes.to_vec();
        changed[index / 8] ^= 1 << (index % 8);
        check(&changed);
    }
}

// Known answers from published vectors.

#[test]
fn hkdf_matches_rfc_5869_case_1() {
    let ikm = fill(0x0b, 22);
    let salt = unhex("000102030405060708090a0b0c");
    let info = unhex("f0f1f2f3f4f5f6f7f8f9");
    let okm =
        "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865";
    let mut out = [0u8; 42];
    hkdf::Hkdf::<sha2::Sha256>::new(Some(&salt), &ikm)
        .expand(&info, &mut out)
        .unwrap();
    assert_eq!(hex::encode(out), okm);
    assert_eq!(hex::encode(*hkdf32(&ikm, &salt, &info)), okm[..64]);
}

#[test]
fn ed25519_matches_rfc_8032() {
    let cases = [
        (
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            "",
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        ),
        (
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            "72",
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        ),
    ];
    for (sk, pk, msg, sig) in cases {
        let keys = device_keys_from(arr(sk), [0x01; 32], [0x01; 32]);
        assert_eq!(hex::encode(keys.dsk_public().ed25519.as_bytes()), pk);
        let signing = ed25519_dalek::SigningKey::from_bytes(&arr(sk));
        let signature = ed25519_dalek::Signer::sign(&signing, &unhex(msg));
        assert_eq!(hex::encode(signature.to_bytes()), sig);
        let key = ed25519_dalek::VerifyingKey::from_bytes(&arr(pk)).unwrap();
        let signature = ed25519_dalek::Signature::from_bytes(&arr(sig));
        assert!(key.verify_strict(&unhex(msg), &signature).is_ok());
        assert!(key.verify_strict(b"another message", &signature).is_err());
    }
}

#[test]
fn xchacha20poly1305_matches_the_draft_vector() {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    let key: [u8; 32] = arr("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    let nonce: [u8; 24] = arr("404142434445464748494a4b4c4d4e4f5051525354555657");
    let plaintext = unhex(
        "4c616469657320616e642047656e746c656d656e206f662074686520636c617373206f66202739393a204966204920636f756c64206f6666657220796f75206f6e6c79206f6e652074697020666f7220746865206675747572652c2073756e73637265656e20776f756c642062652069742e",
    );
    let aad = unhex("50515253c0c1c2c3c4c5c6c7");
    let expected = "bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb731c7f1b0b4aa6440bf3a82f4eda7e39ae64c6708c54c216cb96b72e1213b4522f8c9ba40db5d945b11b69b982c1bb9e3f3fac2bc369488f76b2383565d3fff921f9664c97637da9768812f615c68b13b52ec0875924c1c7987947deafd8780acf49";
    let sealed = chacha20poly1305::XChaCha20Poly1305::new(&key.into())
        .encrypt(
            &nonce.into(),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .unwrap();
    assert_eq!(hex::encode(&sealed), expected);
}

#[test]
fn hpke_matches_rfc_9180_a_2_1() {
    use hpke::aead::ChaCha20Poly1305;
    use hpke::kdf::HkdfSha256;
    use hpke::kem::X25519HkdfSha256;
    use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};

    let info = unhex("4f6465206f6e2061204772656369616e2055726e");
    let ikm_e = unhex("909a9b35d3dc4713a5e72a4da274b55d3d3821a37e5d099e74a647db583a904b");
    let ikm_r = unhex("1ac01f181fdf9f352797655161c58b75c656a6cc2716dcb66372da835542e1df");
    let plaintext = unhex("4265617574792069732074727574682c20747275746820626561757479");
    let aad = unhex("436f756e742d30");
    let expected_ct = "1c5250d8034ec2b784ba2cfd69dbdb8af406cfe3ff938e131f0def8c8b60b4db21993c62ce81883d2dd1b51a28";

    let (_, pk_r) = X25519HkdfSha256::derive_keypair(&ikm_r);
    assert_eq!(
        hex::encode(pk_r.to_bytes()),
        "4310ee97d88cc1f088a5576c77ab0cf5c3ac797f3d95139c6c84b5429c59662a"
    );
    // The RFC prints skRm before clamping; the crate keeps it clamped.
    let sk_rm = unhex("8057991eef8f1f1af18f4a9491d16a1ce333f695d4db8e38da75975c4478e0fb");
    let sk_r_rfc = <X25519HkdfSha256 as Kem>::PrivateKey::from_bytes(&sk_rm).unwrap();
    assert_eq!(
        X25519HkdfSha256::sk_to_pk(&sk_r_rfc).to_bytes(),
        pk_r.to_bytes()
    );

    let mut rng = Fixed::new(&ikm_e);
    let (enc, ct) =
        hpke::single_shot_seal_with_rng::<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256>(
            &OpModeS::Base,
            &pk_r,
            &info,
            &plaintext,
            &aad,
            &mut rng,
        )
        .unwrap();
    assert!(rng.is_empty());
    assert_eq!(
        hex::encode(enc.to_bytes()),
        "1afa08d3dec047a643885163f1180476fa7ddb54c6a8029ea33f95796bf2ac4a"
    );
    assert_eq!(hex::encode(&ct), expected_ct);

    let opened = hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256>(
        &OpModeR::Base,
        &sk_r_rfc,
        &enc,
        &info,
        &unhex(expected_ct),
        &aad,
    )
    .unwrap();
    assert_eq!(opened, plaintext);
}

// The account key.

#[test]
fn account_key_text_round_trips() {
    for seed in 0..64u8 {
        let key = AccountKey::from_bytes(&mut [seed.wrapping_mul(37); 16].map(|b| b ^ seed));
        let text = key.to_text();
        assert_eq!(text.len(), 5 + 7 * 5);
        assert!(text.starts_with("CHORD-"));
        assert_eq!(text.split('-').count(), 8);
        assert!(text.split('-').skip(1).all(|group| group.len() == 4));
        let parsed = AccountKey::parse(&text).unwrap();
        assert_eq!(parsed.as_bytes(), key.as_bytes());
    }
}

#[test]
fn account_key_parse_forgives_how_it_was_typed() {
    let key = test_key();
    let text = key.to_text().to_string();
    let typed = text.to_lowercase().replace('-', " ");
    assert_eq!(
        AccountKey::parse(&typed).unwrap().as_bytes(),
        key.as_bytes()
    );
    let bare = text.trim_start_matches("CHORD-");
    assert_eq!(AccountKey::parse(bare).unwrap().as_bytes(), key.as_bytes());
    let squeezed: String = text.chars().filter(|c| *c != '-').collect();
    assert_eq!(
        AccountKey::parse(&squeezed).unwrap().as_bytes(),
        key.as_bytes()
    );

    // I and L read as 1 and O as 0.
    let mut found = false;
    for seed in 0..=255u8 {
        let key = AccountKey::from_bytes(&mut [seed; 16]);
        let text = key.to_text().to_string();
        let body = &text[6..];
        if body.contains('1') || body.contains('0') {
            let typed = format!("CHORD-{}", body.replace('1', "l").replace('0', "O"));
            assert_eq!(
                AccountKey::parse(&typed).unwrap().as_bytes(),
                key.as_bytes()
            );
            let typed = format!("CHORD-{}", body.replace('1', "I"));
            assert_eq!(
                AccountKey::parse(&typed).unwrap().as_bytes(),
                key.as_bytes()
            );
            found = true;
        }
    }
    assert!(found);
}

#[test]
fn account_key_from_bytes_zeroizes_its_input() {
    let mut bytes = [0x5a; 16];
    let key = AccountKey::from_bytes(&mut bytes);
    assert_eq!(key.as_bytes(), &[0x5a; 16]);
    assert_eq!(bytes, [0; 16]);
}

#[test]
fn account_key_parse_keeps_a_bare_key_that_starts_with_chord() {
    // The first 25 bits spell C, H, 0, R and D.
    let mut bytes = [0u8; 16];
    bytes[..4].copy_from_slice(&[0x64, 0x41, 0x86, 0x80]);
    let key = AccountKey::from_bytes(&mut bytes.clone());
    let text = key.to_text().to_string();
    assert!(text.starts_with("CHORD-CH0R-D"));
    // Typed without the prefix and with the letter O for the zero.
    let bare = text[6..].replacen('0', "O", 1);
    assert!(bare.starts_with("CHOR-D"));
    assert_eq!(AccountKey::parse(&bare).unwrap().as_bytes(), &bytes);
    assert_eq!(AccountKey::parse(&text).unwrap().as_bytes(), &bytes);
}

#[test]
fn account_key_parse_tells_mistyped_from_malformed() {
    let text = test_key().to_text().to_string();
    let alphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

    // Every single-character change in the body fails, and most as a checksum.
    let mut checksum_failures = 0;
    for (position, original) in text.char_indices().skip(6).filter(|(_, c)| *c != '-') {
        for replacement in alphabet.chars().filter(|c| *c != original) {
            let mut typed = text.clone();
            typed.replace_range(position..position + 1, &replacement.to_string());
            let error = AccountKey::parse(&typed).err();
            if error == Some(KeyTextError::Checksum) {
                checksum_failures += 1;
                assert!(error.unwrap().is_mistyped());
            }
        }
    }
    // A 12-bit checksum lets about one in 4096 changes through.
    assert!(checksum_failures > 28 * 31 * 99 / 100);

    let short = &text[..text.len() - 1];
    let error = AccountKey::parse(short).unwrap_err();
    assert_eq!(error, KeyTextError::Length { found: 27 });
    assert!(!error.is_mistyped());

    let long = format!("{text}A");
    assert_eq!(
        AccountKey::parse(&long).unwrap_err(),
        KeyTextError::Length { found: 29 }
    );

    let mut bad = text.clone();
    bad.replace_range(6..7, "U");
    let error = AccountKey::parse(&bad).unwrap_err();
    assert_eq!(error, KeyTextError::Character { position: 0 });
    assert!(!error.is_mistyped());
    assert_eq!(
        AccountKey::parse("").unwrap_err(),
        KeyTextError::Length { found: 0 }
    );
}

#[test]
fn secrets_never_print() {
    let key = test_key();
    let secrets = key.derive(&account());
    assert_eq!(format!("{key:?}"), "AccountKey(..)");
    assert_eq!(format!("{:?}", secrets.kek), "Kek(..)");
    let keys = test_keys();
    assert_eq!(format!("{:?}", keys.latest()), "EpochKey(2, ..)");
    let code = PairingCode::parse("123456").unwrap();
    assert_eq!(format!("{code:?}"), "PairingCode(..)");
    // A key text error does not show the character that was typed.
    let error = AccountKey::parse("CHORD-U000-0000-0000-0000-0000-0000-0000").unwrap_err();
    assert!(!format!("{error:?}").contains('U'));
    assert!(!error.to_string().contains('U'));
    let device = device_keys_from([0x33; 32], [0x44; 32], [0x55; 32]);
    let printed = format!("{device:?}");
    assert!(!printed.contains(&format!("{:?}", [0x33u8; 32])));
    for secret in ["51, 51, 51", "68, 68, 68", "85, 85, 85"] {
        assert!(!printed.contains(secret), "{printed}");
    }
    assert_eq!(format!("{:?}", device.secrets()), "DeviceSecrets(..)");
    let printed = format!("{:?}", secrets.ask);
    for info in [
        &b"chord account v1 signing"[..],
        b"chord account v1 signing ml-dsa-65",
    ] {
        assert!(!printed.contains(&hex::encode(*hkdf32(key.as_bytes(), &ACCOUNT, info))));
    }
}

#[test]
fn check_tells_another_key() {
    let key = test_key();
    let aspk = key.derive(&account()).aspk();
    assert!(key.check(&account(), &aspk).is_ok());
    let other = AccountKey::from_bytes(&mut [0x5a; 16]);
    assert_eq!(
        other.check(&account(), &aspk).unwrap_err(),
        Error::WrongAccountKey
    );
    // The same key under another account derives another ASPK.
    assert_eq!(
        key.check(&id(0xa1), &aspk).unwrap_err(),
        Error::WrongAccountKey
    );
}

// Padding.

#[test]
fn padme_matches_the_paper() {
    let cases = [
        (0, 0),
        (1, 1),
        (2, 2),
        (8, 8),
        (9, 10),
        (10, 10),
        (11, 12),
        (17, 18),
        (100, 104),
        (1000, 1024),
        (1025, 1088),
        (10_000, 10_240),
        (65_537, 67_584),
    ];
    for (len, padded) in cases {
        assert_eq!(padme(len), padded, "padme({len})");
    }
    for len in 0..5000 {
        let padded = padme(len);
        assert!(padded >= len);
        // Padmé never adds more than about 12% for these sizes.
        assert!(padded - len <= len / 8 + 1, "padme({len}) = {padded}");
    }
}

#[test]
fn record_padding_round_trips_and_refuses_bad_padding() {
    for len in 0..300 {
        let plaintext = fill(0x7b, len);
        let padded = pad_record(&plaintext);
        assert_eq!(padded.len(), padme(len + 1));
        assert_eq!(unpad_record(&padded).unwrap(), &plaintext[..]);
    }
    assert_eq!(unpad_record(&[]), Err(Error::Malformed("record padding")));
    assert_eq!(
        unpad_record(&[0, 0]),
        Err(Error::Malformed("record padding"))
    );
    assert_eq!(
        unpad_record(&[1, 2, 0]),
        Err(Error::Malformed("record padding"))
    );
}

#[test]
fn labels_pad_to_64_and_cut_at_a_character() {
    let padded = pad_label("Work laptop");
    assert_eq!(padded.len(), envelope::LABEL_SIZE);
    assert_eq!(unpad_label(&padded).unwrap(), "Work laptop");

    let long = "a".repeat(100);
    assert_eq!(unpad_label(&pad_label(&long)).unwrap(), "a".repeat(63));

    // 62 ASCII bytes and a three-byte character: the character is dropped.
    let name = format!("{}€", "b".repeat(62));
    assert_eq!(unpad_label(&pad_label(&name)).unwrap(), "b".repeat(62));
    let name = format!("{}€x", "c".repeat(60));
    assert_eq!(
        unpad_label(&pad_label(&name)).unwrap(),
        format!("{}€", "c".repeat(60))
    );

    assert_eq!(
        unpad_label(&padded[..63]),
        Err(Error::Malformed("label padding"))
    );
    let mut not_text = fill(0, 64);
    not_text[0] = 0xff;
    not_text[1] = 0x80;
    assert_eq!(unpad_label(&not_text), Err(Error::Malformed("label text")));
}

// The keyring.

#[test]
fn keyring_round_trips_with_older_keys() {
    let secrets = test_key().derive(&account());
    let keys = test_keys().next_with(&mut Fixed::new(&fill(0x33, 32)));
    let sealed = keyring::seal(&secrets.kek, &account(), &keys);
    assert_eq!(sealed.latest, 3);
    assert_eq!(
        sealed.older.iter().map(|o| o.epoch).collect::<Vec<_>>(),
        [1, 2]
    );

    let opened = keyring::open(&secrets.kek, &account(), &sealed, 3).unwrap();
    let epochs: Vec<_> = opened.iter().map(EpochKey::epoch).collect();
    assert_eq!(epochs, [1, 2, 3]);
    for epoch in 1..=3 {
        assert_eq!(
            opened.get(epoch).unwrap().as_bytes(),
            keys.get(epoch).unwrap().as_bytes()
        );
    }
    assert!(opened.get(4).is_none());
    assert!(keyring::open(&secrets.kek, &account(), &sealed, 0).is_ok());
}

#[test]
fn keyring_refuses_a_rollback() {
    let secrets = test_key().derive(&account());
    let sealed = keyring::seal(&secrets.kek, &account(), &test_keys());
    assert_eq!(
        keyring::open(&secrets.kek, &account(), &sealed, 3).unwrap_err(),
        Error::Rollback { latest: 2, seen: 3 }
    );
}

#[test]
fn keyring_refuses_tampering() {
    let secrets = test_key().derive(&account());
    let kek = &secrets.kek;
    let sealed = keyring::seal(kek, &account(), &test_keys());

    let other = AccountKey::from_bytes(&mut [0x5a; 16]).derive(&account());
    assert_eq!(
        keyring::open(&other.kek, &account(), &sealed, 0).unwrap_err(),
        Error::Open
    );
    assert_eq!(
        keyring::open(kek, &id(0xa1), &sealed, 0).unwrap_err(),
        Error::Open
    );

    flip_each_bit(sealed.wrapped.as_slice(), |changed| {
        let mut ring = sealed.clone();
        ring.wrapped = Bytes::from(changed.to_vec());
        assert!(keyring::open(kek, &account(), &ring, 0).is_err());
    });
    flip_each_bit(sealed.older[0].wrapped.as_slice(), |changed| {
        let mut ring = sealed.clone();
        ring.older[0].wrapped = Bytes::from(changed.to_vec());
        assert!(keyring::open(kek, &account(), &ring, 0).is_err());
    });

    // The slot names a different epoch from the one sealed in it.
    let mut ring = sealed.clone();
    ring.latest = 3;
    assert_eq!(
        keyring::open(kek, &account(), &ring, 0).unwrap_err(),
        Error::Malformed("keyring slot epoch")
    );

    // An older key moved to another epoch's slot.
    let keys = test_keys().next_with(&mut Fixed::new(&fill(0x33, 32)));
    let three = keyring::seal(kek, &account(), &keys);
    let mut ring = three.clone();
    ring.older[0].epoch = 2;
    ring.older[1].epoch = 1;
    assert_eq!(
        keyring::open(kek, &account(), &ring, 0).unwrap_err(),
        Error::Malformed("keyring slot epoch")
    );
    let mut ring = three.clone();
    ring.older.swap(0, 1);
    assert!(keyring::open(kek, &account(), &ring, 0).is_ok());
    let mut ring = three.clone();
    ring.older[1] = ring.older[0].clone();
    assert_eq!(
        keyring::open(kek, &account(), &ring, 0).unwrap_err(),
        Error::Malformed("keyring repeats an epoch")
    );
    let mut ring = three.clone();
    ring.older[1].epoch = 3;
    assert_eq!(
        keyring::open(kek, &account(), &ring, 0).unwrap_err(),
        Error::Malformed("keyring older epoch")
    );
    let mut ring = three;
    ring.latest = 0;
    assert_eq!(
        keyring::open(kek, &account(), &ring, 0).unwrap_err(),
        Error::Malformed("keyring epoch 0")
    );

    // An older key under the newest of another keyring does not open.
    let mut ring = sealed.clone();
    let other_keys = EpochKeys::first_with(&mut Fixed::new(&fill(0x55, 32)))
        .next_with(&mut Fixed::new(&fill(0x66, 32)));
    let other_ring = keyring::seal(kek, &account(), &other_keys);
    ring.older = other_ring.older;
    assert_eq!(
        keyring::open(kek, &account(), &ring, 0).unwrap_err(),
        Error::Open
    );
}

#[test]
fn epoch_keys_from_keys_checks_epochs() {
    let keys = EpochKeys::from_keys(vec![
        EpochKey::from_bytes(2, &mut [2; 32]),
        EpochKey::from_bytes(1, &mut [1; 32]),
    ])
    .unwrap();
    assert_eq!(keys.latest().epoch(), 2);
    assert_eq!(
        EpochKeys::from_keys(vec![]).unwrap_err(),
        Error::Malformed("no epoch keys")
    );
    assert_eq!(
        EpochKeys::from_keys(vec![
            EpochKey::from_bytes(2, &mut [2; 32]),
            EpochKey::from_bytes(2, &mut [3; 32]),
            EpochKey::from_bytes(3, &mut [3; 32]),
        ])
        .unwrap_err(),
        Error::Malformed("keyring repeats an epoch")
    );
}

// Envelopes.

fn record_place<'a>(account: &'a Id) -> RecordPlace<'a> {
    RecordPlace {
        account,
        kind: "project",
        id: "proj_1",
        version: 4,
        schema: 1,
    }
}

#[test]
fn records_round_trip_and_refuse_tampering() {
    let keys = test_keys();
    let acct = account();
    let place = record_place(&acct);
    let json = br#"{"name":"chord"}"#;
    let sealed = envelope::seal_record(&keys, &place, json).unwrap();
    assert_eq!(epoch_of(&sealed).unwrap(), 2);
    assert_eq!(sealed.len(), 29 + padme(json.len() + 1) + 16);
    assert_eq!(open_record(&keys, &place, &sealed).unwrap(), json);

    flip_each_bit(&sealed, |changed| {
        assert!(open_record(&keys, &place, changed).is_err());
    });
    for len in 0..sealed.len() {
        assert!(open_record(&keys, &place, &sealed[..len]).is_err());
    }
    assert_eq!(
        open_record(&keys, &place, &sealed[..44]).unwrap_err(),
        Error::Malformed("envelope")
    );

    let other_acct = id(0xa1);
    let places = [
        RecordPlace {
            account: &other_acct,
            ..place
        },
        RecordPlace {
            kind: "session",
            ..place
        },
        RecordPlace {
            id: "proj_2",
            ..place
        },
        RecordPlace {
            version: 5,
            ..place
        },
        RecordPlace { schema: 2, ..place },
    ];
    for wrong in places {
        assert_eq!(
            open_record(&keys, &wrong, &sealed).unwrap_err(),
            Error::Open
        );
    }

    // The envelope rewritten to say the older epoch.
    let mut rewritten = sealed.clone();
    rewritten[1..5].copy_from_slice(&1u32.to_be_bytes());
    assert_eq!(
        open_record(&keys, &place, &rewritten).unwrap_err(),
        Error::Open
    );
    rewritten[1..5].copy_from_slice(&9u32.to_be_bytes());
    assert_eq!(
        open_record(&keys, &place, &rewritten).unwrap_err(),
        Error::UnknownEpoch(9)
    );
    let mut versioned = sealed.clone();
    versioned[0] = 0x02;
    assert_eq!(
        open_record(&keys, &place, &versioned).unwrap_err(),
        Error::Malformed("envelope version")
    );

    // Another account's keys.
    let other = EpochKeys::first_with(&mut Fixed::new(&fill(0x55, 32)))
        .next_with(&mut Fixed::new(&fill(0x66, 32)));
    assert_eq!(
        open_record(&other, &place, &sealed).unwrap_err(),
        Error::Open
    );

    let bad = RecordPlace {
        kind: "Project",
        ..place
    };
    assert_eq!(
        envelope::seal_record(&keys, &bad, json).unwrap_err(),
        Error::Name("kind")
    );
    let bad = RecordPlace { id: "a/b", ..place };
    assert_eq!(
        envelope::seal_record(&keys, &bad, json).unwrap_err(),
        Error::Name("record id")
    );
    assert_eq!(
        open_record(&keys, &bad, &sealed).unwrap_err(),
        Error::Name("record id")
    );
}

#[test]
fn tombstones_round_trip_and_bind_their_place() {
    let keys = test_keys();
    let acct = account();
    let place = record_place(&acct);
    let json = br#"{"t":"0001764316800000-0003"}"#;
    let sealed = envelope::seal_tombstone(&keys, &place, json).unwrap();
    assert_eq!(epoch_of(&sealed).unwrap(), 2);
    assert_eq!(sealed.len(), 29 + padme(json.len() + 1) + 16);
    assert_eq!(open_tombstone(&keys, &place, &sealed).unwrap(), json);

    flip_each_bit(&sealed, |changed| {
        assert!(open_tombstone(&keys, &place, changed).is_err());
    });
    let other_acct = id(0xa1);
    let places = [
        RecordPlace {
            account: &other_acct,
            ..place
        },
        RecordPlace {
            kind: "session",
            ..place
        },
        RecordPlace {
            id: "proj_2",
            ..place
        },
        RecordPlace {
            version: 5,
            ..place
        },
        RecordPlace { schema: 2, ..place },
    ];
    for wrong in places {
        assert_eq!(
            open_tombstone(&keys, &wrong, &sealed).unwrap_err(),
            Error::Open
        );
    }
    let mut rewritten = sealed.clone();
    rewritten[1..5].copy_from_slice(&9u32.to_be_bytes());
    assert_eq!(
        open_tombstone(&keys, &place, &rewritten).unwrap_err(),
        Error::UnknownEpoch(9)
    );
    let bad = RecordPlace { id: "a/b", ..place };
    assert_eq!(
        envelope::seal_tombstone(&keys, &bad, json).unwrap_err(),
        Error::Name("record id")
    );
}

#[test]
fn a_record_never_opens_as_a_tombstone_nor_a_tombstone_as_a_record() {
    let keys = test_keys();
    let acct = account();
    let place = record_place(&acct);
    let json = br#"{"t":"0001764316800000-0003"}"#;
    let record = envelope::seal_record(&keys, &place, json).unwrap();
    assert_eq!(
        open_tombstone(&keys, &place, &record).unwrap_err(),
        Error::Open
    );
    let tombstone = envelope::seal_tombstone(&keys, &place, json).unwrap();
    assert_eq!(
        open_record(&keys, &place, &tombstone).unwrap_err(),
        Error::Open
    );
}

#[test]
fn old_epochs_still_open_after_a_new_one() {
    let acct = account();
    let place = record_place(&acct);
    let first = EpochKeys::first_with(&mut Fixed::new(&fill(0x11, 32)));
    let sealed = envelope::seal_record(&first, &place, b"{}").unwrap();
    assert_eq!(epoch_of(&sealed).unwrap(), 1);
    let next = first.next();
    assert_eq!(open_record(&next, &place, &sealed).unwrap(), b"{}");
    let resealed = envelope::seal_record(&next, &place, b"{}").unwrap();
    assert_eq!(epoch_of(&resealed).unwrap(), 2);
    assert_eq!(
        open_record(&first, &place, &resealed).unwrap_err(),
        Error::UnknownEpoch(2)
    );
}

#[test]
fn labels_bind_the_device() {
    let keys = test_keys();
    let acct = account();
    let sealed = envelope::seal_label(&keys, &acct, &id(0xd1), "Studio Mac");
    assert_eq!(sealed.len(), 29 + 64 + 16);
    assert_eq!(
        open_label(&keys, &acct, &id(0xd1), &sealed).unwrap(),
        "Studio Mac"
    );
    assert_eq!(
        open_label(&keys, &acct, &id(0xd2), &sealed).unwrap_err(),
        Error::Open
    );
    assert_eq!(
        open_label(&keys, &id(0xa1), &id(0xd1), &sealed).unwrap_err(),
        Error::Open
    );
    flip_each_bit(&sealed, |changed| {
        assert!(open_label(&keys, &acct, &id(0xd1), changed).is_err());
    });
    // Every name seals to the same length.
    let short = envelope::seal_label(&keys, &acct, &id(0xd1), "");
    assert_eq!(short.len(), sealed.len());
}

#[test]
fn segments_round_trip_and_bind_their_place() {
    let keys = test_keys();
    let acct = account();
    let session = id(0x5e);
    let place = SegmentPlace {
        account: &acct,
        session: &session,
        seq: 7,
        base: false,
    };
    let archive = b"line one\nline two\n".repeat(200);
    let sealed = envelope::seal_segment(&keys, &place, &archive).unwrap();
    assert!(sealed.len() < archive.len());
    assert_eq!(open_segment(&keys, &place, &sealed).unwrap(), archive);

    let other_session = id(0x5f);
    let other_acct = id(0xa1);
    for wrong in [
        SegmentPlace { seq: 8, ..place },
        SegmentPlace {
            base: true,
            ..place
        },
        SegmentPlace {
            session: &other_session,
            ..place
        },
        SegmentPlace {
            account: &other_acct,
            ..place
        },
    ] {
        assert_eq!(
            open_segment(&keys, &wrong, &sealed).unwrap_err(),
            Error::Open
        );
    }
    flip_each_bit(&sealed[..40], |changed| {
        let mut whole = changed.to_vec();
        whole.extend_from_slice(&sealed[40..]);
        assert!(open_segment(&keys, &place, &whole).is_err());
    });
    for len in [0, 1, 28, 44, 45, sealed.len() - 1] {
        assert!(open_segment(&keys, &place, &sealed[..len]).is_err());
    }

    // A record's key does not open a segment, even with the bytes in place.
    let not_zstd = envelope::seal_asset(&keys, &acct, &session, b"not zstd");
    assert_eq!(
        open_segment(&keys, &place, &not_zstd).unwrap_err(),
        Error::Open
    );
}

#[test]
fn segments_are_capped_at_the_largest_archive() {
    let keys = test_keys();
    let acct = account();
    let session = id(0x5e);
    let place = SegmentPlace {
        account: &acct,
        session: &session,
        seq: 7,
        base: false,
    };
    let largest = vec![0; MAX_ARCHIVE];
    let sealed = envelope::seal_segment(&keys, &place, &largest).unwrap();
    assert_eq!(
        open_segment(&keys, &place, &sealed).unwrap().len(),
        MAX_ARCHIVE
    );

    let too_large = vec![0; MAX_ARCHIVE + 1];
    assert_eq!(
        envelope::seal_segment(&keys, &place, &too_large).unwrap_err(),
        Error::Malformed("segment too large")
    );

    // A writer that skips the check makes a small frame that expands past
    // the cap, and the reader stops at the cap.
    let bomb = zstd::encode_all(&too_large[..], 19).unwrap();
    assert!(bomb.len() < 64 * 1024);
    let sealed = seal_compressed_segment_with(&mut rng::os(), &keys, &place, &bomb).unwrap();
    assert_eq!(
        open_segment(&keys, &place, &sealed).unwrap_err(),
        Error::Malformed("segment too large")
    );
}

#[test]
fn segments_refuse_a_window_above_the_cap() {
    use std::io::Write;

    let keys = test_keys();
    let acct = account();
    let session = id(0x5e);
    let place = SegmentPlace {
        account: &acct,
        session: &session,
        seq: 7,
        base: false,
    };
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 3).unwrap();
    encoder
        .set_parameter(zstd::stream::raw::CParameter::WindowLog(27))
        .unwrap();
    encoder.write_all(b"a small archive").unwrap();
    let wide = encoder.finish().unwrap();
    let sealed = seal_compressed_segment_with(&mut rng::os(), &keys, &place, &wide).unwrap();
    assert_eq!(
        open_segment(&keys, &place, &sealed).unwrap_err(),
        Error::Malformed("segment compression")
    );
}

#[test]
fn assets_round_trip_and_bind_their_id() {
    let keys = test_keys();
    let acct = account();
    let bytes = fill(0x89, 1000);
    let sealed = envelope::seal_asset(&keys, &acct, &id(0xa5), &bytes);
    assert_eq!(sealed.len(), 29 + 1000 + 16);
    assert_eq!(open_asset(&keys, &acct, &id(0xa5), &sealed).unwrap(), bytes);
    assert_eq!(
        open_asset(&keys, &acct, &id(0xa6), &sealed).unwrap_err(),
        Error::Open
    );
    flip_each_bit(&sealed[..64], |changed| {
        let mut whole = changed.to_vec();
        whole.extend_from_slice(&sealed[64..]);
        assert!(open_asset(&keys, &acct, &id(0xa5), &whole).is_err());
    });
    let mut cut = sealed.clone();
    cut.pop();
    assert_eq!(
        open_asset(&keys, &acct, &id(0xa5), &cut).unwrap_err(),
        Error::Open
    );
}

#[test]
fn content_keys_differ_by_kind_and_epoch() {
    let keys = test_keys();
    let acct = account();
    let one = keys.get(1).unwrap();
    let two = keys.get(2).unwrap();
    let infos: [&[u8]; 5] = [
        b"chord record v1 project",
        b"chord record v1 session",
        b"chord device label v1",
        b"chord transcript v1",
        b"chord asset v1",
    ];
    let mut seen = std::collections::BTreeSet::new();
    for info in infos {
        assert!(seen.insert(*content_key(one, &acct, info)));
        assert!(seen.insert(*content_key(two, &acct, info)));
        assert!(seen.insert(*content_key(two, &id(0xa1), info)));
    }
}

#[test]
fn transcript_head_is_built_as_the_design_says() {
    let session = id(0x5e);
    let segments = [(3u32, [0x01u8; 32]), (4, [0x02; 32])];
    let mut by_hand = Vec::new();
    by_hand.extend_from_slice(&24u32.to_be_bytes());
    by_hand.extend_from_slice(b"chord transcript head v1");
    by_hand.extend_from_slice(&16u32.to_be_bytes());
    by_hand.extend_from_slice(session.as_bytes());
    for (seq, sha) in segments {
        by_hand.extend_from_slice(&seq.to_be_bytes());
        by_hand.extend_from_slice(&sha);
    }
    let expected: [u8; 32] = sha2::Digest::finalize(sha2::Digest::chain_update(
        <sha2::Sha256 as sha2::Digest>::new(),
        &by_hand,
    ))
    .into();
    assert_eq!(transcript_head(&session, segments), expected);
    assert_ne!(
        transcript_head(&session, [segments[1], segments[0]]),
        expected
    );
    assert_ne!(transcript_head(&id(0x5f), segments), expected);
    assert_eq!(
        segment_sha256(b""),
        <[u8; 32]>::try_from(unhex(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        ))
        .unwrap()
    );
}

// Devices.

fn device_keys(seed: u8) -> DeviceKeys {
    device_keys_from([seed; 32], [seed ^ 0x55; 32], [seed ^ 0xff; 32])
}

fn certificate_for(secrets: &AccountSecrets, device: &Id, keys: &DeviceKeys) -> DeviceCertificate {
    certify(
        &secrets.ask,
        &account(),
        device,
        &keys.dsk_public(),
        &keys.dxk_public(),
        1_700_000_000,
    )
}

#[test]
fn certificates_verify_and_refuse_tampering() {
    let secrets = test_key().derive(&account());
    let aspk = secrets.aspk();
    let keys = device_keys(0x0d);
    let cert = certificate_for(&secrets, &id(0xd1), &keys);
    assert_eq!(
        verify_certificate(&aspk, &account(), &id(0xd1), &cert),
        Ok(())
    );

    let mut bytes = Vec::new();
    for part in [&b"chord device v2"[..], &ACCOUNT, id(0xd1).as_bytes()] {
        bytes.extend_from_slice(&(part.len() as u32).to_be_bytes());
        bytes.extend_from_slice(part);
    }
    bytes.extend_from_slice(keys.dsk_public().ed25519.as_bytes());
    bytes.extend_from_slice(keys.dsk_public().ml_dsa_65.as_bytes());
    bytes.extend_from_slice(keys.dxk_public().as_bytes());
    bytes.extend_from_slice(&1_700_000_000u64.to_be_bytes());
    assert_eq!(bytes.len(), 3_267);
    assert_eq!(cert.signing_bytes(), bytes);

    // A valid certificate listed as another device.
    assert_eq!(
        verify_certificate(&aspk, &account(), &id(0xd2), &cert),
        Err(Error::OtherDevice)
    );
    let mut swapped = cert.clone();
    swapped.device_id = id(0xd2);
    assert_eq!(
        verify_certificate(&aspk, &account(), &id(0xd2), &swapped),
        Err(Error::Signature)
    );
    let mut tampered = cert.clone();
    tampered.dxk = device_keys(0x0e).dxk_public();
    assert_eq!(
        verify_certificate(&aspk, &account(), &id(0xd1), &tampered),
        Err(Error::Signature)
    );
    let mut tampered = cert.clone();
    tampered.created += 1;
    assert_eq!(
        verify_certificate(&aspk, &account(), &id(0xd1), &tampered),
        Err(Error::Signature)
    );

    // Signed by another account's key.
    let foreign = AccountKey::from_bytes(&mut [0x5a; 16]).derive(&account());
    let forged = certificate_for(&foreign, &id(0xd1), &keys);
    assert_eq!(
        verify_certificate(&aspk, &account(), &id(0xd1), &forged),
        Err(Error::Signature)
    );

    // A certificate from another account, valid there.
    let other_account = id(0xa1);
    let theirs = test_key().derive(&other_account);
    let other = certify(
        &theirs.ask,
        &other_account,
        &id(0xd1),
        &keys.dsk_public(),
        &keys.dxk_public(),
        1,
    );
    assert_eq!(
        verify_certificate(&theirs.aspk(), &other_account, &id(0xd1), &other),
        Ok(())
    );
    assert_eq!(
        verify_certificate(&theirs.aspk(), &account(), &id(0xd1), &other),
        Err(Error::OtherAccount)
    );
    let mut moved = other.clone();
    moved.account_id = account();
    assert_eq!(
        verify_certificate(&theirs.aspk(), &account(), &id(0xd1), &moved),
        Err(Error::Signature)
    );
}

#[test]
fn device_keys_round_trip_through_their_secrets() {
    let keys = DeviceKeys::generate();
    let again = DeviceKeys::from_secrets(&keys.secrets());
    assert_eq!(again.dsk_public(), keys.dsk_public());
    assert_eq!(again.dxk_public(), keys.dxk_public());
    assert_ne!(keys.dsk_public(), DeviceKeys::generate().dsk_public());
}

/// A certificate or statement must carry both halves of a signature that
/// verifies: each half corrupted, each half taken from another valid
/// signature over other bytes, and a malformed ML-DSA encoding are refused.
#[test]
fn hybrid_signatures_need_both_halves() {
    let secrets = test_key().derive(&account());
    let aspk = secrets.aspk();
    let cert = certificate_for(&secrets, &id(0xd1), &device_keys(0x0d));
    let other = certificate_for(&secrets, &id(0xd2), &device_keys(0x0e));
    let check =
        |signature: &HybridSignature| verify_hybrid(&aspk, &cert.signing_bytes(), signature);
    assert_eq!(check(&cert.signature), Ok(()));

    for half in 0..2 {
        let mut corrupted = cert.signature.clone();
        match half {
            0 => corrupted.ed25519.0[10] ^= 1,
            _ => corrupted.ml_dsa_65.0[10] ^= 1,
        }
        assert_eq!(check(&corrupted), Err(Error::Signature));
    }
    let mut ed25519_from_other = cert.signature.clone();
    ed25519_from_other.ed25519 = other.signature.ed25519;
    assert_eq!(check(&ed25519_from_other), Err(Error::Signature));
    let mut ml_dsa_from_other = cert.signature.clone();
    ml_dsa_from_other.ml_dsa_65 = other.signature.ml_dsa_65;
    assert_eq!(check(&ml_dsa_from_other), Err(Error::Signature));

    // The hint's last bytes count the hints per polynomial and must not
    // decrease; a count above ω does not decode.
    let mut malformed = cert.signature.clone();
    *malformed.ml_dsa_65.0.last_mut().unwrap() = 0xff;
    assert_eq!(check(&malformed), Err(Error::Signature));

    // Both halves verify only under the matching halves of the key.
    let foreign = AccountKey::from_bytes(&mut [0x5a; 16])
        .derive(&account())
        .aspk();
    for half in 0..2 {
        let mut mixed = aspk.clone();
        match half {
            0 => mixed.ed25519 = foreign.ed25519,
            _ => mixed.ml_dsa_65 = foreign.ml_dsa_65,
        }
        assert_eq!(
            verify_hybrid(&mixed, &cert.signing_bytes(), &cert.signature),
            Err(Error::Signature)
        );
    }

    // The bytes a v1 certificate signed, under the same keys, do not verify.
    let mut v1 = cert.signing_bytes();
    v1[4 + 14] = b'1';
    assert_eq!(
        verify_hybrid(&aspk, &v1, &cert.signature),
        Err(Error::Signature)
    );
}

// A new account key.

struct Fleet {
    key: AccountKey,
    secrets: AccountSecrets,
    keys: EpochKeys,
    devices: Vec<(Id, DeviceKeys)>,
    list: DeviceList,
}

fn listed(device: &Id, certificate: DeviceCertificate) -> Device {
    Device {
        id: *device,
        certificate,
        platform: Platform::Macos,
        chord_version: "1.0.0".into(),
        label: Bytes::from(Vec::new()),
        registered: 1,
        last_seen: 2,
        current: false,
        added_by: None,
        collects_messages: false,
        collects_parts: false,
    }
}

fn fleet() -> Fleet {
    let key = test_key();
    let secrets = key.derive(&account());
    let devices: Vec<_> = (1..=3u8).map(|n| (id(0xd0 + n), device_keys(n))).collect();
    let list = DeviceList {
        rotation_device_proof: None,
        devices: devices
            .iter()
            .map(|(device, keys)| listed(device, certificate_for(&secrets, device, keys)))
            .collect(),
        version: 9,
        removals: Default::default(),
    };
    Fleet {
        key,
        secrets,
        keys: test_keys(),
        devices,
        list,
    }
}

#[test]
fn plan_sorts_the_devices() {
    let fleet = fleet();
    let mut list = fleet.list.clone();
    // A device listed under another id than its certificate names.
    let mut misfiled = list.devices[1].clone();
    misfiled.id = id(0xe1);
    list.devices.push(misfiled);
    // A device certified by another account key.
    let foreign = AccountKey::from_bytes(&mut [0x5a; 16]).derive(&account());
    let stranger = device_keys(0x0f);
    list.devices.push(listed(
        &id(0xe2),
        certificate_for(&foreign, &id(0xe2), &stranger),
    ));
    let mut removed = RemovedDevices::default();
    removed.insert(id(0xd3));

    let mut plan = plan(&fleet.secrets.aspk(), &account(), &list, &removed);
    let kept: Vec<_> = plan.keep().iter().map(|c| c.device_id).collect();
    assert_eq!(kept, [id(0xd1), id(0xd2)]);
    assert_eq!(
        plan.left_out(),
        [
            (id(0xd3), LeftOut::Removed),
            (id(0xe1), LeftOut::Certificate),
            (id(0xe2), LeftOut::Certificate),
        ]
    );
    assert_eq!(plan.devices_version(), 9);
    assert!(plan.leave_out(&id(0xd2)));
    assert!(!plan.leave_out(&id(0xd2)));
    assert_eq!(plan.left_out().last(), Some(&(id(0xd2), LeftOut::ByUser)));

    let bytes = removed.to_bytes();
    assert_eq!(RemovedDevices::from_bytes(&bytes).unwrap(), removed);
    assert_eq!(
        RemovedDevices::from_bytes(&bytes[..15]).unwrap_err(),
        Error::Malformed("removed devices")
    );
}

#[test]
fn rotation_reaches_the_other_devices() {
    let fleet = fleet();
    let mut removed = RemovedDevices::default();
    removed.insert(id(0xd3));
    let plan = plan(&fleet.secrets.aspk(), &account(), &fleet.list, &removed);
    let mut rotation = rotation::rotate(
        &plan,
        &fleet.secrets,
        &fleet.keys,
        &fleet.end(),
        &id(0xd1),
        1_800_000_000,
    )
    .unwrap();
    rotation::approve(
        &mut rotation.request.statement,
        id(0xd1),
        &fleet.devices[0].1,
    );
    assert_eq!(rotation.left_out, [id(0xd3)]);
    let request = &rotation.request;
    assert_eq!(request.devices_version, 9);
    assert_eq!(request.statement.from_epoch, 2);
    assert_eq!(request.statement.to_epoch, 3);
    assert_eq!(request.statement.aspk, rotation.secrets.aspk());
    assert_ne!(rotation.key.as_bytes(), fleet.key.as_bytes());
    // No key is sealed to the rotating device or to the removed one.
    let sealed_to: Vec<_> = request.sealed.iter().map(|s| s.device_id).collect();
    assert_eq!(sealed_to, [id(0xd2)]);
    // The new certificates verify under the new ASPK and keep their keys.
    assert_eq!(request.certificates.len(), 2);
    for (cert, old) in request.certificates.iter().zip(plan.keep()) {
        assert_eq!(
            verify_certificate(&rotation.secrets.aspk(), &account(), &cert.device_id, cert),
            Ok(())
        );
        assert_eq!(
            verify_certificate(&fleet.secrets.aspk(), &account(), &cert.device_id, cert),
            Err(Error::Signature)
        );
        assert_eq!(
            (&cert.dsk, &cert.dxk, cert.created),
            (&old.dsk, &old.dxk, old.created)
        );
    }

    // Device 2 sees the keys the server now returns.
    let account_keys = AccountKeys {
        aspk: rotation.secrets.aspk(),
        keyring: request.keyring.clone(),
        rotations: vec![request.statement.clone()],
    };
    let end = verify_chain(&fleet.secrets.aspk(), &account(), 2, &account_keys).unwrap();
    assert_eq!(
        end,
        ChainEnd {
            epoch: 3,
            aspk: rotation.secrets.aspk()
        }
    );
    let (device, keys) = &fleet.devices[1];
    let (key, secrets) =
        open_sealed_key(keys, &account(), device, &end, &request.sealed[0].key).unwrap();
    assert_eq!(key.as_bytes(), rotation.key.as_bytes());
    let opened = keyring::open(&secrets.kek, &account(), &account_keys.keyring, 2).unwrap();
    let epochs: Vec<_> = opened.iter().map(EpochKey::epoch).collect();
    assert_eq!(epochs, [1, 2, 3]);
    for epoch in 1..=2 {
        assert_eq!(
            opened.get(epoch).unwrap().as_bytes(),
            fleet.keys.get(epoch).unwrap().as_bytes()
        );
    }

    // Opened by a device it was not sealed to, or for another device id.
    let (other, other_keys) = &fleet.devices[2];
    let sealed = &request.sealed[0].key;
    assert_eq!(
        open_sealed_key(other_keys, &account(), other, &end, sealed).unwrap_err(),
        Error::Open
    );
    assert_eq!(
        open_sealed_key(keys, &account(), other, &end, sealed).unwrap_err(),
        Error::Open
    );
    let mut later = sealed.clone();
    later.epoch = 4;
    assert_eq!(
        open_sealed_key(keys, &account(), device, &end, &later).unwrap_err(),
        Error::Chain("the sealed key is for another epoch")
    );
    // The key the server holds for this device is from before the chain's
    // end: a later rotation left the device out.
    let mut earlier = sealed.clone();
    earlier.epoch = 2;
    assert_eq!(
        open_sealed_key(keys, &account(), device, &end, &earlier).unwrap_err(),
        Error::Removed
    );
    let mut tampered = sealed.clone();
    tampered.ciphertext.0[0] ^= 1;
    assert_eq!(
        open_sealed_key(keys, &account(), device, &end, &tampered).unwrap_err(),
        Error::Open
    );
    let mut tampered = sealed.clone();
    tampered.enc.0[0] ^= 1;
    assert_eq!(
        open_sealed_key(keys, &account(), device, &end, &tampered).unwrap_err(),
        Error::Open
    );
    // A chain that ends at another ASPK than the sealed key derives.
    let wrong_end = ChainEnd {
        aspk: fleet.secrets.aspk(),
        ..end.clone()
    };
    assert_eq!(
        open_sealed_key(keys, &account(), device, &wrong_end, sealed).unwrap_err(),
        Error::WrongAccountKey
    );

    assert_eq!(
        rotation::rotate(
            &plan,
            &fleet.secrets,
            &fleet.keys,
            &fleet.end(),
            &id(0xd3),
            1
        )
        .unwrap_err(),
        Error::Malformed("the rotating device is not kept")
    );

    // Secrets or epoch keys that do not match the chain this machine trusts.
    let rotated = end_of(&rotation.secrets, &rotation.keys);
    assert_eq!(
        rotation::rotate(&plan, &fleet.secrets, &fleet.keys, &rotated, &id(0xd1), 1).unwrap_err(),
        Error::Chain("the old key is not the trusted chain's")
    );
    let stale = ChainEnd {
        epoch: 3,
        ..fleet.end()
    };
    assert_eq!(
        rotation::rotate(&plan, &fleet.secrets, &fleet.keys, &stale, &id(0xd1), 1).unwrap_err(),
        Error::Chain("the epoch keys are not at the trusted chain's end")
    );
}

/// The chain end a machine holding `secrets` and `keys` trusts.
fn end_of(secrets: &AccountSecrets, keys: &EpochKeys) -> ChainEnd {
    ChainEnd {
        epoch: keys.latest().epoch(),
        aspk: secrets.aspk(),
    }
}

fn verify_chain(
    trusted: &super::wire::SigningPublicKey,
    account: &Id,
    epoch: u32,
    keys: &AccountKeys,
) -> Result<ChainEnd, Error> {
    rotation::verify_chain(
        trusted,
        account,
        epoch,
        keys,
        &[(id(0xd1), device_keys(1).dsk_public())].into(),
        &RemovedDevices::default(),
    )
}

fn rotate_once(fleet: &Fleet, old: &AccountSecrets, keys: &EpochKeys) -> rotation::Rotation {
    let plan = plan(
        &old.aspk(),
        &account(),
        &fleet.list_under(old),
        &RemovedDevices::default(),
    );
    let mut made = rotation::rotate(
        &plan,
        old,
        keys,
        &end_of(old, keys),
        &id(0xd1),
        1_800_000_000,
    )
    .unwrap();
    rotation::approve(&mut made.request.statement, id(0xd1), &fleet.devices[0].1);
    made
}

impl Fleet {
    fn end(&self) -> ChainEnd {
        end_of(&self.secrets, &self.keys)
    }

    /// The device list as it reads once every device is certified by `secrets`.
    fn list_under(&self, secrets: &AccountSecrets) -> DeviceList {
        DeviceList {
            rotation_device_proof: None,
            devices: self
                .devices
                .iter()
                .map(|(device, keys)| listed(device, certificate_for(secrets, device, keys)))
                .collect(),
            version: self.list.version,
            removals: Default::default(),
        }
    }
}

#[test]
fn rotation_chains_verify_and_refuse_forgeries() {
    let fleet = fleet();
    let first = rotate_once(&fleet, &fleet.secrets, &fleet.keys);
    let second = rotate_once(&fleet, &first.secrets, &first.keys);
    let statements = vec![
        first.request.statement.clone(),
        second.request.statement.clone(),
    ];
    let keys = AccountKeys {
        aspk: second.secrets.aspk(),
        keyring: second.request.keyring.clone(),
        rotations: statements.clone(),
    };
    let trusted = fleet.secrets.aspk();
    let end = verify_chain(&trusted, &account(), 2, &keys).unwrap();
    assert_eq!(end.epoch, 4);
    assert_eq!(end.aspk, second.secrets.aspk());

    // A machine that already holds epoch 3 checks only the last statement.
    let from_three = AccountKeys {
        rotations: statements[1..].to_vec(),
        ..keys.clone()
    };
    assert!(verify_chain(&first.secrets.aspk(), &account(), 3, &from_three).is_ok());
    assert_eq!(
        verify_chain(&trusted, &account(), 3, &from_three).unwrap_err(),
        Error::Signature
    );
    // Statements that start below the epoch this machine holds.
    assert_eq!(
        verify_chain(&first.secrets.aspk(), &account(), 3, &keys).unwrap_err(),
        Error::Chain("a statement starts at another epoch")
    );

    // Two machines that each rotate from epoch 2 sign two valid statements,
    // and the chain accepts whichever one the server serves.
    let rival = rotate_once(&fleet, &fleet.secrets, &fleet.keys);
    assert_ne!(rival.secrets.aspk(), first.secrets.aspk());
    for rotation in [&first, &rival] {
        let served = AccountKeys {
            aspk: rotation.secrets.aspk(),
            keyring: rotation.request.keyring.clone(),
            rotations: vec![rotation.request.statement.clone()],
        };
        let end = verify_chain(&trusted, &account(), 2, &served).unwrap();
        assert_eq!(end.aspk, rotation.secrets.aspk());
    }

    // A statement signed by a key the server made up.
    let forger = AccountKey::from_bytes(&mut [0x5a; 16]).derive(&account());
    let mut forged = statements[1].clone();
    forged.aspk = forger.aspk();
    forged.signature = forge(&first.secrets, &forged);
    let mut rotations = statements.clone();
    rotations[1] = forged.clone();
    let tampered = AccountKeys {
        aspk: forger.aspk(),
        rotations,
        ..keys.clone()
    };
    assert_eq!(
        verify_chain(&trusted, &account(), 2, &tampered),
        Err(Error::Signature)
    );
    let mut self_signed = forged.clone();
    self_signed.signature = forge(&forger, &self_signed);
    let mut rotations = statements.clone();
    rotations[1] = self_signed;
    let tampered = AccountKeys {
        aspk: forger.aspk(),
        rotations,
        ..keys.clone()
    };
    assert_eq!(
        verify_chain(&trusted, &account(), 2, &tampered).unwrap_err(),
        Error::Signature
    );
    let mut swapped_aspk = statements.clone();
    swapped_aspk[1].aspk = forger.aspk();
    let tampered = AccountKeys {
        aspk: forger.aspk(),
        rotations: swapped_aspk,
        ..keys.clone()
    };
    assert_eq!(
        verify_chain(&trusted, &account(), 2, &tampered).unwrap_err(),
        Error::Signature
    );

    // A missing statement, a skipped epoch, a wrong end and a rollback.
    let missing = AccountKeys {
        rotations: statements[..1].to_vec(),
        ..keys.clone()
    };
    assert_eq!(
        verify_chain(&trusted, &account(), 2, &missing).unwrap_err(),
        Error::Chain("the statements end below the keyring's epoch")
    );
    let skipped = AccountKeys {
        rotations: statements[1..].to_vec(),
        ..keys.clone()
    };
    assert_eq!(
        verify_chain(&trusted, &account(), 2, &skipped).unwrap_err(),
        Error::Chain("a statement starts at another epoch")
    );
    let mut jump = statements[0].clone();
    jump.to_epoch = 4;
    jump.signature = forge(&fleet.secrets, &jump);
    let jumped = AccountKeys {
        aspk: first.secrets.aspk(),
        rotations: vec![jump],
        ..keys.clone()
    };
    assert_eq!(
        verify_chain(&trusted, &account(), 2, &jumped).unwrap_err(),
        Error::Chain("a statement skips an epoch")
    );
    let wrong_aspk = AccountKeys {
        aspk: first.secrets.aspk(),
        ..keys.clone()
    };
    assert_eq!(
        verify_chain(&trusted, &account(), 2, &wrong_aspk).unwrap_err(),
        Error::Chain("the statements end at another ASPK")
    );
    assert_eq!(
        verify_chain(&trusted, &account(), 5, &keys).unwrap_err(),
        Error::Rollback { latest: 4, seen: 5 }
    );
    let mut elsewhere = statements.clone();
    elsewhere[0].account_id = id(0xa1);
    let other = AccountKeys {
        rotations: elsewhere,
        ..keys.clone()
    };
    assert_eq!(
        verify_chain(&trusted, &account(), 2, &other).unwrap_err(),
        Error::OtherAccount
    );
    let none = AccountKeys {
        aspk: trusted.clone(),
        keyring: fleet_keyring(&fleet),
        rotations: vec![],
    };
    assert!(verify_chain(&trusted, &account(), 2, &none).is_ok());
}

fn forge(signer: &AccountSecrets, statement: &RotationStatement) -> HybridSignature {
    signer
        .ask
        .sign_with(&mut rng::os(), &statement.signing_bytes())
}

fn fleet_keyring(fleet: &Fleet) -> super::wire::Keyring {
    keyring::seal(&fleet.secrets.kek, &account(), &fleet.keys)
}

// Pairing.

fn pairing_ids() -> PairingIds {
    PairingIds {
        account: account(),
        pairing: id(0x9a),
        joiner: id(0xd9),
    }
}

#[test]
fn pairing_succeeds_with_the_code() {
    let key = test_key();
    let aspk = key.derive(&account()).aspk();
    let ids = pairing_ids();
    let (joiner, code, start) = Joiner::start(ids);
    assert_eq!(start.msg_a.len(), 33);
    let typed = PairingCode::parse(&code.display()).unwrap();
    let answer =
        pairing::approve(&key, &ids, &id(0xd1), &typed, &start.msg_a, &start.xwing).unwrap();
    let (joined, secrets) = joiner.finish(&aspk, &id(0xd1), &answer).unwrap();
    assert_eq!(joined.as_bytes(), key.as_bytes());
    assert_eq!(secrets.aspk(), aspk);
}

#[test]
fn pairing_fails_with_a_wrong_code() {
    let key = test_key();
    let aspk = key.derive(&account()).aspk();
    let ids = pairing_ids();
    let (joiner, code, start) = Joiner::start(ids);
    let wrong = if code.digits() == "000000" {
        "000001"
    } else {
        "000000"
    };
    let answer = pairing::approve(
        &key,
        &ids,
        &id(0xd1),
        &PairingCode::parse(wrong).unwrap(),
        &start.msg_a,
        &start.xwing,
    )
    .unwrap();
    let error = joiner.finish(&aspk, &id(0xd1), &answer).unwrap_err();
    assert_eq!(error, PairingError::Mismatch);
    assert_eq!(error.outcome(), super::wire::PairingOutcome::Mismatch);
}

#[test]
fn pairing_fails_with_a_swapped_message() {
    let key = test_key();
    let aspk = key.derive(&account()).aspk();
    let ids = pairing_ids();
    let (joiner, code, start) = Joiner::start(ids);

    // The answer to another pairing's message, with the same code.
    let (_, _, other) = Joiner::start(ids);
    let theirs =
        pairing::approve(&key, &ids, &id(0xd1), &code, &other.msg_a, &start.xwing).unwrap();
    let ours = pairing::approve(&key, &ids, &id(0xd1), &code, &start.msg_a, &start.xwing).unwrap();
    let swapped = AnswerPairing {
        msg_b: theirs.msg_b.clone(),
        enc: ours.enc,
        sealed: ours.sealed,
    };
    assert_eq!(
        joiner.finish(&aspk, &id(0xd1), &swapped).unwrap_err(),
        PairingError::Mismatch
    );

    // The answer read back as coming from another approver.
    let (joiner, code, start) = Joiner::start(ids);
    let answer =
        pairing::approve(&key, &ids, &id(0xd1), &code, &start.msg_a, &start.xwing).unwrap();
    assert_eq!(
        joiner.finish(&aspk, &id(0xd2), &answer).unwrap_err(),
        PairingError::Mismatch
    );

    // The approver binds another joiner or pairing.
    for other in [
        PairingIds {
            joiner: id(0xda),
            ..ids
        },
        PairingIds {
            pairing: id(0x9b),
            ..ids
        },
    ] {
        let (joiner, code, start) = Joiner::start(ids);
        let answer =
            pairing::approve(&key, &other, &id(0xd1), &code, &start.msg_a, &start.xwing).unwrap();
        assert_eq!(
            joiner.finish(&aspk, &id(0xd1), &answer).unwrap_err(),
            PairingError::Mismatch
        );
    }

    // A machine that holds another account key.
    let (joiner, code, start) = Joiner::start(ids);
    let other_key = AccountKey::from_bytes(&mut [0x5a; 16]);
    let answer = pairing::approve(
        &other_key,
        &ids,
        &id(0xd1),
        &code,
        &start.msg_a,
        &start.xwing,
    )
    .unwrap();
    assert_eq!(
        joiner.finish(&aspk, &id(0xd1), &answer).unwrap_err(),
        PairingError::Mismatch
    );

    // A seal or an encapsulation changed on the way.
    for change in 0..2 {
        let (joiner, code, start) = Joiner::start(ids);
        let mut answer =
            pairing::approve(&key, &ids, &id(0xd1), &code, &start.msg_a, &start.xwing).unwrap();
        match change {
            0 => answer.sealed.0[30] ^= 1,
            _ => answer.enc.0[0] ^= 1,
        }
        assert_eq!(
            joiner.finish(&aspk, &id(0xd1), &answer).unwrap_err(),
            PairingError::Mismatch
        );
    }

    // A server that swaps the joiner's X-Wing key for one of its own, to
    // open the seal itself, breaks the code's agreement: the key's hash is
    // in identity A.
    let (joiner, code, start) = Joiner::start(ids);
    let (_, _, servers) = Joiner::start(ids);
    let answer =
        pairing::approve(&key, &ids, &id(0xd1), &code, &start.msg_a, &servers.xwing).unwrap();
    assert_eq!(
        joiner.finish(&aspk, &id(0xd1), &answer).unwrap_err(),
        PairingError::Mismatch
    );
}

#[test]
fn pairing_refuses_bad_messages() {
    let key = test_key();
    let aspk = key.derive(&account()).aspk();
    let ids = pairing_ids();
    let code = PairingCode::parse("123456").unwrap();
    let (_, _, start) = Joiner::start(ids);
    let msg_a = start.msg_a.clone();

    let approve = |msg: &[u8]| pairing::approve(&key, &ids, &id(0xd1), &code, msg, &start.xwing);
    let mut wrong_side = msg_a.clone();
    wrong_side[0] = b'B';
    let identity = {
        let mut m = vec![b'A', 1];
        m.extend_from_slice(&[0; 31]);
        m
    };
    // A point of order 2: (0, -1).
    let order_two = {
        let mut m = vec![b'A'];
        let mut y = [0xffu8; 32];
        y[0] = 0xec;
        y[31] = 0x7f;
        m.extend_from_slice(&y);
        m
    };
    // y = p + 1, the non-canonical encoding of y = 1.
    let non_canonical = {
        let mut m = vec![b'A'];
        let mut y = [0xffu8; 32];
        y[0] = 0xee;
        y[31] = 0x7f;
        m.extend_from_slice(&y);
        m
    };
    for bad in [
        &wrong_side[..],
        &msg_a[..32],
        &[msg_a.as_slice(), &[0]].concat(),
        &identity,
        &order_two,
        &non_canonical,
        &[],
    ] {
        assert_eq!(approve(bad).unwrap_err(), PairingError::BadMessage);
    }

    let (joiner, _, _) = Joiner::start(ids);
    let mut answer = approve(&msg_a).unwrap();
    let mut msg_b = answer.msg_b.as_slice().to_vec();
    msg_b[0] = b'A';
    answer.msg_b = Bytes::from(msg_b);
    assert_eq!(
        joiner.finish(&aspk, &id(0xd1), &answer).unwrap_err(),
        PairingError::BadMessage
    );
}

#[test]
fn pairing_codes_are_six_digits() {
    // Draws at or above the bound are drawn again.
    let mut rng = fixed(&[
        &u32::MAX.to_le_bytes(),
        &4_294_000_000u32.to_le_bytes(),
        &4_293_999_999u32.to_le_bytes(),
    ]);
    let code = PairingCode::generate_with(&mut rng);
    assert!(rng.is_empty());
    assert_eq!(code.digits(), "999999");
    let mut rng = Fixed::new(&482_913u32.to_le_bytes());
    let code = PairingCode::generate_with(&mut rng);
    assert_eq!(code.digits(), "482913");
    assert_eq!(&*code.display(), "482 913");
    let mut rng = Fixed::new(&7u32.to_le_bytes());
    assert_eq!(PairingCode::generate_with(&mut rng).digits(), "000007");

    assert_eq!(
        PairingCode::parse(" 482 913 ").unwrap().digits(),
        code.digits()
    );
    assert!(PairingCode::parse("48291").is_none());
    assert!(PairingCode::parse("4829134").is_none());
    assert!(PairingCode::parse("48291a").is_none());
    assert!(PairingCode::parse("482-913").is_none());
    assert_eq!(PairingCode::generate().digits().len(), 6);
}

// This module's own vectors, pinned in `vectors.json`. Set
// `CHORD_WRITE_ACCOUNT_VECTORS=1` to write the file from the code.

fn h(bytes: impl AsRef<[u8]>) -> Value {
    Value::String(hex::encode(bytes))
}

fn signing_key_json(key: &super::wire::SigningPublicKey) -> Value {
    json!({ "ed25519": h(key.ed25519.as_bytes()), "ml_dsa_65": h(key.ml_dsa_65.as_bytes()) })
}

fn signature_json(signature: &HybridSignature) -> Value {
    json!({
        "ed25519": h(signature.ed25519.as_bytes()),
        "ml_dsa_65": h(signature.ml_dsa_65.as_bytes()),
    })
}

fn computed_vectors() -> Value {
    let acct = account();
    let key = test_key();
    let secrets = key.derive(&acct);

    let first = fill(0x11, 32);
    let second = fill(0x22, 32);
    let keys = test_keys();
    let keyring_nonces = [fill(0x31, 24), fill(0x32, 24)];
    let mut rng = fixed(&[&keyring_nonces[0], &keyring_nonces[1]]);
    let ring = keyring::seal_with(&mut rng, &secrets.kek, &acct, &keys);
    assert!(rng.is_empty());

    let nonce = fill(0x4e, 24);
    let place = record_place(&acct);
    let json = br#"{"name":"chord"}"#;
    let record = seal_record_with(&mut Fixed::new(&nonce), &keys, &place, json).unwrap();
    let tombstone_json = br#"{"t":"0001764316800000-0003"}"#;
    let tombstone =
        seal_tombstone_with(&mut Fixed::new(&nonce), &keys, &place, tombstone_json).unwrap();
    let label = seal_label_with(
        &mut Fixed::new(&nonce),
        &keys,
        &acct,
        &id(0xd1),
        "Studio Mac",
    );
    let session = id(0x5e);
    let segment_place = SegmentPlace {
        account: &acct,
        session: &session,
        seq: 7,
        base: true,
    };
    let archive = b"line one\nline two\n";
    let segment =
        seal_segment_with(&mut Fixed::new(&nonce), &keys, &segment_place, archive).unwrap();
    let asset = seal_asset_with(
        &mut Fixed::new(&nonce),
        &keys,
        &acct,
        &id(0xa5),
        b"asset bytes",
    );

    let device = device_keys(0x0d);
    let cert_rnd = fill(0x5d, 32);
    let mut rng = Fixed::new(&cert_rnd);
    let cert = device::certify_with(
        &mut rng,
        &secrets.ask,
        &acct,
        &id(0xd1),
        &device.dsk_public(),
        &device.dxk_public(),
        1_700_000_000,
    );
    assert!(rng.is_empty());
    // Signatures that must be refused, each over the certificate's bytes.
    let other_device = device_keys(0x0e);
    let other_cert = device::certify_with(
        &mut Fixed::new(&cert_rnd),
        &secrets.ask,
        &acct,
        &id(0xd2),
        &other_device.dsk_public(),
        &other_device.dxk_public(),
        1_700_000_000,
    );
    let mut ed25519_corrupted = cert.signature.clone();
    ed25519_corrupted.ed25519.0[0] ^= 1;
    let mut ml_dsa_corrupted = cert.signature.clone();
    ml_dsa_corrupted.ml_dsa_65.0[0] ^= 1;
    let mut ed25519_swapped = cert.signature.clone();
    ed25519_swapped.ed25519 = other_cert.signature.ed25519;
    let mut ml_dsa_swapped = cert.signature.clone();
    ml_dsa_swapped.ml_dsa_65 = other_cert.signature.ml_dsa_65;
    let mut malformed_hint = cert.signature.clone();
    *malformed_hint.ml_dsa_65.0.last_mut().unwrap() = 0xff;
    let mut v1_bytes = cert.signing_bytes();
    v1_bytes[4 + 14] = b'1';
    let mut rng = Fixed::new(&cert_rnd);
    let v1_signature = secrets.ask.sign_with(&mut rng, &v1_bytes);

    // A rotation from device 1 that seals the new key to device 2.
    let fleet = fleet();
    let plan = plan(&secrets.aspk(), &acct, &fleet.list, &{
        let mut removed = RemovedDevices::default();
        removed.insert(id(0xd3));
        removed
    });
    let new_key = fill(0x6b, 16);
    let new_epoch = fill(0x33, 32);
    let rotation_nonces = [fill(0x71, 24), fill(0x72, 24), fill(0x73, 24)];
    let statement_rnd = fill(0x51, 32);
    let certificate_rnds = [fill(0x5a, 32), fill(0x5b, 32)];
    let encap = fill(0x7e, 64);
    let mut rng = fixed(&[
        &new_key,
        &new_epoch,
        &rotation_nonces[0],
        &rotation_nonces[1],
        &rotation_nonces[2],
        &statement_rnd,
        &certificate_rnds[0],
        &certificate_rnds[1],
        &encap,
    ]);
    let rotation = rotate_with(
        &mut rng,
        &plan,
        &secrets,
        &keys,
        &end_of(&secrets, &keys),
        &id(0xd1),
        1_800_000_000,
    )
    .unwrap();
    assert!(rng.is_empty());
    // Signatures that must be refused, each over the statement's bytes.
    let statement = &rotation.request.statement;
    let mut other_statement = statement.clone();
    other_statement.created += 1;
    other_statement.signature = secrets.ask.sign_with(
        &mut Fixed::new(&statement_rnd),
        &other_statement.signing_bytes(),
    );
    let mut statement_ed25519_corrupted = statement.signature.clone();
    statement_ed25519_corrupted.ed25519.0[0] ^= 1;
    let mut statement_ml_dsa_corrupted = statement.signature.clone();
    statement_ml_dsa_corrupted.ml_dsa_65.0[0] ^= 1;
    let mut statement_ed25519_swapped = statement.signature.clone();
    statement_ed25519_swapped.ed25519 = other_statement.signature.ed25519;
    let mut statement_ml_dsa_swapped = statement.signature.clone();
    statement_ml_dsa_swapped.ml_dsa_65 = other_statement.signature.ml_dsa_65;
    let mut statement_malformed_hint = statement.signature.clone();
    *statement_malformed_hint.ml_dsa_65.0.last_mut().unwrap() = 0xff;
    let mut statement_v1_bytes = statement.signing_bytes();
    statement_v1_bytes[4 + 13] = b'1';
    let statement_v1_signature = secrets
        .ask
        .sign_with(&mut Fixed::new(&statement_rnd), &statement_v1_bytes);

    // A pairing with both sides' random values written down.
    let code_draw = 482_913u32.to_le_bytes();
    let scalar_a = fill(0x0a, 64);
    let scalar_b = fill(0x0b, 64);
    let pairing_nonce = fill(0x9e, 24);
    let xwing_seed = fill(0x9c, 32);
    let pairing_encap = fill(0x9d, 64);
    let ids = pairing_ids();
    let mut joiner_rng = fixed(&[&code_draw, &xwing_seed, &scalar_a]);
    let (joiner, code, start) = Joiner::start_with(&mut joiner_rng, ids);
    assert!(joiner_rng.is_empty());
    let mut approver_rng = fixed(&[&scalar_b, &pairing_encap, &pairing_nonce]);
    let answer = pairing::approve_with(
        &mut approver_rng,
        &key,
        &ids,
        &id(0xd1),
        &code,
        &start.msg_a,
        &start.xwing,
    )
    .unwrap();
    assert!(approver_rng.is_empty());
    let (joined, _) = joiner.finish(&secrets.aspk(), &id(0xd1), &answer).unwrap();
    assert_eq!(joined.as_bytes(), key.as_bytes());

    let segments = [(7u32, segment_sha256(&segment)), (8, [0x88; 32])];

    json!({
        "account_id": h(ACCOUNT),
        "account_key": {
            "bytes": h(key.as_bytes()),
            "text": &*key.to_text(),
        },
        "derived": {
            "kek": h(secrets.kek.as_bytes()),
            "ask_seed": h(*hkdf32(key.as_bytes(), &ACCOUNT, b"chord account v1 signing")),
            "ask_ml_dsa_seed": h(*hkdf32(
                key.as_bytes(),
                &ACCOUNT,
                b"chord account v1 signing ml-dsa-65"
            )),
            "aspk": signing_key_json(&secrets.aspk()),
            "wrap_latest": h(*wrap_key_latest(&secrets.kek, &acct)),
            "wrap_older_from_epoch_2": h(*wrap_key_older(keys.latest().as_bytes(), &acct)),
            "wrap_latest_info": String::from_utf8_lossy(WRAP_LATEST_INFO),
            "wrap_older_info": String::from_utf8_lossy(WRAP_OLDER_INFO),
        },
        "padding": {
            "padme": [[9, padme(9)], [100, padme(100)], [1000, padme(1000)]],
            "record_17": h(&*pad_record(&fill(0x7b, 17))),
            "label": h(&*pad_label("Studio Mac")),
        },
        "keyring": {
            "epoch_1": h(&first),
            "epoch_2": h(&second),
            "nonces": [h(&keyring_nonces[0]), h(&keyring_nonces[1])],
            "latest": ring.latest,
            "wrapped": h(ring.wrapped.as_slice()),
            "older_1": h(ring.older[0].wrapped.as_slice()),
        },
        "envelope": {
            "nonce": h(&nonce),
            "record": {
                "kind": place.kind,
                "id": place.id,
                "version": place.version,
                "schema": place.schema,
                "json": h(json),
                "content_key": h(*content_key(keys.latest(), &acct, b"chord record v1 project")),
                "envelope": h(&record),
            },
            "tombstone": {
                "kind": place.kind,
                "id": place.id,
                "version": place.version,
                "schema": place.schema,
                "json": h(tombstone_json),
                "envelope": h(&tombstone),
            },
            "label": {
                "device": h(id(0xd1).as_bytes()),
                "name": "Studio Mac",
                "envelope": h(&label),
            },
            "segment": {
                "session": h(session.as_bytes()),
                "seq": 7,
                "base": true,
                "archive": h(archive),
                "envelope": h(&segment),
                "sha256": h(segment_sha256(&segment)),
            },
            "asset": {
                "asset": h(id(0xa5).as_bytes()),
                "bytes": h(b"asset bytes"),
                "envelope": h(&asset),
            },
            "transcript_head": {
                "segments": segments.iter().map(|(seq, sha)| json!([seq, h(sha)])).collect::<Vec<_>>(),
                "head": h(transcript_head(&session, segments)),
            },
        },
        "device": {
            "dsk_ed25519_seed": h([0x0du8; 32]),
            "dsk_ml_dsa_seed": h([0x0du8 ^ 0x55; 32]),
            "dxk_seed": h([0x0du8 ^ 0xff; 32]),
            "dsk": signing_key_json(&device.dsk_public()),
            "dxk": h(device.dxk_public().as_bytes()),
            "device_id": h(id(0xd1).as_bytes()),
            "created": 1_700_000_000u64,
            "signing_bytes": h(cert.signing_bytes()),
            "ml_dsa_rnd": h(&cert_rnd),
            "signature": signature_json(&cert.signature),
            "refused": {
                "ed25519_corrupted": signature_json(&ed25519_corrupted),
                "ml_dsa_corrupted": signature_json(&ml_dsa_corrupted),
                "ed25519_from_another_certificate": signature_json(&ed25519_swapped),
                "ml_dsa_from_another_certificate": signature_json(&ml_dsa_swapped),
                "ml_dsa_malformed_hint": signature_json(&malformed_hint),
                "over_v1_signing_bytes": signature_json(&v1_signature),
            },
        },
        "rotation": {
            "new_account_key": h(&new_key),
            "new_epoch_key": h(&new_epoch),
            "keyring_nonces": rotation_nonces.iter().map(h).collect::<Vec<_>>(),
            "statement_ml_dsa_rnd": h(&statement_rnd),
            "certificate_ml_dsa_rnds": certificate_rnds.iter().map(h).collect::<Vec<_>>(),
            "xwing_encap_randomness": h(&encap),
            "new_aspk": signing_key_json(&rotation.secrets.aspk()),
            "statement_signing_bytes": h(rotation.request.statement.signing_bytes()),
            "statement_signature": signature_json(&rotation.request.statement.signature),
            "statement_refused": {
                "ed25519_corrupted": signature_json(&statement_ed25519_corrupted),
                "ml_dsa_corrupted": signature_json(&statement_ml_dsa_corrupted),
                "ed25519_from_another_statement": signature_json(&statement_ed25519_swapped),
                "ml_dsa_from_another_statement": signature_json(&statement_ml_dsa_swapped),
                "ml_dsa_malformed_hint": signature_json(&statement_malformed_hint),
                "over_v1_signing_bytes": signature_json(&statement_v1_signature),
            },
            "keyring_wrapped": h(rotation.request.keyring.wrapped.as_slice()),
            "certificate_signatures": rotation.request.certificates.iter()
                .map(|c| signature_json(&c.signature)).collect::<Vec<_>>(),
            "sealed_to": h(rotation.request.sealed[0].device_id.as_bytes()),
            "sealed_enc": h(rotation.request.sealed[0].key.enc.as_bytes()),
            "sealed_ciphertext": h(rotation.request.sealed[0].key.ciphertext.as_bytes()),
        },
        "relay": relay_tests::relay_vectors(),
        "pairing": {
            "pairing_id": h(ids.pairing.as_bytes()),
            "joiner_id": h(ids.joiner.as_bytes()),
            "approver_id": h(id(0xd1).as_bytes()),
            "code_draw_le": h(code_draw),
            "code": code.digits(),
            "scalar_a_wide": h(&scalar_a),
            "scalar_b_wide": h(&scalar_b),
            "nonce": h(&pairing_nonce),
            "xwing_seed": h(&xwing_seed),
            "xwing_encap_randomness": h(&pairing_encap),
            "msg_a": h(&start.msg_a),
            "xwing": h(start.xwing.as_bytes()),
            "msg_b": h(answer.msg_b.as_slice()),
            "enc": h(answer.enc.as_bytes()),
            "sealed": h(answer.sealed.as_bytes()),
        },
    })
}

#[test]
fn pinned_vectors_match() {
    let computed = computed_vectors();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/account_crypto/vectors.json"
    );
    if std::env::var_os("CHORD_WRITE_ACCOUNT_VECTORS").is_some() {
        let text = serde_json::to_string_pretty(&computed).unwrap() + "\n";
        std::fs::write(path, text).unwrap();
        return;
    }
    let pinned: Value = serde_json::from_str(include_str!("vectors.json")).unwrap();
    assert_eq!(computed, pinned);
}

#[test]
fn pinned_vectors_open() {
    // The pinned envelopes open with the keys written beside them, so the
    // file checks a reimplementation both ways.
    let pinned: Value = serde_json::from_str(include_str!("vectors.json")).unwrap();
    if pinned.as_object().is_none_or(|o| o.is_empty()) {
        return;
    }
    let get = |path: &[&str]| -> Vec<u8> {
        let mut value = &pinned;
        for part in path {
            value = &value[*part];
        }
        unhex(value.as_str().unwrap())
    };
    let acct = account();
    let keys = EpochKeys::from_keys(vec![
        EpochKey::from_bytes(1, &mut arr(&hex::encode(get(&["keyring", "epoch_1"])))),
        EpochKey::from_bytes(2, &mut arr(&hex::encode(get(&["keyring", "epoch_2"])))),
    ])
    .unwrap();
    let record = get(&["envelope", "record", "envelope"]);
    assert_eq!(
        open_record(&keys, &record_place(&acct), &record).unwrap(),
        get(&["envelope", "record", "json"])
    );
    let tombstone = get(&["envelope", "tombstone", "envelope"]);
    assert_eq!(
        open_tombstone(&keys, &record_place(&acct), &tombstone).unwrap(),
        get(&["envelope", "tombstone", "json"])
    );
    let key = AccountKey::from_bytes(&mut arr(&hex::encode(get(&["account_key", "bytes"]))));
    let ring = super::wire::Keyring {
        latest: 2,
        wrapped: Bytes::from(get(&["keyring", "wrapped"])),
        older: vec![super::wire::OlderKey {
            epoch: 1,
            wrapped: Bytes::from(get(&["keyring", "older_1"])),
        }],
    };
    let opened = keyring::open(&key.derive(&acct).kek, &acct, &ring, 2).unwrap();
    assert_eq!(
        opened.get(1).unwrap().as_bytes()[..],
        get(&["keyring", "epoch_1"])[..]
    );

    // The certificate verifies against the pinned ASPK, and every refused
    // signature beside it does not.
    let signing_key = |path: &[&str]| super::wire::SigningPublicKey {
        ed25519: super::wire::Fixed::from(arr(&hex::encode(get(&[path, &["ed25519"]].concat())))),
        ml_dsa_65: super::wire::Fixed::from(arr(&hex::encode(get(
            &[path, &["ml_dsa_65"]].concat()
        )))),
    };
    let signature = |path: &[&str]| HybridSignature {
        ed25519: super::wire::Fixed::from(arr(&hex::encode(get(&[path, &["ed25519"]].concat())))),
        ml_dsa_65: super::wire::Fixed::from(arr(&hex::encode(get(
            &[path, &["ml_dsa_65"]].concat()
        )))),
    };
    let aspk = signing_key(&["derived", "aspk"]);
    let bytes = get(&["device", "signing_bytes"]);
    assert_eq!(
        verify_hybrid(&aspk, &bytes, &signature(&["device", "signature"])),
        Ok(())
    );
    let refused = pinned["device"]["refused"].as_object().unwrap();
    assert_eq!(refused.len(), 6);
    for name in refused.keys() {
        let mut bytes = bytes.clone();
        if name == "over_v1_signing_bytes" {
            bytes[4 + 14] = b'1';
            assert_eq!(
                verify_hybrid(&aspk, &bytes, &signature(&["device", "refused", name])),
                Ok(()),
                "the v1 signature is valid over the v1 bytes"
            );
            bytes[4 + 14] = b'2';
        }
        assert_eq!(
            verify_hybrid(&aspk, &bytes, &signature(&["device", "refused", name])),
            Err(Error::Signature),
            "{name}"
        );
    }

    // The statement verifies against the same ASPK, the one it rotates
    // from, and every refused signature beside it does not.
    let bytes = get(&["rotation", "statement_signing_bytes"]);
    assert_eq!(
        verify_hybrid(
            &aspk,
            &bytes,
            &signature(&["rotation", "statement_signature"])
        ),
        Ok(())
    );
    let refused = pinned["rotation"]["statement_refused"].as_object().unwrap();
    assert_eq!(refused.len(), 6);
    for name in refused.keys() {
        let path = ["rotation", "statement_refused", name];
        let mut bytes = bytes.clone();
        if name == "over_v1_signing_bytes" {
            bytes[4 + 13] = b'1';
            assert_eq!(
                verify_hybrid(&aspk, &bytes, &signature(&path)),
                Ok(()),
                "the v1 signature is valid over the v1 bytes"
            );
            bytes[4 + 13] = b'2';
        }
        assert_eq!(
            verify_hybrid(&aspk, &bytes, &signature(&path)),
            Err(Error::Signature),
            "{name}"
        );
    }

    // The sealed key opens with the device it was sealed to.
    let sealed = super::wire::SealedAccountKey {
        epoch: 3,
        enc: super::wire::Fixed::from(arr(&hex::encode(get(&["rotation", "sealed_enc"])))),
        ciphertext: super::wire::Fixed::from(arr(&hex::encode(get(&[
            "rotation",
            "sealed_ciphertext",
        ])))),
    };
    let end = ChainEnd {
        epoch: 3,
        aspk: signing_key(&["rotation", "new_aspk"]),
    };
    let (opened, _) = open_sealed_key(&device_keys(2), &acct, &id(0xd2), &end, &sealed).unwrap();
    assert_eq!(
        opened.as_bytes()[..],
        get(&["rotation", "new_account_key"])[..]
    );
    // One byte short does not parse as a sealed key.
    let short = json!({
        "epoch": 3,
        "enc": super::wire::Bytes::from(get(&["rotation", "sealed_enc"])[1..].to_vec()),
        "ciphertext": super::wire::Bytes::from(get(&["rotation", "sealed_ciphertext"])),
    });
    assert!(serde_json::from_value::<super::wire::SealedAccountKey>(short).is_err());

    relay_tests::relay_vectors_open(&pinned["relay"]);
}

#[test]
fn hmac_sha256_matches_rfc_4231() {
    use super::derive::hmac_sha256;

    // Test Case 1: 20-byte key of 0x0b, "Hi There".
    assert_eq!(
        hex::encode(hmac_sha256(&[0x0bu8; 20], b"Hi There")),
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
    );
    // Test Case 2: key "Jefe", "what do ya want for nothing?".
    assert_eq!(
        hex::encode(hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    // Test Case 6: 131-byte key (longer than one block).
    assert_eq!(
        hex::encode(hmac_sha256(
            &[0xaau8; 131],
            b"Test Using Larger Than Block-Size Key - Hash Key First"
        )),
        "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
    );
}

#[test]
fn project_id_is_deterministic_keyed_opaque_and_matches_known_vectors() {
    use super::derive::{hmac_sha256, PROJECT_ID_INFO};

    // The length-delimited encoding of a project identity.
    fn encoded(remote: &str, subpath: Option<&str>) -> Vec<u8> {
        let mut out = (remote.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(remote.as_bytes());
        match subpath {
            None => out.push(0),
            Some(sub) => {
                out.push(1);
                out.extend_from_slice(&(sub.len() as u32).to_be_bytes());
                out.extend_from_slice(sub.as_bytes());
            }
        }
        out
    }

    let key = test_key();
    let acct = account();
    let root = encoded("github.com/elva-labs/chord", None);
    let sub = encoded("github.com/elva-labs/chord", Some("apps/web"));

    // Independently computed full HKDF-SHA256 -> HMAC-SHA256 -> 16-byte hex vectors.
    let pid = key.project_id(&acct, &root);
    assert_eq!(pid, "e5d71e283c793e024d82383efb394988");
    assert_eq!(pid.len(), 32);
    assert!(super::wire::is_valid_record_id(&pid));
    assert!(!pid.contains("chord"));

    let sub_pid = key.project_id(&acct, &sub);
    assert_eq!(sub_pid, "23e829326b9b28d8094827f48232c1ab");
    assert_ne!(sub_pid, pid);

    // Matches the formula directly: first 16 bytes of HMAC-SHA256(HKDF(key, salt = account, info), hash_input).
    let derived = hkdf32(key.as_bytes(), acct.as_bytes(), PROJECT_ID_INFO);
    let expected = hex::encode(&hmac_sha256(&*derived, &root)[..16]);
    assert_eq!(pid, expected);

    // Same key and account yield the same id; another account, key or identity yields another.
    assert_eq!(key.project_id_key(&acct).id_bytes(&root), pid);
    assert_ne!(key.project_id(&id(0xb1), &root), pid);
    let other_key = AccountKey::from_bytes(&mut arr("ff0102030405060708090a0b0c0d0e0f"));
    assert_ne!(other_key.project_id(&acct, &root), pid);
    let other_repo = encoded("github.com/elva-labs/other", None);
    assert_ne!(key.project_id(&acct, &other_repo), pid);
    assert_eq!(
        format!("{:?}", key.project_id_key(&acct)),
        "ProjectIdKey(..)"
    );
}
