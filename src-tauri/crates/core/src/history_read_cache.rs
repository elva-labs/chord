//! Short-lived, bounded transcript reads shared by file-backed harnesses.
use crate::integrated::History;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime},
};
struct Entry {
    path: PathBuf,
    variant: String,
    size: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
    read: Instant,
    bytes: usize,
    history: History,
}
const KEEP: usize = 64 * 1024 * 1024;
pub(crate) fn read(path: &Path, variant: String, load: impl FnOnce() -> History) -> History {
    try_read(path, variant, || Ok(load())).unwrap_or_default()
}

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
    let stamp = || {
        let m = std::fs::metadata(path).ok()?;
        Some((m.len(), m.modified().ok()?, m.created().ok()))
    };
    let Some((size, modified, created)) = stamp() else {
        return load();
    };
    {
        let mut entries = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        entries.retain(|entry| entry.read.elapsed() < Duration::from_secs(5));
        if let Some(at) = entries.iter().position(|e| {
            e.path == path
                && e.variant == variant
                && e.size == size
                && e.modified == modified
                && e.created == created
        }) {
            let mut entry = entries.remove(at);
            entry.read = Instant::now();
            let history = entry.history.clone();
            entries.push(entry);
            return Ok(history);
        }
    }
    let history = load()?;
    let bytes = serde_json::to_vec(&history).map_or(KEEP + 1, |v| v.len());
    if bytes <= KEEP && stamp() == Some((size, modified, created)) {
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
            size,
            modified,
            created,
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
