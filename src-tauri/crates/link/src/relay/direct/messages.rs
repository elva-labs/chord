//! Proof and ready have fixed encodings and separate readers. Only a
//! stream that has exchanged ready reaches the frame reader.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{timeout_at, Instant};
use zeroize::Zeroizing;

use crate::account_crypto::relay::SEAL_OVERHEAD;
use crate::account_crypto::wire::{
    FrameHeader, FrameKind, Id, FRAME_HEADER_BYTES, MAX_FRAME_BYTES,
};

const PROOF: [u8; 5] = [0, 0, 0, 49, 1];
const READY: [u8; 5] = [0, 0, 0, 1, 2];
const FRAME: u8 = 3;
const PING: u8 = 4;
const PONG: u8 = 5;
const FINISH: u8 = 6;
const WRITE: Duration = Duration::from_secs(2);

pub(super) type Proof = Box<Zeroizing<[u8; 48]>>;

pub(super) fn proof(id: &[u8; 16], secret: &[u8; 32]) -> Proof {
    let mut bytes = Box::new(Zeroizing::new([0; 48]));
    bytes[..16].copy_from_slice(id);
    bytes[16..].copy_from_slice(secret);
    bytes
}

async fn expect(reader: &mut (impl AsyncRead + Unpin), header: [u8; 5]) -> Option<()> {
    let mut bytes = [0; 5];
    reader.read_exact(&mut bytes).await.ok()?;
    (bytes == header).then_some(())
}

pub(super) async fn read_proof(reader: &mut (impl AsyncRead + Unpin)) -> Option<Proof> {
    expect(reader, PROOF).await?;
    let mut bytes = Box::new(Zeroizing::new([0; 48]));
    reader.read_exact(bytes.as_mut_slice()).await.ok()?;
    Some(bytes)
}

async fn write(writer: &mut (impl AsyncWrite + Unpin), header: &[u8], body: &[u8]) -> Option<()> {
    let deadline = Instant::now() + WRITE;
    timeout_at(deadline, async {
        writer.write_all(header).await?;
        writer.write_all(body).await?;
        writer.flush().await
    })
    .await
    .ok()?
    .ok()?;
    (Instant::now() < deadline).then_some(())
}

pub(super) async fn phone_ready(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    bytes: Proof,
) -> Option<()> {
    write(stream, &PROOF, bytes.as_slice()).await?;
    drop(bytes);
    expect(stream, READY).await?;
    write(stream, &READY, &[]).await
}

pub(super) async fn mac_ready(stream: &mut (impl AsyncRead + AsyncWrite + Unpin)) -> Option<()> {
    write(stream, &READY, &[]).await?;
    expect(stream, READY).await
}

/// A frame contains its original header and sealed body. Controls use
/// the data kind with a separate counter range.
#[derive(Clone, PartialEq, Eq)]
pub enum Message {
    Frame(Vec<u8>),
    Ping(u64),
    Pong(u64),
    Finish,
}

fn valid(frame: &[u8], session: Id) -> Option<()> {
    let (header, body) = FrameHeader::parse(frame).ok()?;
    (header.counter != 0
        && header.session == session
        && matches!(header.kind, FrameKind::Data | FrameKind::Close)
        && body.len() > SEAL_OVERHEAD)
        .then_some(())
}

pub(super) async fn read(reader: &mut (impl AsyncRead + Unpin), session: Id) -> Option<Message> {
    let size = (reader.read_u32().await.ok()? as usize).checked_sub(1)?;
    if size > MAX_FRAME_BYTES {
        return None;
    }
    match (reader.read_u8().await.ok()?, size) {
        (FRAME, n) if n > FRAME_HEADER_BYTES + SEAL_OVERHEAD => {
            let mut frame = vec![0; n];
            reader.read_exact(&mut frame).await.ok()?;
            valid(&frame, session)?;
            Some(Message::Frame(frame))
        }
        (PING, 8) => Some(Message::Ping(reader.read_u64().await.ok()?)),
        (PONG, 8) => Some(Message::Pong(reader.read_u64().await.ok()?)),
        (FINISH, 0) => Some(Message::Finish),
        _ => None,
    }
}

pub(super) async fn send(
    writer: &mut (impl AsyncWrite + Unpin),
    session: Id,
    message: &Message,
) -> Option<()> {
    let number;
    let (kind, body): (u8, &[u8]) = match message {
        Message::Frame(frame) => {
            valid(frame, session)?;
            (FRAME, frame)
        }
        Message::Ping(n) | Message::Pong(n) => {
            number = n.to_be_bytes();
            (
                if matches!(message, Message::Ping(_)) {
                    PING
                } else {
                    PONG
                },
                &number,
            )
        }
        Message::Finish => (FINISH, &[]),
    };
    let mut header = [0; 5];
    header[..4].copy_from_slice(&(body.len() as u32 + 1).to_be_bytes());
    header[4] = kind;
    write(writer, &header, body).await
}

#[cfg(test)]
#[path = "messages_tests.rs"]
mod tests;
