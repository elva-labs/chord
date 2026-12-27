use notify::{EventHandler, RecursiveMode, Watcher};
use std::path::Path;

pub(crate) type Stream = Box<dyn Watcher + Send>;

#[cfg(not(target_os = "macos"))]
pub(crate) type FileWatcher = Stream;

// Native watches are owned by their worker. Dropping its sender requests
// shutdown without waiting for FSEvents while holding the registry lock.
#[cfg(target_os = "macos")]
pub(crate) type FileWatcher = Box<dyn Send>;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Backend {
    Native,
    #[cfg(test)]
    Polling,
}

impl Backend {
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

    pub(crate) fn direct(
        self,
        path: &Path,
        mode: RecursiveMode,
        handler: impl EventHandler,
    ) -> notify::Result<Stream> {
        let mut watcher = self.open(handler)?;
        watcher.watch(path, mode)?;
        Ok(watcher)
    }

    pub(crate) fn subscribe(
        self,
        path: &Path,
        mode: RecursiveMode,
        handler: impl EventHandler + Clone,
    ) -> notify::Result<FileWatcher> {
        match self {
            #[cfg(target_os = "macos")]
            Self::Native => {
                // Report missing paths to the subscriber before handing
                // stream startup to the worker.
                if !path.try_exists()? {
                    return Err(notify::Error::path_not_found().add_path(path.to_owned()));
                }
                let (stop, ending) = std::sync::mpsc::channel();
                let path = path.to_owned();
                std::thread::Builder::new()
                    .name("file-watch".into())
                    .spawn(move || {
                        if ending
                            .try_recv()
                            .is_err_and(|e| e == std::sync::mpsc::TryRecvError::Disconnected)
                        {
                            return;
                        }
                        if let Err(error) = live_stream(&path, mode, handler, ending) {
                            eprintln!("could not watch {}: {error}", path.display());
                        }
                    })?;
                Ok(Box::new(stop))
            }
            #[cfg(all(test, target_os = "macos"))]
            Self::Polling => Ok(Box::new(self.direct(path, mode, handler)?)),
            #[cfg(not(target_os = "macos"))]
            backend => backend.direct(path, mode, handler),
        }
    }
}

#[cfg(target_os = "macos")]
fn live_stream(
    path: &Path,
    mode: RecursiveMode,
    mut handler: impl EventHandler + Clone,
    ending: std::sync::mpsc::Receiver<()>,
) -> notify::Result<()> {
    use notify::{ErrorKind, PathOp, WatchPathConfig};
    use std::sync::mpsc::{sync_channel, RecvTimeoutError};
    use std::time::{Duration, Instant};

    // The marker shares the stream even for read-only trees and watches
    // on individual files. A temporary directory is optional.
    let scratch = tempfile::tempdir()
        .or_else(|_| tempfile::tempdir_in("/tmp"))
        .ok();
    let directory = scratch
        .as_ref()
        .and_then(|dir| dir.path().canonicalize().ok());
    let (ready, waiting) = sync_channel(1);
    let (closed, delivered) = sync_channel(1);
    let mut stream = notify::recommended_watcher({
        let mut handler = handler.clone();
        let directory = directory.clone();
        let root = path.to_owned();
        let mut seen = false;
        move |event: notify::Result<notify::Event>| {
            if let (Some(dir), Ok(change)) = (&directory, &event) {
                if !change.paths.is_empty() && change.paths.iter().all(|p| p.starts_with(dir)) {
                    for p in &change.paths {
                        if !seen && p.ends_with("ready") {
                            seen = true;
                            // Each stream reconciles edits made before it was live.
                            // Opening a project can therefore trigger extra refreshes.
                            handler.handle_event(Ok(super::rescan(&root)));
                            let _ = ready.try_send(());
                        }
                        if p.ends_with("closing") {
                            let _ = closed.try_send(());
                        }
                    }
                    return;
                }
            }
            handler.handle_event(event);
        }
    })?;
    // FSEvents reports the spelling registered here. File events use the
    // resolved root, while startup rescans identify the subscription.
    let resolved = path.canonicalize()?;
    let mut paths = vec![PathOp::Watch(resolved.clone(), WatchPathConfig::new(mode))];
    if let Some(dir) = &directory {
        paths.push(PathOp::watch_non_recursive(dir));
    }
    let marker = match stream.update_paths(paths) {
        Ok(()) => directory,
        // Operations before the failed one remain in effect.
        Err(error)
            if error
                .origin
                .as_ref()
                .is_some_and(|op| op.as_path() != resolved) =>
        {
            None
        }
        Err(error) if matches!(error.source.kind, ErrorKind::MaxFilesWatch) => {
            // The FSEvents root budget is shared by all live streams.
            drop(stream);
            let mut poller = notify::PollWatcher::new(
                handler.clone(),
                notify::Config::default().with_poll_interval(super::POLL_EVERY),
            )?;
            poller.watch(&resolved, mode)?;
            handler.handle_event(Ok(super::rescan(path)));
            let _ = ending.recv();
            return Ok(());
        }
        Err(error) => return Err(error.source),
    };
    let Some(directory) = marker else {
        eprintln!(
            "watching {} without a temporary readiness marker",
            path.display()
        );
        handler.handle_event(Ok(super::rescan(path)));
        let _ = ending.recv();
        return Ok(());
    };

    let started = Instant::now();
    let mut warned = false;
    while matches!(ending.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
        if let Err(error) = std::fs::write(
            directory.join("ready"),
            started.elapsed().as_nanos().to_le_bytes(),
        ) {
            eprintln!("could not mark readiness for {}: {error}", path.display());
            break;
        }
        let interval = if warned {
            Duration::from_secs(2)
        } else {
            Duration::from_millis(100)
        };
        match waiting.recv_timeout(interval) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if !warned && started.elapsed() >= Duration::from_secs(30) {
                    eprintln!("still waiting for FSEvents on {}", path.display());
                    warned = true;
                }
            }
        }
    }
    let _ = ending.recv();
    // notify purges pending device events at shutdown. Give earlier
    // writes a chance to reach other streams before releasing this one.
    // The callback stays active during shutdown, so events can arrive
    // after drop (up to 1.4 seconds observed under load).
    if std::fs::write(directory.join("closing"), b"").is_ok() {
        let _ = delivered.recv_timeout(Duration::from_secs(2));
    }
    Ok(())
}
