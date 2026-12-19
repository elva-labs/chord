//! Bounded message authors, loaded once and kept independently of session state.
//! The writer owns disk I/O; sending a message only changes the memory cache.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::integrated::MessageSender;

const KEEP: usize = 2000;
const MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
struct Author {
    message: String,
    sender: MessageSender,
}

enum WriteRequest {
    Changed,
    #[cfg(test)]
    Flush(mpsc::Sender<()>),
}

pub(crate) struct Reservation {
    authored: bool,
    evicted: Option<Author>,
}

pub(crate) struct Authors {
    held: Arc<Mutex<VecDeque<Author>>>,
    writer: mpsc::SyncSender<WriteRequest>,
}

impl Authors {
    pub(crate) fn new(home: Option<&Path>) -> Self {
        let file = home.map(|home| crate::home::dir(home).join("message-authors.json"));
        let held = file.as_deref().map(read).unwrap_or_default();
        Self::with_writer(held, move |authors| match &file {
            Some(file) => write(file, authors),
            None => Ok(()),
        })
    }

    fn with_writer(
        held: VecDeque<Author>,
        write: impl Fn(&VecDeque<Author>) -> std::io::Result<()> + Send + 'static,
    ) -> Self {
        let held = Arc::new(Mutex::new(held));
        let (writer, writes) = mpsc::sync_channel(1);
        let reading = Arc::clone(&held);
        if let Err(error) = std::thread::Builder::new()
            .name("message-authors".into())
            .spawn(move || {
                while let Ok(request) = writes.recv() {
                    let snapshot = reading.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if let Err(error) = write(&snapshot) {
                        eprintln!("chord: could not keep message authors: {error}");
                    }
                    match request {
                        WriteRequest::Changed => {}
                        #[cfg(test)]
                        WriteRequest::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                }
            })
        {
            eprintln!("chord: could not start message author writer: {error}");
        }
        Self { held, writer }
    }

    /// Reserves only authored ids. A user's id cannot borrow a kept author.
    pub(crate) fn reserve(
        &self,
        message: &str,
        sender: Option<&MessageSender>,
    ) -> Result<Reservation, String> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if held.iter().any(|author| author.message == message) {
            return Err("that message was sent already".into());
        }
        if let Some(sender) = sender.filter(|_| !message.is_empty() && message.len() <= 200) {
            held.push_back(Author {
                message: message.into(),
                sender: sender.clone().clean(),
            });
            let evicted = if held.len() > KEEP {
                held.pop_front()
            } else {
                None
            };
            drop(held);
            self.changed();
            return Ok(Reservation {
                authored: true,
                evicted,
            });
        }
        Ok(Reservation {
            authored: false,
            evicted: None,
        })
    }

    pub(crate) fn forget(&self, message: &str, reservation: Reservation) {
        if !reservation.authored {
            return;
        }
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let before = held.len();
        held.retain(|author| author.message != message);
        let mut changed = before != held.len();
        if let Some(evicted) = reservation.evicted {
            if held.len() < KEEP && !held.iter().any(|author| author.message == evicted.message) {
                held.push_front(evicted);
                changed = true;
            }
        }
        drop(held);
        if changed {
            self.changed();
        }
    }

    pub(crate) fn get(&self, message: &str) -> Option<MessageSender> {
        self.held
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|author| author.message == message)
            .map(|author| author.sender.clone())
    }

    fn changed(&self) {
        if let Err(mpsc::TrySendError::Disconnected(_)) =
            self.writer.try_send(WriteRequest::Changed)
        {
            eprintln!("chord: message author writer is unavailable");
        }
    }

    #[cfg(test)]
    pub(crate) fn test_writer(write: impl Fn() -> std::io::Result<()> + Send + 'static) -> Self {
        Self::with_writer(VecDeque::new(), move |_| write())
    }

    #[cfg(test)]
    pub(crate) fn flush(&self) {
        let (done, waited) = mpsc::channel();
        self.writer.send(WriteRequest::Flush(done)).unwrap();
        waited
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }
}

fn read(file: &Path) -> VecDeque<Author> {
    let meta = match std::fs::symlink_metadata(file) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return VecDeque::new(),
        Err(error) => {
            eprintln!("chord: could not read {}: {error}", file.display());
            return VecDeque::new();
        }
    };
    let load = || -> Result<VecDeque<Author>, String> {
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err("not a small regular file".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(file)
            .map_err(|e| e.to_string())?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("file is too large".into());
        }
        let entries: Vec<serde_json::Value> =
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let mut kept = VecDeque::<Author>::new();
        for entry in entries {
            let Ok(mut author) = serde_json::from_value::<Author>(entry) else {
                continue;
            };
            if author.message.is_empty() || author.message.len() > 200 {
                continue;
            }
            author.sender = author.sender.clean();
            kept.retain(|before| before.message != author.message);
            kept.push_back(author);
            while kept.len() > KEEP {
                kept.pop_front();
            }
        }
        Ok(kept)
    };
    match load() {
        Ok(kept) => kept,
        Err(error) => {
            eprintln!("chord: could not read {}: {error}", file.display());
            VecDeque::new()
        }
    }
}

fn write(file: &Path, authors: &VecDeque<Author>) -> std::io::Result<()> {
    let parent = file.parent().expect("author file has a parent");
    std::fs::create_dir_all(parent)?;
    let temporary: PathBuf = parent.join(format!("message-authors.{}.tmp", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut out = options.open(&temporary)?;
        let bytes = serde_json::to_vec(authors)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
        std::fs::rename(&temporary, file)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn bounds_only_authors_and_reads_once() {
        let home = Scratch::new("authors-bounded");
        let cache = Authors::new(Some(&home));
        for at in 0..KEEP + 10 {
            cache.reserve(&format!("user-{at}"), None).unwrap();
        }
        assert!(cache.held.lock().unwrap().is_empty());
        assert!(!crate::home::dir(&home)
            .join("message-authors.json")
            .exists());
        for at in 0..KEEP + 10 {
            cache
                .reserve(&format!("author-{at}"), Some(&MessageSender::Chord))
                .unwrap();
        }
        assert!(cache.get("author-9").is_none());
        assert_eq!(cache.get("author-10"), Some(MessageSender::Chord));
        cache.flush();
        let again = Authors::new(Some(&home));
        assert_eq!(again.held.lock().unwrap().len(), KEEP);
        std::fs::remove_file(crate::home::dir(&home).join("message-authors.json")).unwrap();
        assert_eq!(again.get("author-10"), Some(MessageSender::Chord));
    }

    #[test]
    fn a_refused_send_restores_the_author_it_displaced() {
        let cache = Authors::test_writer(|| Ok(()));
        for at in 0..KEEP {
            cache
                .reserve(&format!("m-{at}"), Some(&MessageSender::Chord))
                .unwrap();
        }
        let reservation = cache
            .reserve("refused", Some(&MessageSender::Chord))
            .unwrap();
        assert!(cache.get("m-0").is_none());
        cache.forget("refused", reservation);
        assert_eq!(cache.get("m-0"), Some(MessageSender::Chord));
        assert!(cache.get("refused").is_none());
        assert_eq!(cache.held.lock().unwrap().len(), KEEP);
        cache.flush();
    }

    #[test]
    fn loaded_authors_are_cleaned_and_unknown_records_are_skipped() {
        let home = Scratch::new("authors-clean");
        let file = crate::home::dir(&home).join("message-authors.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let hidden = "\n\u{200b}\u{200c}\u{200d}\u{2060}\u{feff}\u{202e}";
        let entries = serde_json::json!([
            {"message":"plugin","sender":{"kind":"plugin","name":format!("Cal{hidden}endar{}", "x".repeat(200))}},
            {"message":"session","sender":{"kind":"session","token":"token","name":format!("Bui{hidden}lder")}},
            {"message":"future","sender":{"kind":"future"}},
            {"message":"user","sender":null}
        ]);
        std::fs::write(&file, entries.to_string()).unwrap();
        let cache = Authors::new(Some(&home));
        assert_eq!(cache.held.lock().unwrap().len(), 2);
        assert_eq!(
            cache.get("session"),
            Some(MessageSender::Session {
                token: "token".into(),
                name: "Builder".into()
            })
        );
        let Some(MessageSender::Plugin { name }) = cache.get("plugin") else {
            panic!("plugin missing")
        };
        assert!(name.starts_with("Calendar"));
        assert_eq!(name.chars().count(), 100);
        assert!(cache.get("future").is_none());
    }

    #[test]
    fn unreadable_and_unwritable_paths_leave_authors_in_memory() {
        let home = Scratch::new("authors-broken-path");
        let file = crate::home::dir(&home).join("message-authors.json");
        std::fs::create_dir_all(&file).unwrap();
        let cache = Authors::new(Some(&home));
        cache.reserve("m", Some(&MessageSender::Chord)).unwrap();
        cache.flush();
        assert_eq!(cache.get("m"), Some(MessageSender::Chord));
        assert!(cache.reserve("m", None).is_err());
    }
}
