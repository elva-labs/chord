//! What the records of every harness share: the row a past session is
//! listed as, and the reads of a record's head and tail and of its times
//! and titles, which read defensively: what cannot be read is missing,
//! never an error.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// How much of the head or the tail of a record is read looking for a
/// title. A long session is megabytes; the first exchange is where the
/// subject is, and names given to a session are appended as it goes, so the
/// latest is near the end.
pub(crate) const TITLE_SCAN_BYTES: usize = 64 * 1024;
/// The most read from the end of a file looking for the last turn, where the
/// first window holds none: records of other kinds can run to hundreds of
/// kilobytes after it. The window grows fourfold until it holds one or this
/// is reached.
const TURN_SCAN_BYTES: usize = 1024 * 1024;
/// A title is a row in a narrow pane, not a paragraph.
pub(crate) const TITLE_MAX_CHARS: usize = 80;

/// A folder resolved first and then as given, so that one written through a
/// symlinked folder, such as `/tmp` on macOS, matches one written through
/// its target, `/private/tmp`, either way round. On Windows, a folder whose
/// drive letter is lower case is also given with it in upper case, as
/// resolving it does where the folder is still there.
pub(crate) fn forms(path: &Path) -> Vec<PathBuf> {
    let mut forms = Vec::new();
    if let Ok(resolved) = dunce::canonicalize(path) {
        forms.push(resolved);
    }
    if !forms.contains(&path.to_path_buf()) {
        forms.push(path.to_path_buf());
    }
    if cfg!(windows) {
        if let Some(upper) = upper_drive(path) {
            if !forms.contains(&upper) {
                forms.push(upper);
            }
        }
    }
    forms
}

/// Relative directories, comparing known spellings before resolving an alias.
#[derive(Default)]
pub(crate) struct CwdForms(std::collections::HashMap<PathBuf, Vec<PathBuf>>);
impl CwdForms {
    pub(crate) fn within(&mut self, roots: &[PathBuf], cwd: &Path) -> Option<PathBuf> {
        if let Some(relative) = roots.iter().find_map(|root| cwd.strip_prefix(root).ok()) {
            return Some(relative.to_path_buf());
        }
        let forms = self
            .0
            .entry(cwd.to_path_buf())
            .or_insert_with(|| forms(cwd));
        forms.iter().find_map(|cwd| {
            roots
                .iter()
                .find_map(|root| cwd.strip_prefix(root).ok().map(Path::to_path_buf))
        })
    }
    pub(crate) fn shown(&mut self, project: &Path, roots: &[PathBuf], cwd: &str) -> Option<String> {
        let path = Path::new(cwd);
        if let Ok(relative) = path.strip_prefix(project) {
            return (!relative.as_os_str().is_empty()).then(|| cwd.to_owned());
        }
        if let Some(shown) = roots.iter().find_map(|root| rebase(path, root, project)) {
            return shown;
        }
        let forms = self
            .0
            .entry(path.to_path_buf())
            .or_insert_with(|| forms(path));
        forms
            .iter()
            .find_map(|path| roots.iter().find_map(|root| rebase(path, root, project)))
            .unwrap_or_else(|| Some(cwd.to_owned()))
    }
}

/// Replace only the root, retaining the suffix and its separator as recorded.
fn rebase(path: &Path, root: &Path, project: &Path) -> Option<Option<String>> {
    let relative = path.strip_prefix(root).ok()?;
    if relative.as_os_str().is_empty() {
        return Some(None);
    }
    let text = path.to_str()?;
    let suffix = relative.to_str()?;
    let boundary = text.len().checked_sub(suffix.len())?;
    let separator = text[..boundary].chars().next_back()?;
    let project = project.to_str()?;
    let separator = if project.ends_with(std::path::is_separator) {
        String::new()
    } else {
        separator.to_string()
    };
    Some(Some(format!("{project}{separator}{suffix}")))
}

/// The path with its drive letter in upper case, for a path that starts
/// with one in lower case.
fn upper_drive(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    let mut chars = text.chars();
    let (letter, colon) = (chars.next()?, chars.next()?);
    (letter.is_ascii_lowercase() && colon == ':')
        .then(|| PathBuf::from(format!("{}{}", letter.to_ascii_uppercase(), &text[1..])))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    /// The harness's session id, which its resume takes.
    pub id: String,
    /// Seconds since the epoch, for ordering and for the fallback label.
    pub modified: u64,
    /// Seconds since the epoch of the last entry the user or the agent
    /// wrote, which is when the session was last used: the file is written
    /// to on a resume or a quit with no turn in it. Absent when the end of
    /// the file holds no such entry, which reads as `modified`.
    pub active: Option<u64>,
    /// Seconds since the epoch of its first entry, where the record says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub began: Option<u64>,
    pub size: u64,
    /// Absent when the format moved, which is a missing title rather than a
    /// broken pane.
    pub title: Option<String>,
    /// Where the session ran when that is not the project itself: a worktree
    /// under it, which is where it resumes.
    pub cwd: Option<String>,
}

/// When the first entry of a record's head was written, in seconds since the
/// epoch.
pub(crate) fn first_at(head: &str) -> Option<u64> {
    head.lines().find_map(|line| {
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        epoch_seconds(value.get("timestamp")?.as_str()?)
    })
}

/// What `find` reads out of the end of the file, from a window that grows
/// from the title's until it finds something, holds the whole file or reaches
/// the most read for a turn.
pub(crate) fn last_in_tail(path: &Path, find: fn(&str) -> Option<u64>) -> Option<u64> {
    let mut window = TITLE_SCAN_BYTES;
    loop {
        let (tail, whole) = read_tail_of(path, window)?;
        if let Some(found) = find(&tail) {
            return Some(found);
        }
        if whole || window >= TURN_SCAN_BYTES {
            return None;
        }
        window = (window * 4).min(TURN_SCAN_BYTES);
    }
}

/// Seconds since the epoch of an RFC 3339 time in UTC, such as
/// `2026-11-20T10:11:12.345Z`, or with a numeric offset.
pub(crate) fn epoch_seconds(text: &str) -> Option<u64> {
    let number = |range: std::ops::Range<usize>| -> Option<i64> { text.get(range)?.parse().ok() };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if text.get(4..5)? != "-" || text.get(7..8)? != "-" || !(1..=12).contains(&month) {
        return None;
    }
    // Days from the civil date, counted from 1970-01-01.
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let of_year = shifted - era * 400;
    let of_month = (month + 9) % 12;
    let of_era_day = (153 * of_month + 2) / 5 + day - 1;
    let of_era = of_year * 365 + of_year / 4 - of_year / 100 + of_era_day;
    let days = era * 146_097 + of_era - 719_468;
    let rest = text.get(19..)?;
    let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match rest.chars().next()? {
        'Z' | 'z' => 0,
        sign @ ('+' | '-') => {
            let hours: i64 = rest.get(1..3)?.parse().ok()?;
            let minutes: i64 = rest.get(4..6).and_then(|m| m.parse().ok()).unwrap_or(0);
            let total = hours * 3600 + minutes * 60;
            if sign == '+' {
                total
            } else {
                -total
            }
        }
        _ => return None,
    };
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset;
    u64::try_from(seconds).ok()
}

pub(crate) fn read_head(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut buffer = vec![0u8; TITLE_SCAN_BYTES];
    let read = file.read(&mut buffer).ok()?;
    buffer.truncate(read);
    Some(String::from_utf8_lossy(&buffer).to_string())
}

/// The last stretch of the file, whole lines only: the first line of the
/// buffer is cut off unless the buffer holds the whole file.
pub(crate) fn read_tail(path: &Path) -> Option<String> {
    read_tail_of(path, TITLE_SCAN_BYTES).map(|(text, _)| text)
}

/// The last `window` bytes of the file as whole lines, and whether that is
/// the whole file.
fn read_tail_of(path: &Path, window: usize) -> Option<(String, bool)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(window as u64);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buffer = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut buffer).ok()?;
    let text = String::from_utf8_lossy(&buffer).to_string();
    if start == 0 {
        return Some((text, true));
    }
    Some((
        text.split_once('\n')
            .map(|(_, rest)| rest.to_string())
            .unwrap_or_default(),
        false,
    ))
}

/// One line, trimmed, short enough for a narrow pane.
pub fn tidy(text: &str) -> String {
    let single: String = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");

    let trimmed = single.trim();
    if trimmed.chars().count() <= TITLE_MAX_CHARS {
        return trimmed.to_string();
    }
    let cut: String = trimmed.chars().take(TITLE_MAX_CHARS).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listed_cwds_keep_the_recorded_spelling() {
        let project = Path::new("/home/ada/dev/demo");
        let roots = vec![project.to_path_buf(), PathBuf::from("/resolved/demo")];
        let mut cache = CwdForms::default();
        for cwd in [
            "/home/ada/dev/demo/.claude/worktrees/gerrit",
            "/home/ada/dev/demo//.claude/./worktrees/gerrit",
        ] {
            assert_eq!(cache.shown(project, &roots, cwd).as_deref(), Some(cwd));
        }
        assert_eq!(cache.shown(project, &roots, "/home/ada/dev/demo"), None);
        assert_eq!(cache.shown(project, &roots, "/resolved/demo"), None);
        assert_eq!(
            cache
                .shown(project, &roots, "/resolved/demo/.claude/worktrees/gerrit")
                .as_deref(),
            Some("/home/ada/dev/demo/.claude/worktrees/gerrit")
        );
    }

    #[cfg(windows)]
    #[test]
    fn listed_windows_cwds_keep_mixed_separators_and_drive_case() {
        let project = Path::new(r"c:\dev\demo");
        let roots = vec![project.to_path_buf(), PathBuf::from(r"C:\real\demo")];
        let mut cache = CwdForms::default();
        let cwd = r"c:\dev\demo/worktrees\topic";
        assert_eq!(cache.shown(project, &roots, cwd).as_deref(), Some(cwd));
        assert_eq!(
            cache
                .shown(project, &roots, r"C:\real\demo/worktrees\topic")
                .as_deref(),
            Some(r"c:\dev\demo/worktrees\topic")
        );
    }

    #[cfg(unix)]
    #[test]
    fn review_cwd_resolution_is_cached_and_text_matches_do_not_resolve() {
        let home = crate::scratch::Scratch::new("cwd-cache");
        let real = home.join("real");
        let link = home.join("link");
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let roots = vec![dunce::canonicalize(real).unwrap()];
        let mut cache = CwdForms::default();
        for _ in 0..10 {
            assert!(cache.within(&roots, &roots[0]).is_some());
        }
        assert!(cache.0.is_empty());
        for _ in 0..10 {
            assert!(cache.within(&roots, &link).is_some());
        }
        assert_eq!(cache.0.len(), 1);
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&home, &link).unwrap();
        assert_eq!(cache.within(&roots, &link), Some(PathBuf::new()));
    }

    #[test]
    fn a_lower_case_drive_letter_is_also_given_in_upper_case() {
        assert_eq!(
            upper_drive(Path::new("c:\\dev\\demo")),
            Some(PathBuf::from("C:\\dev\\demo"))
        );
        assert_eq!(upper_drive(Path::new("C:\\dev")), None);
        assert_eq!(upper_drive(Path::new("/home/u")), None);
        assert_eq!(upper_drive(Path::new("")), None);
    }

    #[test]
    fn reads_an_rfc_3339_time_as_seconds_since_the_epoch() {
        assert_eq!(epoch_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            epoch_seconds("2026-11-20T10:11:12.345Z"),
            Some(1_795_169_472)
        );
        assert_eq!(
            epoch_seconds("2026-11-20T12:11:12+02:00"),
            epoch_seconds("2026-11-20T10:11:12Z")
        );
        assert_eq!(epoch_seconds("2024-02-29T00:00:00Z"), Some(1_709_164_800));
        assert_eq!(epoch_seconds("yesterday"), None);
    }
}
