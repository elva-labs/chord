//! Counts of the times a file is read whole, so a test can say how often that
//! happens, which no machine's speed moves. Only a test build counts.

use std::path::Path;

#[cfg(test)]
static READ: std::sync::Mutex<std::collections::BTreeMap<std::path::PathBuf, u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Notes that the file at `path` was read whole.
#[cfg(test)]
pub(crate) fn read(path: &Path) {
    let mut read = READ.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *read.entry(path.to_path_buf()).or_default() += 1;
}

#[cfg(not(test))]
pub(crate) fn read(_: &Path) {}

/// How often the files under `folder` were read so far, or the file it is.
#[cfg(test)]
pub(crate) fn reads_under(folder: &Path) -> u64 {
    let read = READ.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    read.iter()
        .filter(|(path, _)| path.starts_with(folder))
        .map(|(_, times)| times)
        .sum()
}
