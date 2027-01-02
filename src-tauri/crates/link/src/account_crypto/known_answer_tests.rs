//! Chord's account crypto against vectors from outside it: the account
//! API's hybrid certificates and statement, NIST's ACVP vectors for
//! ML-DSA-65, the X-Wing draft's vectors and the HPKE X-Wing vectors.
//! `known_answers/README.md` says where each comes from.

use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::XWing;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};
use ml_dsa::{
    EncodedVerifyingKey, ExpandedSigningKey, ExpandedSigningKeyBytes, MlDsa65, VerifyingKey,
};
use serde_json::Value;
use x_wing::{Decapsulate, Decapsulator, Encapsulate};
use zeroize::Zeroizing;

use super::derive::AccountSigningKey;
use super::device::{certify_with, exchange_public, unsigned, DeviceKeys, DeviceSecrets};
use super::hybrid::{verify_hybrid, verify_ml_dsa_65};
use super::rng::Fixed;
use super::rotation::{hpke_open, hpke_seal};
use super::wire::{DeviceCertificate, Id, RotationStatement, SigningPublicKey};

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// The bytes of a hex field, in either case.
fn bytes(value: &Value) -> Vec<u8> {
    hex::decode(value.as_str().unwrap()).unwrap()
}

fn seed(value: &Value) -> [u8; 32] {
    bytes(value).try_into().unwrap()
}

fn account_signing_key(value: &Value) -> AccountSigningKey {
    AccountSigningKey::from_seeds(&seed(&value["ed25519_seed"]), &seed(&value["ml_dsa_seed"]))
}

fn public(value: &Value) -> SigningPublicKey {
    serde_json::from_value(value["public"].clone()).unwrap()
}

#[test]
fn certificates_sign_to_the_api_vectors_byte_for_byte() {
    let vectors = json(include_str!("known_answers/api-hybrid.json"));
    let account: Id = Id::from(<[u8; 16]>::try_from(bytes(&vectors["account_id"])).unwrap());
    let ask = account_signing_key(&vectors["ask"]);
    assert_eq!(ask.public(), public(&vectors["ask"]));
    let certificates = vectors["certificates"].as_array().unwrap();
    assert_eq!(certificates.len(), 2);
    for vector in certificates {
        let pinned: DeviceCertificate =
            serde_json::from_value(vector["certificate"].clone()).unwrap();
        let device = DeviceKeys::from_secrets(&DeviceSecrets {
            dsk_ed25519: Zeroizing::new(seed(&vector["dsk_ed25519_seed"])),
            dsk_ml_dsa: Zeroizing::new(seed(&vector["dsk_ml_dsa_seed"])),
            dxk: Zeroizing::new(seed(&vector["dxk_seed"])),
        });
        let mut rng = Fixed::new(&bytes(&vector["ml_dsa_rnd"]));
        let made = certify_with(
            &mut rng,
            &ask,
            &account,
            &pinned.device_id,
            &device.dsk_public(),
            &device.dxk_public(),
            pinned.created,
        );
        assert!(rng.is_empty());
        assert_eq!(made.signing_bytes(), bytes(&vector["signing_bytes"]));
        assert_eq!(made, pinned);
        assert_eq!(serde_json::to_value(&made).unwrap(), vector["certificate"]);
    }
}

#[test]
fn a_rotation_statement_signs_to_the_api_vector_byte_for_byte() {
    let vectors = json(include_str!("known_answers/api-hybrid.json"));
    let vector = &vectors["rotation"];
    let pinned: RotationStatement = serde_json::from_value(vector["statement"].clone()).unwrap();
    let old = account_signing_key(&vectors["ask"]);
    let new = account_signing_key(&vectors["new_ask"]);
    assert_eq!(new.public(), public(&vectors["new_ask"]));
    let mut made = RotationStatement {
        device_proof: None,
        account_id: pinned.account_id,
        from_epoch: pinned.from_epoch,
        to_epoch: pinned.to_epoch,
        aspk: new.public(),
        created: pinned.created,
        signature: unsigned(),
    };
    assert_eq!(made.signing_bytes(), bytes(&vector["signing_bytes"]));
    let mut rng = Fixed::new(&bytes(&vector["ml_dsa_rnd"]));
    made.signature = old.sign_with(&mut rng, &made.signing_bytes());
    assert!(rng.is_empty());
    assert_eq!(made, pinned);
    assert_eq!(serde_json::to_value(&made).unwrap(), vector["statement"]);
    assert_eq!(
        verify_hybrid(&old.public(), &made.signing_bytes(), &made.signature),
        Ok(())
    );
}

#[test]
#[allow(deprecated)]
fn ml_dsa_65_key_generation_matches_acvp() {
    let vectors = json(include_str!("known_answers/acvp-ml-dsa-65.json"));
    let cases = vectors["keyGen"]["tests"].as_array().unwrap();
    assert_eq!(cases.len(), 4);
    for case in cases {
        let key = ExpandedSigningKey::<MlDsa65>::from_seed(&seed(&case["seed"]).into());
        assert_eq!(
            key.verifying_key().encode().as_slice(),
            &bytes(&case["pk"])[..],
            "{}",
            case["tcId"]
        );
        assert_eq!(
            key.to_expanded().as_slice(),
            &bytes(&case["sk"])[..],
            "{}",
            case["tcId"]
        );
    }
}

fn verifying_key(value: &Value) -> VerifyingKey<MlDsa65> {
    let encoded = EncodedVerifyingKey::<MlDsa65>::try_from(&bytes(value)[..]).unwrap();
    VerifyingKey::decode(&encoded)
}

#[test]
fn ml_dsa_65_verification_matches_acvp() {
    let vectors = json(include_str!("known_answers/acvp-ml-dsa-65.json"));
    let group = &vectors["sigVer"];
    assert_eq!(
        (&group["signatureInterface"], &group["preHash"]),
        (&Value::from("external"), &Value::from("pure"))
    );
    let cases = group["tests"].as_array().unwrap();
    assert_eq!(cases.len(), 7);
    for case in cases {
        let verified = verify_ml_dsa_65(
            &bytes(&case["pk"]),
            &bytes(&case["message"]),
            &bytes(&case["context"]),
            &bytes(&case["signature"]),
        );
        assert_eq!(
            Value::from(verified),
            case["testPassed"],
            "{}",
            case["tcId"]
        );
    }
}

#[test]
#[allow(deprecated)]
fn ml_dsa_65_signing_matches_acvp() {
    let vectors = json(include_str!("known_answers/acvp-ml-dsa-65-siggen.json"));
    let mut seen = 0;
    for group in vectors["testGroups"].as_array().unwrap() {
        assert_eq!(
            (&group["signatureInterface"], &group["preHash"]),
            (&Value::from("external"), &Value::from("pure"))
        );
        let deterministic = group["deterministic"].as_bool().unwrap();
        for case in group["tests"].as_array().unwrap() {
            let expanded =
                ExpandedSigningKeyBytes::<MlDsa65>::try_from(&bytes(&case["sk"])[..]).unwrap();
            let key = ExpandedSigningKey::<MlDsa65>::from_expanded(&expanded);
            let message = bytes(&case["message"]);
            let context = bytes(&case["context"]);
            let signature = if deterministic {
                key.sign_deterministic(&message, &context).unwrap()
            } else {
                let mut rng = Fixed::new(&bytes(&case["rnd"]));
                let signature = key.sign_randomized(&message, &context, &mut rng).unwrap();
                assert!(rng.is_empty());
                signature
            };
            assert_eq!(
                signature.encode().as_slice(),
                &bytes(&case["signature"])[..],
                "{}",
                case["tcId"]
            );
            assert!(verifying_key(&case["pk"]).verify_with_context(&message, &context, &signature));
            seen += 1;
        }
    }
    assert_eq!(seen, 8);
}

#[test]
fn x_wing_matches_the_draft() {
    let vectors = json(include_str!("known_answers/xwing.json"));
    let cases = vectors.as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for case in cases {
        let key = x_wing::DecapsulationKey::from(seed(&case["seed"]));
        assert_eq!(&key.as_bytes()[..], &bytes(&case["sk"])[..]);
        assert_eq!(
            &exchange_public(&key).as_bytes()[..],
            &bytes(&case["pk"])[..]
        );

        let mut rng = Fixed::new(&bytes(&case["eseed"]));
        let (ciphertext, shared) = key.encapsulation_key().encapsulate_with_rng(&mut rng);
        assert!(rng.is_empty());
        assert_eq!(ciphertext.as_slice(), &bytes(&case["ct"])[..]);
        assert_eq!(shared.as_slice(), &bytes(&case["ss"])[..]);
        assert_eq!(
            key.decapsulate(&ciphertext).as_slice(),
            &bytes(&case["ss"])[..]
        );
    }
}

#[test]
fn hpke_with_x_wing_matches_the_draft() {
    let vectors = json(include_str!("known_answers/hpke-xwing.json"));
    let [case] = vectors.as_array().unwrap().as_slice() else {
        panic!("one X-Wing case");
    };
    assert_eq!(
        (
            &case["kem_id"],
            &case["kdf_id"],
            &case["aead_id"],
            &case["mode"]
        ),
        (
            &Value::from(0x647a),
            &Value::from(1),
            &Value::from(3),
            &Value::from(0)
        )
    );
    let info = bytes(&case["info"]);

    // The recipient's key from its seed, as a device keeps its DXK.
    let (derived, public) = XWing::derive_keypair(&bytes(&case["ikmR"]));
    assert_eq!(&derived.to_bytes()[..], &bytes(&case["skRm"])[..]);
    assert_eq!(&public.to_bytes()[..], &bytes(&case["pkRm"])[..]);
    let dxk = x_wing::DecapsulationKey::from(seed(&case["skRm"]));
    assert_eq!(
        &exchange_public(&dxk).as_bytes()[..],
        &bytes(&case["pkRm"])[..]
    );
    let recipient = <XWing as Kem>::PrivateKey::from_bytes(dxk.as_bytes()).unwrap();
    let public = <XWing as Kem>::PublicKey::from_bytes(exchange_public(&dxk).as_bytes()).unwrap();

    let mut rng = Fixed::new(&bytes(&case["ikmE"]));
    let (enc, mut sender) = hpke::setup_sender_with_rng::<ChaCha20Poly1305, HkdfSha256, XWing>(
        &OpModeS::Base,
        &public,
        &info,
        &mut rng,
    )
    .unwrap();
    assert!(rng.is_empty());
    assert_eq!(&enc.to_bytes()[..], &bytes(&case["enc"])[..]);
    let mut receiver = hpke::setup_receiver::<ChaCha20Poly1305, HkdfSha256, XWing>(
        &OpModeR::Base,
        &recipient,
        &enc,
        &info,
    )
    .unwrap();
    let encryptions = case["encryptions"].as_array().unwrap();
    assert_eq!(encryptions.len(), 10);
    for encryption in encryptions {
        let (plaintext, aad) = (bytes(&encryption["pt"]), bytes(&encryption["aad"]));
        let sealed = sender.seal(&plaintext, &aad).unwrap();
        assert_eq!(sealed, bytes(&encryption["ct"]));
        assert_eq!(receiver.open(&sealed, &aad).unwrap(), plaintext);
    }
    for export in case["exports"].as_array().unwrap() {
        let mut exported = vec![0; usize::try_from(export["L"].as_u64().unwrap()).unwrap()];
        sender
            .export(&bytes(&export["exporter_context"]), &mut exported)
            .unwrap();
        assert_eq!(exported, bytes(&export["exported_value"]));
    }

    // The single-shot calls a rotation seals and opens with: the same
    // encapsulation from the same randomness, and the first message of a
    // context the vector pinned, with no associated data.
    let first = bytes(&encryptions[0]["pt"]);
    let mut rng = Fixed::new(&bytes(&case["ikmE"]));
    let (single_enc, single) = hpke_seal(&mut rng, &bytes(&case["pkRm"]), &info, &first).unwrap();
    assert!(rng.is_empty());
    assert_eq!(single_enc, bytes(&case["enc"]));
    let mut rng = Fixed::new(&bytes(&case["ikmE"]));
    let (_, mut context) = hpke::setup_sender_with_rng::<ChaCha20Poly1305, HkdfSha256, XWing>(
        &OpModeS::Base,
        &public,
        &info,
        &mut rng,
    )
    .unwrap();
    assert_eq!(single, context.seal(&first, &[]).unwrap());
    let opened = hpke_open(&bytes(&case["skRm"]), &single_enc, &info, &single).unwrap();
    assert_eq!(&opened[..], &first[..]);
}
