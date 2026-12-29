use super::*;
use rustls::{
    ClientConnection, HandshakeKind, PeerIncompatible, ProtocolVersion, ServerConnection,
};
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};

fn name() -> ServerName<'static> {
    ServerName::IpAddress(std::net::Ipv4Addr::LOCALHOST.into())
}

async fn handshake(client: &TlsConnector, server: &TlsAcceptor) -> Option<u32> {
    let (a, b) = duplex(16384);
    let (client, server) = tokio::join!(client.connect(name(), a), server.accept(b));
    let mut client = client.ok()?;
    let mut server = server.ok()?;
    // A read past the handshake also processes any tickets.
    server.write_all(&[1]).await.unwrap();
    server.flush().await.unwrap();
    assert_eq!(client.read_u8().await.unwrap(), 1);
    let connection = client.get_ref().1;
    assert_eq!(
        connection.protocol_version(),
        Some(ProtocolVersion::TLSv1_3)
    );
    assert_eq!(connection.handshake_kind(), Some(HandshakeKind::Full));
    assert!(!connection.is_early_data_accepted());
    assert!(server.get_ref().1.server_name().is_none());
    Some(connection.tls13_tickets_received())
}

fn key(byte: u8) -> (Signing, [u8; 32]) {
    let seed = Arc::new(Zeroizing::new([byte; 32]));
    let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
    (Signing(seed), public)
}

#[tokio::test]
async fn the_offered_key_must_sign_the_handshake() {
    let (_, offered) = key(1);
    let (other, _) = key(2);
    let listener = server(offered, other).unwrap();
    assert!(handshake(&phone(&offered).unwrap(), &listener)
        .await
        .is_none());
}

#[tokio::test]
async fn a_valid_signature_cannot_replace_the_offered_key() {
    let (signer, offered) = key(1);
    let (_, other) = key(2);
    let listener = server(other, signer).unwrap();
    assert!(handshake(&phone(&offered).unwrap(), &listener)
        .await
        .is_none());
}

fn version_refused(client: Arc<ClientConfig>, server: Arc<ServerConfig>) {
    let mut client = ClientConnection::new(client, name()).unwrap();
    let mut server = ServerConnection::new(server).unwrap();
    let mut hello = Vec::new();
    client.write_tls(&mut hello).unwrap();
    server.read_tls(&mut hello.as_slice()).unwrap();
    assert!(matches!(
        server.process_new_packets(),
        Err(Error::PeerIncompatible(
            PeerIncompatible::Tls12NotOfferedOrEnabled
                | PeerIncompatible::SupportedVersionsExtensionRequired
        ))
    ));
}

#[test]
fn the_listener_refuses_a_tls12_only_hello() {
    let (listener, public) = listener().unwrap();
    let client = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS12])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pin(VerifyingKey::from_bytes(&public).unwrap())))
        .with_no_client_auth();
    version_refused(Arc::new(client), listener.config().clone());
}

#[test]
fn the_phone_never_offers_tls12() {
    let (listener, public) = listener().unwrap();
    let server = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS12])
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(listener.config().cert_resolver.clone());
    version_refused(phone(&public).unwrap().config().clone(), Arc::new(server));
}

#[tokio::test]
async fn no_tickets_resumption_or_early_data() {
    let (listener, public) = listener().unwrap();
    let client = phone(&public).unwrap();
    let config = listener.config();
    assert_eq!(config.send_tls13_tickets, 0);
    assert!(!config.session_storage.can_cache());
    assert!(!config.ticketer.enabled());
    assert_eq!(config.max_early_data_size, 0);
    assert!(!client.config().enable_early_data);
    assert_eq!(handshake(&client, &listener).await, Some(0));

    // Even when a peer issues tickets, the second handshake must be full.
    let mut tickets = (**config).clone();
    tickets.session_storage = rustls::server::ServerSessionMemoryCache::new(4);
    tickets.send_tls13_tickets = 1;
    let tickets = TlsAcceptor::from(Arc::new(tickets));
    for _ in 0..2 {
        assert_eq!(handshake(&client, &tickets).await, Some(1));
    }
}
