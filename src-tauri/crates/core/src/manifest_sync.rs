//! Harness manifests as the Chord account's sync reads and writes them.
//!
//! The sync reads every file in the manifests' folder whose name is an id
//! and sends the text of each that reads. It writes a manifest that
//! arrives only as `<id>.toml` in the folder, and only over the bytes it
//! read there, so a change made here meanwhile is not overwritten. It
//! never turns one on: a file that arrives or changes is off by the
//! switch's hash until the user turns it on here, and a switch left here
//! for the very bytes that arrive, such as for a file deleted here before
//! or a version replaced since, is dropped before they are written. A
//! removal that arrives deletes the file and drops its switch, so the same
//! bytes coming back later are off too.

use std::collections::BTreeMap;
use std::path::Path;

use crate::account_sync::items::{HarnessFile, Harnesses};
use crate::manifest::{self, EXTENSION};

/// The manifests in the folder on the machine whose home is `home`, by id,
/// or none where the folder is there and could not be listed whole, so a
/// folder that cannot be read is never taken for one emptied by hand.
pub fn read(home: &Path) -> Option<Harnesses> {
    let folder = manifest::folder(home);
    let mut files = BTreeMap::new();
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Some(Harnesses {
                folder: false,
                files,
            })
        }
        Err(_) => return None,
    };
    for entry in entries {
        let entry = entry.ok()?;
        let file = entry.file_name().to_string_lossy().to_string();
        let Ok(id) = manifest::file_stem(&file) else {
            continue;
        };
        if manifest::synced_id_problem(id).is_some() {
            continue;
        }
        let found = manifest::read_one(&entry.path());
        // The text sent is of the bytes that read, read again and checked
        // against their hash, so a file changing between the two reads is
        // not sent as what read.
        let text = found
            .manifest
            .as_ref()
            .ok()
            .and_then(|_| std::fs::read(entry.path()).ok())
            .filter(|bytes| found.hash.as_deref() == Some(manifest::hash(bytes).as_str()))
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map(|text| text.strip_prefix('\u{feff}').unwrap_or(&text).to_string());
        files.insert(
            id.to_string(),
            HarnessFile {
                hash: found.hash,
                text,
            },
        );
    }
    Some(Harnesses {
        folder: true,
        files,
    })
}

/// Writes the manifest `id` with `text`, or removes it for none, where its
/// file's bytes still hash as `was`, none for no file there; a file that
/// changed since is left as it is. A removal drops the manifest's switch,
/// and a switch for the bytes of `text` is dropped before they are written.
pub fn write(home: &Path, id: &str, text: Option<&str>, was: Option<&str>) -> Result<(), String> {
    if let Some(problem) = manifest::synced_id_problem(id) {
        return Err(problem);
    }
    let file = format!("{id}.{EXTENSION}");
    let Some(text) = text else {
        let was = was.ok_or(manifest::CHANGED)?;
        return manifest::remove(home, &file, was);
    };
    if text.len() as u64 > manifest::LARGEST {
        return Err(format!(
            "the manifest is larger than {} KB",
            manifest::LARGEST / 1024
        ));
    }
    let path = manifest::folder(home).join(&file);
    let before = match std::fs::symlink_metadata(&path) {
        Err(_) if was.is_none() => String::new(),
        Err(_) => return Err(manifest::CHANGED.into()),
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(format!(
                "{} is a link or not a plain file, so Chord does not write over it",
                manifest::code(&file)
            ))
        }
        Ok(_) => {
            let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
            if Some(manifest::hash(&bytes).as_str()) != was {
                return Err(manifest::CHANGED.into());
            }
            String::from_utf8(bytes).map_err(|_| manifest::CHANGED.to_string())?
        }
    };
    let mut switches = manifest::switches(home);
    if switches.on.get(id) == Some(&manifest::hash(text.as_bytes())) {
        switches.on.remove(id);
        manifest::save_switches(home, &switches)?;
    }
    if crate::hook::write_whole_at(&path, text, Some(&before))? {
        Ok(())
    } else {
        Err(manifest::CHANGED.into())
    }
}

#[cfg(test)]
#[path = "manifest_sync_tests.rs"]
mod tests;
