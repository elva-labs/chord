//! Tracks socket reads and publish writes separately without retaining bytes or routing data.

use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

pub(super) struct Progress {
    started: Instant,
    nanos: AtomicU64,
    written: AtomicU64,
    pub(super) pending: AtomicUsize,
    pub(super) checking: AtomicBool,
}

impl Progress {
    pub(super) fn new() -> Self {
        Self {
            started: Instant::now(),
            nanos: AtomicU64::new(0),
            written: AtomicU64::new(0),
            pending: AtomicUsize::new(0),
            checking: AtomicBool::new(false),
        }
    }

    fn transferred(&self, stamp: &AtomicU64) {
        stamp.store(
            self.started.elapsed().as_nanos().min(u64::MAX as u128) as u64,
            Ordering::Release,
        );
    }

    pub(super) fn last_write(&self) -> Instant {
        self.started + Duration::from_nanos(self.written.load(Ordering::Acquire))
    }

    pub(super) fn last(&self) -> Instant {
        self.started + Duration::from_nanos(self.nanos.load(Ordering::Acquire))
    }
}

pub(super) struct Socket {
    socket: TcpStream,
    progress: Arc<Progress>,
}

impl Socket {
    pub(super) fn new(socket: TcpStream, progress: Arc<Progress>) -> Self {
        Self { socket, progress }
    }
}

impl AsyncRead for Socket {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.socket).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(()))) && buf.filled().len() > before {
            self.progress.transferred(&self.progress.nanos);
        }
        result
    }
}

impl AsyncWrite for Socket {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.socket).poll_write(cx, bytes);
        if matches!(result, Poll::Ready(Ok(n)) if n > 0)
            && self.progress.pending.load(Ordering::Acquire) > 0
        {
            self.progress.transferred(&self.progress.written);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn receiving_part_of_a_packet_counts_as_connection_progress() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut writer = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (reader, _) = listener.accept().unwrap();
        reader.set_nonblocking(true).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
            .unwrap();
        runtime.block_on(async {
            let progress = Arc::new(Progress {
                started: Instant::now() - Duration::from_secs(1),
                nanos: AtomicU64::new(0),
                written: AtomicU64::new(0),
                pending: AtomicUsize::new(0),
                checking: AtomicBool::new(false),
            });
            let before = progress.last();
            let mut socket =
                Socket::new(TcpStream::from_std(reader).unwrap(), Arc::clone(&progress));
            socket.write_all(&[0]).await.unwrap();
            assert_eq!(progress.last_write(), before);
            progress.pending.store(1, Ordering::Release);
            socket.write_all(&[4, 5, 6]).await.unwrap();
            assert!(progress.last_write() > before);
            assert_eq!(
                progress.last(),
                before,
                "local writes cannot prove the uplink lives"
            );
            writer.write_all(&[1, 2, 3]).unwrap();
            let mut bytes = [0; 3];
            socket.read_exact(&mut bytes).await.unwrap();
            assert_eq!(bytes, [1, 2, 3]);
            assert!(
                progress.last() > before,
                "partial inbound packets must keep a check alive"
            );
        });
    }
}
