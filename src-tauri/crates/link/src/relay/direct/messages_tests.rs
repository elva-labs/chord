use super::*;
use crate::account_crypto::wire::Fixed;
use tokio::io::duplex;

const SESSION: Id = Fixed([1; 16]);

fn frame(kind: FrameKind, size: usize) -> Vec<u8> {
    FrameHeader {
        kind,
        session: SESSION,
        counter: 1,
    }
    .frame(&vec![0; size - FRAME_HEADER_BYTES])
    .unwrap()
}

#[tokio::test]
async fn headers_and_numbers_are_big_endian_and_only_valid_in_their_turn() {
    for (message, bytes) in [
        (
            Message::Ping(7),
            vec![0, 0, 0, 9, 4, 0, 0, 0, 0, 0, 0, 0, 7],
        ),
        (
            Message::Pong(256),
            vec![0, 0, 0, 9, 5, 0, 0, 0, 0, 0, 0, 1, 0],
        ),
        (Message::Finish, vec![0, 0, 0, 1, 6]),
    ] {
        let mut encoded = vec![];
        send(&mut encoded, SESSION, &message).await.unwrap();
        assert_eq!(encoded, bytes);
        assert!(read(&mut bytes.as_slice(), SESSION).await == Some(message));
        assert!(read_proof(&mut bytes.as_slice()).await.is_none());
        assert!(expect(&mut bytes.as_slice(), READY).await.is_none());
    }
    for header in [
        PROOF,
        READY,
        [0; 5],
        [255; 5],
        [0, 0, 0, 1, 9],
        [0, 0, 0, 8, PING],
        [0, 0, 0, 10, PONG],
        [0, 0, 0, 2, FINISH],
        [0, 0, 0, 1, FRAME],
        [0, 1, 224, 2, FRAME],
    ] {
        let bytes = [header.as_slice(), &[0u8; 48]].concat();
        let mut input = bytes.as_slice();
        assert!(read(&mut input, SESSION).await.is_none());
        assert!(input.len() >= 48);
    }
}

#[tokio::test]
async fn a_frame_must_be_whole_and_for_this_session() {
    let sealed = frame(FrameKind::Close, FRAME_HEADER_BYTES + SEAL_OVERHEAD + 1);
    let mut bytes = vec![];
    send(&mut bytes, SESSION, &Message::Frame(sealed.clone()))
        .await
        .unwrap();
    for cut in 0..bytes.len() {
        assert!(read(&mut &bytes[..cut], SESSION).await.is_none());
    }
    assert!(read(&mut bytes.as_slice(), Fixed([2; 16])).await.is_none());
    assert!(read(&mut bytes.as_slice(), SESSION).await == Some(Message::Frame(sealed)));
    bytes[6] = FrameKind::Open.into();
    assert!(read(&mut bytes.as_slice(), SESSION).await.is_none());
    assert!(send(
        &mut vec![],
        SESSION,
        &Message::Frame(frame(FrameKind::Here, 100))
    )
    .await
    .is_none());
    assert!(send(
        &mut vec![],
        SESSION,
        &Message::Frame(vec![0; MAX_FRAME_BYTES + 1])
    )
    .await
    .is_none());
}

#[tokio::test(start_paused = true)]
async fn cut_and_blocked_writes_fail_even_after_partial_progress() {
    for cut in [false, true] {
        let (mut output, mut input) = duplex(5);
        let start = Instant::now();
        let write =
            tokio::spawn(async move { send(&mut output, SESSION, &Message::Ping(1)).await });
        let mut header = [0; 5];
        input.read_exact(&mut header).await.unwrap();
        assert_eq!(header, [0, 0, 0, 9, PING]);
        if cut {
            drop(input);
        }
        let result = tokio::time::timeout(Duration::from_secs(3), write)
            .await
            .unwrap();
        assert!(result.unwrap().is_none());
        assert_eq!(
            start.elapsed(),
            if cut {
                Duration::ZERO
            } else {
                Duration::from_secs(2)
            }
        );
    }
}

#[tokio::test]
async fn lost_ready_or_another_proof_instead_of_ready_fails() {
    let (mut phone, mut mac) = duplex(64);
    let task =
        tokio::spawn(async move { phone_ready(&mut phone, proof(&[1; 16], &[2; 32])).await });
    let bytes = read_proof(&mut mac).await.unwrap();
    assert!(bytes[..16] == [1; 16] && bytes[16..] == [2; 32]);
    drop(mac);
    assert!(task.await.unwrap().is_none());

    let (mut phone, mut mac) = duplex(64);
    phone.write_all(&PROOF).await.unwrap();
    assert!(mac_ready(&mut mac).await.is_none());
    expect(&mut phone, READY).await.unwrap();
}

#[tokio::test]
async fn neither_side_accepts_counter_zero() {
    let mut sealed = frame(FrameKind::Data, 64);
    sealed[FRAME_HEADER_BYTES - 8..FRAME_HEADER_BYTES].fill(0);
    let mut wire = vec![0, 0, 0, 65, 3];
    wire.extend_from_slice(&sealed);
    assert!(read(&mut wire.as_slice(), SESSION).await.is_none());
    assert!(send(&mut vec![], SESSION, &Message::Frame(sealed))
        .await
        .is_none());
}
