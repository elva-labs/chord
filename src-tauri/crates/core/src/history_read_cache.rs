//! Short-lived, bounded transcript reads shared by file-backed harnesses.
use crate::integrated::History;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime},
};

/// History and the offers derived from it must agree on what invalidates
/// a cached read, including a replacement with a preserved modification time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    size: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
    #[cfg(unix)]
    changed: (u64, u64, i64, i64),
}

impl Stamp {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        let meta = path.metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(Self {
            size: meta.len(),
            modified: meta.modified().ok()?,
            created: meta.created().ok(),
            #[cfg(unix)]
            changed: {
                use std::os::unix::fs::MetadataExt;
                (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
            },
        })
    }
}

struct Entry {
    path: PathBuf,
    variant: String,
    stamp: Stamp,
    read: Instant,
    bytes: usize,
    history: History,
}
const KEEP: usize = 64 * 1024 * 1024;
pub(crate) fn try_read(
    path: &Path,
    variant: String,
    load: impl FnOnce() -> Result<History, String>,
) -> Result<History, String> {
    static CACHE: OnceLock<Mutex<Vec<Entry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    read_in(cache, path, variant, load)
}

fn read_in(
    cache: &Mutex<Vec<Entry>>,
    path: &Path,
    variant: String,
    load: impl FnOnce() -> Result<History, String>,
) -> Result<History, String> {
    let Some(stamp) = Stamp::read(path) else {
        return load();
    };
    {
        let mut entries = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        entries.retain(|entry| entry.read.elapsed() < Duration::from_secs(5));
        if let Some(at) = entries
            .iter()
            .position(|e| e.path == path && e.variant == variant && e.stamp == stamp)
        {
            let mut entry = entries.remove(at);
            entry.read = Instant::now();
            let history = entry.history.clone();
            entries.push(entry);
            return Ok(history);
        }
    }
    let history = load()?;
    let bytes = serde_json::to_vec(&history).map_or(KEEP + 1, |v| v.len());
    if bytes <= KEEP && Stamp::read(path) == Some(stamp) {
        let mut entries = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        entries.retain(|e| e.path != path || e.variant != variant);
        while !entries.is_empty()
            && (entries.len() >= 8 || entries.iter().map(|e| e.bytes).sum::<usize>() + bytes > KEEP)
        {
            entries.remove(0);
        }
        entries.push(Entry {
            path: path.into(),
            variant,
            stamp,
            read: Instant::now(),
            bytes,
            history: history.clone(),
        });
    }
    Ok(history)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn a_replacement_with_the_same_length_and_time_is_a_new_record() {
        let home = crate::scratch::Scratch::new("history-file-replacement");
        let path = home.join("transcript");
        std::fs::write(&path, "first").unwrap();
        let original = Stamp::read(&path).unwrap();
        let other = home.join("other");
        std::fs::write(&other, "other").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(original.modified)
            .unwrap();
        std::fs::rename(other, &path).unwrap();
        assert_ne!(Stamp::read(&path).unwrap(), original);
    }

    #[test]
    fn unchanged_file_is_reused_and_an_append_invalidates_it() {
        let cache = Mutex::new(Vec::new());
        let home = crate::scratch::Scratch::new("history-file-cache");
        let path = home.path().join("transcript");
        std::fs::write(&path, "one").unwrap();
        assert!(
            read_in(&cache, &path, "one".into(), || Ok(History {
                cut: true,
                items: vec![]
            }))
            .unwrap()
            .cut
        );
        assert!(
            read_in(&cache, &path, "one".into(), || panic!(
                "unchanged transcript was parsed again"
            ))
            .unwrap()
            .cut
        );
        std::fs::write(&path, "a longer transcript").unwrap();
        assert!(
            !read_in(&cache, &path, "one".into(), || Ok(History::default()))
                .unwrap()
                .cut
        );
    }
}
