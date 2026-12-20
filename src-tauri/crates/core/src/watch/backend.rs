use notify::{EventHandler, RecursiveMode, Watcher};
use std::path::Path;

type Stream = Box<dyn Watcher + Send>;

#[cfg(not(target_os = "macos"))]
pub(crate) type FileWatcher = Stream;

#[cfg(target_os = "macos")]
pub(crate) struct FileWatcher {
    _stream: Stream,
    barrier: Option<(tempfile::TempDir, std::sync::mpsc::Receiver<()>)>,
}

// notify purges pending device events when stopping an FSEvents stream.
// Let the device deliver writes queued before teardown, including writes
// to other paths, before releasing the stream and its private directory.
#[cfg(target_os = "macos")]
impl Drop for FileWatcher {
    fn drop(&mut self) {
        if let Some((directory, delivered)) = &self.barrier {
            if std::fs::write(directory.path().join("closing"), b"").is_ok() {
                let _ = delivered.recv_timeout(std::time::Duration::from_secs(2));
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Backend {
    Native,
    #[cfg(test)]
    Polling,
}

impl Backend {
    #[cfg(any(test, not(target_os = "macos")))]
    pub(super) fn open(self, handler: impl EventHandler) -> notify::Result<Stream> {
        match self {
            Self::Native => Ok(Box::new(notify::recommended_watcher(handler)?)),
            #[cfg(test)]
            Self::Polling => Ok(Box::new(notify::PollWatcher::new(
                handler,
                notify::Config::default()
                    .with_compare_contents(true)
                    .with_poll_interval(std::time::Duration::from_millis(50)),
            )?)),
        }
    }

    pub(crate) fn subscribe(
        self,
        path: &Path,
        mode: RecursiveMode,
        handler: impl EventHandler,
    ) -> notify::Result<FileWatcher> {
        match self {
            #[cfg(target_os = "macos")]
            Self::Native => live_stream(path, mode, handler),
            #[cfg(any(test, not(target_os = "macos")))]
            backend => {
                let mut watcher = backend.open(handler)?;
                watcher.watch(path, mode)?;
                #[cfg(not(target_os = "macos"))]
                {
                    Ok(watcher)
                }
                #[cfg(target_os = "macos")]
                Ok(FileWatcher {
                    _stream: watcher,
                    barrier: None,
                })
            }
        }
    }
}

// FSEvents can accept a subscription before it delivers changes. A private
// directory on the same stream lets us observe readiness even for read-only
// trees and individual files. Its lifetime matches the stream because
// removing a watched path through notify would restart the stream.
#[cfg(target_os = "macos")]
fn live_stream(
    path: &Path,
    mode: RecursiveMode,
    mut handler: impl EventHandler,
) -> notify::Result<FileWatcher> {
    use std::sync::mpsc::{sync_channel, RecvTimeoutError};
    use std::time::{Duration, Instant};

    let scratch = tempfile::tempdir()?;
    let directory = scratch.path().canonicalize()?;
    let marker = directory.join("ready");
    let closing = directory.join("closing");
    let (closed, delivered) = sync_channel(1);
    let (ready, waiting) = sync_channel(1);
    let mut stream = notify::recommended_watcher({
        let directory = directory.clone();
        let marker = marker.clone();
        move |event: notify::Result<notify::Event>| {
            if let Ok(change) = &event {
                if change.paths.contains(&marker) {
                    let _ = ready.try_send(());
                }
                if change.paths.contains(&closing) {
                    let _ = closed.try_send(());
                }
                if !change.paths.is_empty()
                    && change.paths.iter().all(|p| p.starts_with(&directory))
                {
                    return;
                }
            }
            handler.handle_event(event);
        }
    })?;
    let mut paths = stream.paths_mut();
    paths.add(path, mode)?;
    paths.add(&directory, RecursiveMode::NonRecursive)?;
    paths.commit()?;

    // Keep the marker changing until this stream sees a pulse. Its first
    // write may itself precede delivery.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(
                notify::Error::generic("FSEvents did not become ready").add_path(path.into())
            );
        }
        std::fs::write(&marker, left.as_nanos().to_le_bytes())?;
        match waiting.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(()) => {
                return Ok(FileWatcher {
                    _stream: Box::new(stream),
                    barrier: Some((scratch, delivered)),
                })
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(notify::Error::generic("FSEvents stream closed"))
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
