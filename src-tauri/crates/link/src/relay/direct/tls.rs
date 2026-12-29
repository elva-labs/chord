//! TLS 1.3 with a single raw public key per offer. The session supplies the
//! pin. There is no name lookup, certificate chain or resumption.

use std::sync::Arc;

use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use rumqttc::tokio_rustls::{TlsAcceptor, TlsConnector};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    ring, CryptoProvider, GetRandomFailed, KeyProvider, SecureRandom, WebPkiSupportedAlgorithms,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::{AlwaysResolvesServerRawPublicKeys, NoServerSessionStorage};
use rustls::sign::{self, CertifiedKey};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error, ServerConfig, SignatureAlgorithm, SignatureScheme,
};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

#[derive(Debug)]
struct Keys;

impl SecureRandom for Keys {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), GetRandomFailed> {
        getrandom::fill(bytes).map_err(|_| GetRandomFailed)
    }
}

impl KeyProvider for Keys {
    fn load_private_key(
        &self,
        _: PrivateKeyDer<'static>,
    ) -> Result<Arc<dyn sign::SigningKey>, Error> {
        Err(Error::General("external private keys are disabled".into()))
    }
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        cipher_suites: ring::DEFAULT_CIPHER_SUITES.to_vec(),
        kx_groups: ring::DEFAULT_KX_GROUPS.to_vec(),
        secure_random: &Keys,
        key_provider: &Keys,
        // The resolver and verifier below handle only Ed25519 raw keys.
        signature_verification_algorithms: WebPkiSupportedAlgorithms {
            all: &[],
            mapping: &[],
        },
    })
}

// RFC 8410 SubjectPublicKeyInfo with id-Ed25519 and no parameters.
fn spki(key: &[u8; 32]) -> Vec<u8> {
    [
        b"\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00".as_slice(),
        key,
    ]
    .concat()
}

#[derive(Clone)]
struct Signing(Arc<Zeroizing<[u8; 32]>>);

impl std::fmt::Debug for Signing {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Signing")
    }
}

impl sign::SigningKey for Signing {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn sign::Signer>> {
        offered
            .contains(&SignatureScheme::ED25519)
            .then(|| Box::new(self.clone()) as _)
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        SignatureAlgorithm::ED25519
    }
}

impl sign::Signer for Signing {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
        Ok(SigningKey::from_bytes(&self.0)
            .sign(message)
            .to_bytes()
            .to_vec())
    }

    fn scheme(&self) -> SignatureScheme {
        SignatureScheme::ED25519
    }
}

pub(super) fn listener() -> Option<(TlsAcceptor, [u8; 32])> {
    let mut seed = Arc::new(Zeroizing::new([0; 32]));
    getrandom::fill(Arc::get_mut(&mut seed)?.as_mut_slice()).ok()?;
    let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
    Some((server(public, Signing(seed))?, public))
}

fn server(public: [u8; 32], key: Signing) -> Option<TlsAcceptor> {
    let cert = CertifiedKey::new(vec![spki(&public).into()], Arc::new(key));
    let resolver = AlwaysResolvesServerRawPublicKeys::new(Arc::new(cert));
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .ok()?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(resolver));
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(NoServerSessionStorage {});
    Some(TlsAcceptor::from(Arc::new(config)))
}

#[derive(Debug)]
struct Pin(VerifyingKey);

fn rejected() -> Error {
    Error::InvalidCertificate(rustls::CertificateError::BadSignature)
}

impl ServerCertVerifier for Pin {
    fn requires_raw_public_keys(&self) -> bool {
        true
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn verify_server_cert(
        &self,
        key: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if !chain.is_empty() || !bool::from(key.as_ref().ct_eq(&spki(self.0.as_bytes()))) {
            return Err(rejected());
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(rejected())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        _: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        if signed.scheme != SignatureScheme::ED25519 {
            return Err(rejected());
        }
        let signature = Signature::from_slice(signed.signature()).map_err(|_| rejected())?;
        self.0
            .verify_strict(message, &signature)
            .map_err(|_| rejected())?;
        Ok(HandshakeSignatureValid::assertion())
    }
}

pub(super) fn phone(public: &[u8; 32]) -> Option<TlsConnector> {
    let pin = Pin(VerifyingKey::from_bytes(public).ok()?);
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(pin))
        .with_no_client_auth();
    config.enable_sni = false;
    config.resumption = rustls::client::Resumption::disabled();
    Some(TlsConnector::from(Arc::new(config)))
}

#[cfg(test)]
#[path = "tls_tests.rs"]
mod tests;
