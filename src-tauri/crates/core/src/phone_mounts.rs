//! Use the OS mount table to group places without querying a drive that
//! may have stopped answering.
use std::path::{Path, PathBuf};

pub(super) struct Mounts(Vec<PathBuf>);

impl Mounts {
    pub(super) fn current() -> Self {
        Self(mount_points())
    }

    fn disk<'a>(&'a self, path: &'a Path) -> Option<&'a Path> {
        path.ancestors()
            .find(|p| p.parent().is_none() || self.is_mount(p))
    }

    pub(super) fn external<'a>(&'a self, path: &'a Path, home: &Path) -> Option<&'a Path> {
        self.disk(path)
            .filter(|disk| Some(*disk) != self.disk(home))
    }

    pub(super) fn is_mount(&self, path: &Path) -> bool {
        self.0.iter().any(|p| p == path)
    }

    pub(super) fn container(&self, path: &Path, home: &Path) -> bool {
        if path == home {
            return false;
        }
        // On macOS the volume directory itself can share the home disk.
        if cfg!(target_os = "macos") && path == Path::new("/Volumes") {
            return true;
        }
        self.external(path, home).is_some() && self.0.iter().any(|p| p.parent() == Some(path))
    }
}

#[cfg(target_os = "macos")]
fn mount_points() -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    // SAFETY: a null buffer asks for the count. MNT_NOWAIT returns cached
    // data even when a network filesystem is unavailable.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count <= 0 {
        return Vec::new();
    }
    let mut entries = Vec::<libc::statfs>::with_capacity(count as usize + 8);
    let bytes = entries.capacity() * std::mem::size_of::<libc::statfs>();
    // SAFETY: the byte count matches the allocation. The result is the
    // number of complete entries initialized by getfsstat.
    unsafe {
        let n = libc::getfsstat(entries.as_mut_ptr(), bytes as libc::c_int, libc::MNT_NOWAIT);
        entries.set_len((n.max(0) as usize).min(entries.capacity()));
    }
    entries
        .iter()
        .map(|entry| {
            let bytes = entry
                .f_mntonname
                .iter()
                .copied()
                .take_while(|b| *b != 0)
                .map(|b| b as u8)
                .collect();
            PathBuf::from(std::ffi::OsString::from_vec(bytes))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn mount_points() -> Vec<PathBuf> {
    let text = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    text.lines()
        .filter_map(|line| line.split_ascii_whitespace().nth(4))
        .map(|name| {
            PathBuf::from(
                name.replace("\\040", " ")
                    .replace("\\011", "\t")
                    .replace("\\012", "\n")
                    .replace("\\134", "\\"),
            )
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn mount_points() -> Vec<PathBuf> {
    // Drive letters and UNC shares have distinct path roots.
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_on_a_volume_share_a_disk_but_its_mount_container_is_excluded() {
        let base = crate::scratch::Scratch::new("phone-mounts");
        let home = base.join("home");
        let other = base.join("other");
        let disks = other.join("disks");
        let work = disks.join("work");
        let mounts = Mounts(vec![home.clone(), other.clone(), work.clone()]);
        assert!(mounts.container(&disks, &home));
        assert!(!mounts.container(&work, &home));
        assert!(!mounts.container(&home, &home));
        assert_eq!(
            mounts.external(&work.join("a"), &home),
            Some(work.as_path())
        );
        assert_eq!(
            mounts.external(&work.join("b"), &home),
            Some(work.as_path())
        );
        assert_eq!(mounts.external(&home.join("projects"), &home), None);
    }
}
