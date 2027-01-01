//! The phone pairing's messages: each formula recomputed here from the
//! design's text, a whole exchange pinned byte for byte so that a change to
//! the format fails, and every message a server could replace refused or
//! giving other digits.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};

use super::*;
use crate::account_crypto::device::certify_with;
use crate::account_crypto::rng::Fixed as FixedRng;
use crate::account_crypto::wire::{PhonePairingOffer, Platform};

fn id(n: u8) -> Id {
    Id::from([n; 16])
}

/// `len` bytes that start at `seed` and step by 7, as a generator's draws.
fn stream(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add((i as u8).wrapping_mul(7)))
        .collect()
}

fn lp(bytes: &[u8]) -> Vec<u8> {
    let mut out = (bytes.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(bytes);
    out
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hkdf(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(salt), ikm)
        .expand(info, &mut out)
        .unwrap();
    out
}

fn unseal(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    XChaCha20Poly1305::new(key.into())
        .decrypt(
            &XNonce::try_from(&sealed[..24]).unwrap(),
            Payload {
                msg: &sealed[24..],
                aad,
            },
        )
        .ok()
}

fn account_key() -> AccountKey {
    AccountKey::from_bytes(&mut [7; 16])
}

fn account() -> Id {
    id(0xa1)
}

fn desktop_ids() -> DesktopIds {
    DesktopIds {
        account: account(),
        desktop: id(0xd1),
        aspk_hash: aspk_hash(&account_key().derive(&account()).aspk()),
    }
}

fn phone_self() -> PhoneSelf<'static> {
    PhoneSelf {
        platform: Platform::Android,
        chord_version: "1.0.0",
        name: "Pixel 9",
    }
}

fn offer_of(desktop: &DesktopOffer) -> PhonePairingOffer {
    let open = desktop.request();
    PhonePairingOffer {
        commitment: open.commitment,
        xwing: open.xwing,
        expires: 300,
    }
}

fn profile() -> HandedProfile {
    HandedProfile {
        login: "octocat".into(),
        avatar: "https://avatars.example/u/1".into(),
    }
}

/// One whole exchange, every random byte from a fixed stream.
struct Exchange {
    desktop: DesktopOffer,
    phone: PhoneJoiner,
    revealed: Revealed,
    reveal: Reveal,
    answer: PhonePairingAnswer,
}

fn certificate_for(keys: &DeviceKeys, device: &Id) -> DeviceCertificate {
    let mut rng = FixedRng::new(&stream(0x50, 32));
    let certificate = certify_with(
        &mut rng,
        &account_key().derive(&account()).ask,
        &account(),
        device,
        &keys.dsk_public(),
        &keys.dxk_public(),
        1_764_316_800,
    );
    assert!(rng.is_empty());
    certificate
}

/// The newest epoch the desktop answers at.
const EPOCH: u32 = 3;

fn exchange() -> Exchange {
    let mut rng = FixedRng::new(&stream(0x10, 5 + 32 + 32));
    let desktop = DesktopOffer::open_with(&mut rng, desktop_ids());
    assert!(rng.is_empty());

    let mut rng = FixedRng::new(&stream(0x20, 96 + 32 + 32 + 64 + 24));
    let phone = PhoneJoiner::join_with(
        &mut rng,
        *desktop.pairing(),
        &offer_of(&desktop),
        &phone_self(),
    )
    .unwrap();
    assert!(rng.is_empty());

    let mut rng = FixedRng::new(&stream(0x30, 24));
    let revealed = desktop
        .reveal_with(&mut rng, phone.request(), "Studio iMac")
        .unwrap();
    assert!(rng.is_empty());
    let reveal = phone
        .open_reveal(revealed.reveal.sealed.as_slice())
        .unwrap();

    let device = id(0xe1);
    let mut rng = FixedRng::new(&stream(0x40, 64 + 24));
    let (enc, sealed) = desktop
        .answer_with(
            &mut rng,
            &revealed,
            &account_key(),
            EPOCH,
            &device,
            &profile(),
        )
        .unwrap();
    assert!(rng.is_empty());
    let answer = PhonePairingAnswer {
        enc,
        sealed,
        certificate: certificate_for(phone.device_keys(), &device),
    };
    Exchange {
        desktop,
        phone,
        revealed,
        reveal,
        answer,
    }
}

// The code and the link.

#[test]
fn a_code_writes_its_forty_bits_most_significant_first() {
    let code = |bytes: [u8; 5]| PhoneCode::generate_with(&mut FixedRng::new(&bytes));
    assert_eq!(code([0; 5]).as_str(), "00000000");
    assert_eq!(code([0xff; 5]).as_str(), "ZZZZZZZZ");
    // 0x0842108421 is 00001 repeated eight times.
    assert_eq!(code([0x08, 0x42, 0x10, 0x84, 0x21]).as_str(), "11111111");
    // The top five bits are the first character.
    assert_eq!(code([0xf8, 0, 0, 0, 0]).as_str(), "Z0000000");
    assert_eq!(code([0, 0, 0, 0, 0x1f]).as_str(), "0000000Z");
    let drawn = PhoneCode::generate();
    assert_eq!(drawn.as_str().len(), 8);
    assert_eq!(PhoneCode::parse(drawn.as_str()), Some(drawn));
}

#[test]
fn a_typed_code_ignores_case_spaces_and_hyphens_and_reads_look_alikes() {
    let code = PhoneCode::parse("HX4F9KQ2").unwrap();
    assert_eq!(code.display(), "HX4F 9KQ2");
    for typed in [
        "hx4f 9kq2",
        " HX4F-9KQ2 ",
        "h x 4 f - 9 k q 2",
        "Hx4f\t9Kq2",
    ] {
        assert_eq!(PhoneCode::parse(typed), Some(code), "{typed}");
    }
    assert_eq!(PhoneCode::parse("iIlLoO00").unwrap().as_str(), "11110000");
    for wrong in [
        "HX4F9KQ",
        "HX4F9KQ22",
        "HX4F9KQU",
        "HX4F_KQ2",
        "HX4F9KQ²",
        "",
    ] {
        assert_eq!(PhoneCode::parse(wrong), None, "{wrong}");
    }
}

#[test]
fn the_pairing_id_is_the_head_of_the_codes_hash() {
    let code = PhoneCode::parse("HX4F9KQ2").unwrap();
    let digest = sha(b"chord phone pairing v1HX4F9KQ2");
    assert_eq!(code.pairing_id().as_bytes()[..], digest[..16]);
    assert_eq!(hex::encode(code.pairing_id().as_bytes()), PINNED_PAIRING_ID);
    // Typed in any form, it names the same pairing.
    assert_eq!(
        PhoneCode::parse("hx4f-9kq2").unwrap().pairing_id(),
        code.pairing_id()
    );
}

#[test]
fn a_link_carries_the_version_the_code_and_the_commitment() {
    let code = PhoneCode::parse("HX4F9KQ2").unwrap();
    let commitment = Fixed::from([13; 32]);
    let made = link("https://account.example", &code, &commitment);
    assert_eq!(
        made,
        format!("https://account.example/phone#1.HX4F9KQ2.{commitment}")
    );
    assert_eq!(link("https://account.example/", &code, &commitment), made);
    assert_eq!(
        read_link(&made, "https://account.example"),
        Ok(Scanned { code, commitment })
    );
    assert_eq!(
        read_link(&format!(" {made}\n"), "https://account.example/"),
        Ok(Scanned { code, commitment })
    );
}

#[test]
fn a_link_is_taken_only_from_the_account_it_was_built_for() {
    let commitment = Fixed::<32>::from([13; 32]);
    let origin = "https://account.example";
    let other = [
        format!("https://evil.example/phone#1.HX4F9KQ2.{commitment}"),
        format!("http://account.example/phone#1.HX4F9KQ2.{commitment}"),
        format!("https://account.example:444/phone#1.HX4F9KQ2.{commitment}"),
        format!("https://sub.account.example/phone#1.HX4F9KQ2.{commitment}"),
    ];
    for link in other {
        assert_eq!(
            read_link(&link, origin),
            Err(LinkError::OtherIssuer),
            "{link}"
        );
    }
    let malformed = [
        format!("https://account.example/other#1.HX4F9KQ2.{commitment}"),
        format!("https://account.example/phone?x=1#1.HX4F9KQ2.{commitment}"),
        format!("https://account.example/phone#2.HX4F9KQ2.{commitment}"),
        format!("https://account.example/phone#1.hx4f9kq2.{commitment}"),
        format!("https://account.example/phone#1.HX4F-9KQ2.{commitment}"),
        format!("https://account.example/phone#1.HX4F9KQ2.{commitment}.x"),
        "https://account.example/phone#1.HX4F9KQ2.AAAA".to_string(),
        "https://account.example/phone".to_string(),
        "HX4F9KQ2".to_string(),
    ];
    for link in malformed {
        assert_eq!(
            read_link(&link, origin),
            Err(LinkError::Malformed),
            "{link}"
        );
    }
}

// The formulas, recomputed from the design's text.

#[test]
fn the_commitment_hashes_every_field_length_prefixed() {
    let e = exchange();
    let ids = desktop_ids();
    let open = e.desktop.request();
    let r = &stream(0x10, 69)[5..37];
    let expected = sha(&[
        lp(b"chord phone commit v1"),
        lp(e.desktop.pairing().as_bytes()),
        lp(ids.account.as_bytes()),
        lp(ids.desktop.as_bytes()),
        lp(&ids.aspk_hash),
        lp(open.xwing.as_bytes()),
        lp(r),
    ]
    .concat());
    assert_eq!(open.commitment.as_bytes(), &expected);
    assert_eq!(open.pairing_id, e.desktop.code().pairing_id());
    // H(ASPK) is the hash of the Ed25519 key followed by the ML-DSA-65 key.
    let aspk = account_key().derive(&account()).aspk();
    assert_eq!(
        ids.aspk_hash,
        sha(&[&aspk.ed25519.as_bytes()[..], &aspk.ml_dsa_65.as_bytes()[..]].concat())
    );
}

#[test]
fn the_join_is_sealed_under_ss1_to_the_commitment_and_the_phones_one_time_key() {
    let e = exchange();
    let join = e.phone.request();
    let pairing = e.desktop.pairing();
    let ss1: [u8; 32] = e
        .desktop
        .e_d
        .decapsulate(&x_wing::Ciphertext::from(*join.enc.as_bytes()))
        .into();
    let key = hkdf(&ss1, pairing.as_bytes(), b"chord phone join v1");
    let aad = [
        lp(b"chord phone join v1"),
        lp(pairing.as_bytes()),
        e.desktop.commitment().as_bytes().to_vec(),
        sha(join.xwing.as_bytes()).to_vec(),
        join.poll_hash.as_bytes().to_vec(),
    ]
    .concat();
    let plaintext = unseal(&key, &aad, join.sealed.as_slice()).unwrap();
    let keys = e.phone.device_keys();
    let mut expected = Vec::new();
    expected.extend_from_slice(keys.dsk_public().ed25519.as_bytes());
    expected.extend_from_slice(keys.dsk_public().ml_dsa_65.as_bytes());
    expected.extend_from_slice(keys.dxk_public().as_bytes());
    expected.extend(lp(b"android"));
    expected.extend(lp(b"1.0.0"));
    expected.extend_from_slice(b"Pixel 9\x80");
    expected.resize(expected.len() + 64 - 8, 0);
    assert_eq!(plaintext, expected);
    assert_eq!(
        join.poll_hash.as_bytes(),
        &sha(e.phone.secret().poll_secret.as_bytes())
    );
    // The join's bytes are the fields in order, the seal length-prefixed.
    assert_eq!(
        join.join_bytes(),
        [
            join.xwing.as_bytes().to_vec(),
            join.enc.as_bytes().to_vec(),
            join.poll_hash.as_bytes().to_vec(),
            lp(join.sealed.as_slice()),
        ]
        .concat()
    );
    assert_eq!(e.revealed.phone.name, "Pixel 9");
    assert_eq!(e.revealed.phone.platform, Platform::Android);
    assert_eq!(e.revealed.phone.chord_version, "1.0.0");
    assert_eq!(e.revealed.phone.dsk, keys.dsk_public());
    assert_eq!(e.revealed.phone.dxk, keys.dxk_public());
}

#[test]
fn the_reveal_is_two_hundred_bytes_sealed_under_ss1_to_the_join() {
    let e = exchange();
    let sealed = e.revealed.reveal.sealed.as_slice();
    assert_eq!(sealed.len(), 200);
    let pairing = e.desktop.pairing();
    let key = hkdf(
        &e.phone.ss1[..],
        pairing.as_bytes(),
        b"chord phone reveal v1",
    );
    let aad = [
        lp(b"chord phone reveal v1"),
        lp(pairing.as_bytes()),
        sha(&e.phone.request().join_bytes()).to_vec(),
    ]
    .concat();
    let plaintext = unseal(&key, &aad, sealed).unwrap();
    let ids = desktop_ids();
    let mut expected = stream(0x10, 69)[5..37].to_vec();
    expected.extend_from_slice(ids.account.as_bytes());
    expected.extend_from_slice(ids.desktop.as_bytes());
    expected.extend_from_slice(&ids.aspk_hash);
    expected.extend_from_slice(b"Studio iMac\x80");
    expected.resize(32 + 16 + 16 + 32 + 64, 0);
    assert_eq!(plaintext, expected);
    assert_eq!(e.reveal.account, account());
    assert_eq!(e.reveal.desktop, id(0xd1));
    assert_eq!(e.reveal.desktop_name, "Studio iMac");
}

#[test]
fn both_sides_derive_the_same_digits_from_the_commitment_r_and_the_join() {
    let e = exchange();
    let r = &stream(0x10, 69)[5..37];
    let digest = sha(&[
        lp(b"chord phone digits v1"),
        lp(e.desktop.commitment().as_bytes()),
        lp(r),
        lp(&sha(&e.phone.request().join_bytes())),
    ]
    .concat());
    let expected = u64::from_be_bytes(digest[..8].try_into().unwrap()) % 1_000_000;
    assert_eq!(e.revealed.digits.as_string(), format!("{expected:06}"));
    assert_eq!(e.reveal.digits, e.revealed.digits);
    assert_eq!(format!("{:?}", e.revealed.digits), "Digits(..)");
    let shown = e.reveal.digits.display();
    assert_eq!(shown.len(), 7);
    assert_eq!(&shown[3..4], " ");
}

#[test]
fn the_answer_is_sealed_under_both_secrets_bound_to_every_message() {
    let e = exchange();
    let pairing = e.desktop.pairing();
    let ss2: [u8; 32] = e
        .phone
        .e_p
        .decapsulate(&x_wing::Ciphertext::from(*e.answer.enc.as_bytes()))
        .into();
    let transcript = sha(&[
        lp(e.desktop.commitment().as_bytes()),
        lp(e.desktop.request().xwing.as_bytes()),
        lp(&e.phone.request().join_bytes()),
        lp(e.revealed.reveal.sealed.as_slice()),
        lp(e.answer.enc.as_bytes()),
    ]
    .concat());
    let key = hkdf(
        &[&e.phone.ss1[..], &ss2[..]].concat(),
        pairing.as_bytes(),
        &[&b"chord phone answer v1"[..], &transcript[..]].concat(),
    );
    let aad = [
        lp(b"chord phone answer v1"),
        lp(account().as_bytes()),
        lp(pairing.as_bytes()),
        lp(id(0xe1).as_bytes()),
        lp(id(0xd1).as_bytes()),
    ]
    .concat();
    let padded = unseal(&key, &aad, e.answer.sealed.as_slice()).unwrap();
    let plaintext = [
        vec![7u8; 16],
        EPOCH.to_be_bytes().to_vec(),
        lp(b"octocat"),
        lp(b"https://avatars.example/u/1"),
    ]
    .concat();
    let mut expected = plaintext.clone();
    expected.push(0x80);
    expected.resize(
        crate::account_crypto::envelope::padme(plaintext.len() + 1),
        0,
    );
    assert_eq!(padded, expected);

    let answered = e.phone.open_answer(&e.reveal, &e.answer).unwrap();
    assert_eq!(answered.account_key.as_bytes(), &[7; 16]);
    assert_eq!(answered.epoch, EPOCH);
    assert_eq!(
        answered.secrets.aspk(),
        account_key().derive(&account()).aspk()
    );
    assert_eq!(answered.certificate.device_id, id(0xe1));
    assert_eq!(answered.profile, profile());
}

// The pinned exchange: a change to any message's format fails here.

const PINNED_PAIRING_ID: &str = "9a55a686a464db4fcc91d005a1e89724";
/// Pinned from the exchange above. The join's seal is over 3 KB, so its
/// SHA-256 is pinned in its place, and the one-time keys' and `enc2`'s too.
const PINNED: [(&str, &str); 10] = [
    ("code", "20BHW99C"),
    ("pairing id", "2c70204de59379a57c3decf9d252cd92"),
    ("commitment", "744b21f5d222ac57c13d054c4df45f1b9dd2a09b2bb08590d6309f682c65581b"),
    ("e_d", "d338286bf17c7e7d6c83400bf9f179b1c5e2852834d1d296a7cb37e4d2bbe3ad"),
    ("join", "b8c9de9dbb4748543035f4410db296d9a6c1296e97892f78730d109f9dfd1507"),
    ("join seal", "56d0a819b95af73bdf1e5516952ef6ff3692c7f5cef61a9b6923b6b5aa8bf7de"),
    (
        "reveal seal",
        "30373e454c535a61686f767d848b9299a0a7aeb5bcc3cad175f629979f4c4a7934a84178b1fb88b278a886448a5f9feca4f2936c0b506f6c62a5d60ee6513fcf0e555bf5cfb7f1eaaf7463c63af2ae8dbae7fea0fcb82ca59dd526e1376f79a96c9557dfd4e0b7e07e79f91418d4a04f888e3313cbb99531419be3375c3ae68bfd6d947deaafdd3df2da32dd5dea191f701421171582d9bf6468b2ab5101cf2196944f51caa044093eb3248fc23455070a4534b9276f0b00bf4b4afe501dc2ad82c62e24ca544dea",
    ),
    ("digits", "245156"),
    ("answer enc", "33d9e3df6202b42225333fb80993799d3f7cc0dc4a8ad1e2a499c9af3daf58ac"),
    (
        "answer seal",
        "00070e151c232a31383f464d545b626970777e858c939aa15c427a8c2bc281b607526ed45d3617d86d89d37830098124229391cc99b62125e40cf8d39bec470a98cf5c09f1b7308b18e459f3f7a2278934aa54c9e3e1e88f4869e5d99cc4fb2c351914232c06e674",
    ),
];

fn pinned_values(e: &Exchange) -> Vec<(&'static str, String)> {
    vec![
        ("code", e.desktop.code().as_str().to_string()),
        ("pairing id", hex::encode(e.desktop.pairing().as_bytes())),
        ("commitment", hex::encode(e.desktop.commitment().as_bytes())),
        (
            "e_d",
            hex::encode(sha(e.desktop.request().xwing.as_bytes())),
        ),
        ("join", hex::encode(sha(&e.phone.request().join_bytes()))),
        (
            "join seal",
            hex::encode(sha(e.phone.request().sealed.as_slice())),
        ),
        (
            "reveal seal",
            hex::encode(e.revealed.reveal.sealed.as_slice()),
        ),
        ("digits", e.revealed.digits.as_string()),
        ("answer enc", hex::encode(sha(e.answer.enc.as_bytes()))),
        ("answer seal", hex::encode(e.answer.sealed.as_slice())),
    ]
}

#[test]
fn a_whole_exchange_matches_its_pinned_bytes() {
    let made = pinned_values(&exchange());
    assert_eq!(made.len(), PINNED.len());
    for ((name, value), (pinned_name, pinned)) in made.iter().zip(PINNED) {
        assert_eq!(name, &pinned_name);
        assert_eq!(value, pinned, "{name}");
    }
}

// Messages a server replaced.

/// A desktop of the server's own, under the same pairing id, as a server
/// that stands in for the desktop toward the phone would open.
fn servers_desktop(desktop: &DesktopOffer) -> DesktopOffer {
    let mut forged = DesktopOffer::open(DesktopIds {
        account: id(0xbb),
        desktop: id(0xbc),
        aspk_hash: [0xbd; 32],
    });
    forged.pairing = *desktop.pairing();
    forged.commitment = commitment(&forged.pairing, &forged.ids, &forged.e_d_public, &forged.r);
    forged
}

#[test]
fn a_replaced_commitment_is_refused_on_both_sides() {
    let e = exchange();
    let mut offer = offer_of(&e.desktop);
    offer.commitment = Fixed::from([0x99; 32]);
    let phone = PhoneJoiner::join(*e.desktop.pairing(), &offer, &phone_self()).unwrap();
    // The join is sealed to the commitment the phone read.
    assert_eq!(
        e.desktop
            .reveal(phone.request(), "Studio iMac")
            .unwrap_err(),
        Error::Open
    );
}

#[test]
fn a_replaced_one_time_key_of_the_desktops_is_refused_by_the_desktop() {
    let e = exchange();
    let forged = servers_desktop(&e.desktop);
    let mut offer = offer_of(&e.desktop);
    offer.xwing = forged.request().xwing;
    let phone = PhoneJoiner::join(*e.desktop.pairing(), &offer, &phone_self()).unwrap();
    assert_eq!(
        e.desktop
            .reveal(phone.request(), "Studio iMac")
            .unwrap_err(),
        Error::Open
    );
    // The server holds the key it put in, but the join is sealed to the
    // commitment the phone read, which its own does not match, and a
    // commitment opens only with the `E_D` in it.
    assert_eq!(
        forged.reveal(phone.request(), "Studio iMac").unwrap_err(),
        Error::Open
    );
}

#[test]
fn a_server_standing_in_for_both_sides_gets_other_digits_on_each() {
    let e = exchange();
    // Toward the phone, the server's own commitment and key.
    let forged = servers_desktop(&e.desktop);
    let phone = PhoneJoiner::join(*e.desktop.pairing(), &offer_of(&forged), &phone_self()).unwrap();
    let toward_phone = forged.reveal(phone.request(), "Studio iMac").unwrap();
    let phone_sees = phone
        .open_reveal(toward_phone.reveal.sealed.as_slice())
        .unwrap();
    // Toward the desktop, a join of its own.
    let servers_phone =
        PhoneJoiner::join(*e.desktop.pairing(), &offer_of(&e.desktop), &phone_self()).unwrap();
    let desktop_sees = e
        .desktop
        .reveal(servers_phone.request(), "Studio iMac")
        .unwrap();
    assert_ne!(phone_sees.digits, desktop_sees.digits);
    // A scanned code catches the first half at once: the commitment the
    // phone reads is not the one on the desktop's screen.
    assert_ne!(offer_of(&forged).commitment, e.desktop.commitment());
}

#[test]
fn a_replaced_join_is_refused_by_the_desktop() {
    let e = exchange();
    let join = e.phone.request();
    let other =
        PhoneJoiner::join(*e.desktop.pairing(), &offer_of(&e.desktop), &phone_self()).unwrap();
    let replaced = [
        JoinPhonePairing {
            xwing: other.request().xwing,
            ..join.clone()
        },
        JoinPhonePairing {
            enc: other.request().enc,
            ..join.clone()
        },
        JoinPhonePairing {
            poll_hash: Fixed::from([0x42; 32]),
            ..join.clone()
        },
        JoinPhonePairing {
            sealed: other.request().sealed.clone(),
            ..join.clone()
        },
    ];
    for (n, join) in replaced.iter().enumerate() {
        assert_eq!(
            e.desktop.reveal(join, "Studio iMac").unwrap_err(),
            Error::Open,
            "field {n}"
        );
    }
    let mut cut = join.clone();
    cut.sealed.0.truncate(20);
    assert_eq!(
        e.desktop.reveal(&cut, "Studio iMac").unwrap_err(),
        Error::Malformed("seal")
    );
    let mut long = join.clone();
    long.sealed.0.resize(JOIN_SEALED_LIMIT + 1, 0);
    assert_eq!(
        e.desktop.reveal(&long, "Studio iMac").unwrap_err(),
        Error::Malformed("join")
    );
}

#[test]
fn a_replaced_reveal_is_refused_by_the_phone() {
    let e = exchange();
    // Another reveal of the same desktop, for another join.
    let other =
        PhoneJoiner::join(*e.desktop.pairing(), &offer_of(&e.desktop), &phone_self()).unwrap();
    let theirs = e.desktop.reveal(other.request(), "Studio iMac").unwrap();
    assert_eq!(
        e.phone
            .open_reveal(theirs.reveal.sealed.as_slice())
            .unwrap_err(),
        Error::Open
    );
    let mut flipped = e.revealed.reveal.sealed.0.clone();
    flipped[100] ^= 1;
    assert_eq!(e.phone.open_reveal(&flipped).unwrap_err(), Error::Open);
    assert_eq!(
        e.phone.open_reveal(&flipped[..199]).unwrap_err(),
        Error::Malformed("reveal")
    );
}

#[test]
fn a_reveal_that_does_not_open_the_commitment_is_refused() {
    let e = exchange();
    // A desktop whose reveal names another account than it committed to.
    let mut lying = DesktopOffer::open_with(&mut FixedRng::new(&stream(0x10, 69)), desktop_ids());
    lying.ids.account = id(0xcc);
    let revealed = lying.reveal(e.phone.request(), "Studio iMac").unwrap();
    assert_eq!(
        e.phone
            .open_reveal(revealed.reveal.sealed.as_slice())
            .unwrap_err(),
        Error::Commitment
    );
}

#[test]
fn a_replaced_answer_is_refused_by_the_phone() {
    let e = exchange();
    let (other_enc, other_sealed) = e
        .desktop
        .answer(&e.revealed, &account_key(), EPOCH, &id(0xe1), &profile())
        .unwrap();
    // The other answer opens on its own.
    let other = PhonePairingAnswer {
        enc: other_enc,
        sealed: other_sealed.clone(),
        certificate: e.answer.certificate.clone(),
    };
    assert!(e.phone.open_answer(&e.reveal, &other).is_ok());
    let replaced = [
        PhonePairingAnswer {
            enc: other_enc,
            ..e.answer.clone()
        },
        PhonePairingAnswer {
            sealed: other_sealed,
            ..e.answer.clone()
        },
        PhonePairingAnswer {
            certificate: certificate_for(e.phone.device_keys(), &id(0xe2)),
            ..e.answer.clone()
        },
    ];
    for (n, answer) in replaced.iter().enumerate() {
        assert_eq!(
            e.phone.open_answer(&e.reveal, answer).unwrap_err(),
            Error::Open,
            "field {n}"
        );
    }
}

#[test]
fn an_answer_bound_to_another_reveal_does_not_open() {
    let e = exchange();
    // The desktop's answer is bound to its own reveal: a phone holding a
    // reveal sealed again with another nonce does not open it.
    let again = e.desktop.reveal(e.phone.request(), "Studio iMac").unwrap();
    let reveal = e.phone.open_reveal(again.reveal.sealed.as_slice()).unwrap();
    assert_eq!(reveal.digits, e.reveal.digits);
    assert_eq!(
        e.phone.open_answer(&reveal, &e.answer).unwrap_err(),
        Error::Open
    );
}

#[test]
fn an_answer_with_another_key_or_certificate_is_refused() {
    let e = exchange();
    let device = id(0xe1);
    // Another account key than the one whose ASPK was revealed.
    let other_key = AccountKey::from_bytes(&mut [8; 16]);
    let (enc, sealed) = e
        .desktop
        .answer(&e.revealed, &other_key, EPOCH, &device, &profile())
        .unwrap();
    let answer = PhonePairingAnswer {
        enc,
        sealed,
        certificate: e.answer.certificate.clone(),
    };
    assert_eq!(
        e.phone.open_answer(&e.reveal, &answer).unwrap_err(),
        Error::WrongAccountKey
    );
    // A certificate for keys that are not the phone's.
    let (enc, sealed) = e
        .desktop
        .answer(&e.revealed, &account_key(), EPOCH, &device, &profile())
        .unwrap();
    let answer = PhonePairingAnswer {
        enc,
        sealed: sealed.clone(),
        certificate: certificate_for(&DeviceKeys::generate(), &device),
    };
    assert_eq!(
        e.phone.open_answer(&e.reveal, &answer).unwrap_err(),
        Error::Certificate
    );
    // A certificate whose signature does not verify.
    let mut certificate = e.answer.certificate.clone();
    certificate.created += 1;
    let answer = PhonePairingAnswer {
        enc,
        sealed,
        certificate,
    };
    assert_eq!(
        e.phone.open_answer(&e.reveal, &answer).unwrap_err(),
        Error::Certificate
    );
}

#[test]
fn a_join_names_only_a_phones_platform_and_a_printable_version() {
    let e = exchange();
    let offer = offer_of(&e.desktop);
    let pairing = *e.desktop.pairing();
    for platform in [
        Platform::Macos,
        Platform::Linux,
        Platform::Windows,
        Platform::Unknown,
    ] {
        let phone = PhoneSelf {
            platform,
            ..phone_self()
        };
        assert_eq!(
            PhoneJoiner::join(pairing, &offer, &phone).unwrap_err(),
            Error::Malformed("platform")
        );
    }
    for version in ["", "1.0 beta", &"9".repeat(65)] {
        let phone = PhoneSelf {
            chord_version: version,
            ..phone_self()
        };
        assert_eq!(
            PhoneJoiner::join(pairing, &offer, &phone).unwrap_err(),
            Error::Malformed("Chord version")
        );
    }
    let ios = PhoneSelf {
        platform: Platform::Ios,
        name: "iPhone de Zoë, qui a un nom bien trop long pour tenir sur une étiquette",
        ..phone_self()
    };
    let phone = PhoneJoiner::join(pairing, &offer, &ios).unwrap();
    let revealed = e.desktop.reveal(phone.request(), "Studio iMac").unwrap();
    assert_eq!(revealed.phone.platform, Platform::Ios);
    // The name is cut at a character boundary to at most 63 bytes.
    assert!(revealed.phone.name.len() <= 63);
    assert!(ios.name.starts_with(&revealed.phone.name));
}

#[test]
fn nothing_secret_is_printed() {
    let e = exchange();
    let printed = format!(
        "{:?} {:?} {:?} {:?} {:?}",
        e.desktop,
        e.phone,
        e.revealed,
        e.reveal,
        e.phone.open_answer(&e.reveal, &e.answer).unwrap()
    );
    for secret in [
        hex::encode(&e.desktop.r[..]),
        hex::encode(&e.phone.ss1[..]),
        hex::encode(e.phone.secret().poll_secret.as_bytes()),
        "Pixel".to_string(),
        "Studio".to_string(),
        "octocat".to_string(),
    ] {
        assert!(!printed.contains(&secret), "{secret} in {printed}");
    }
    assert!(format!("{:?}", e.phone.secret()).contains(".."));
}
