//! The files an HTML page the agent presented may load from its own
//! folder: images, stylesheets, fonts, audio and video it names by a
//! relative path, in that folder or a folder under it.
//!
//! The page is the agent's, and what it says may have come from anywhere,
//! so the rule is narrow. A file is served only when every one of these
//! holds, checked where the files are, after `..` and symlinks resolve:
//!
//! - the path is relative, in plain `/`-separated names, with no `..`, no
//!   empty or `.` name, no `\`, no `:` and no NUL, so it names no drive,
//!   no other scheme and no stream of a file;
//! - no name in it, nor in where it resolves to, starts with a dot: a
//!   hidden file or folder is where a secret is kept (`.env`, `.git`,
//!   `.ssh`), and no page needs one to draw;
//! - it resolves to a regular file under the page's folder;
//! - that file is of a kind a page loads, by its extension: one with none,
//!   a key or a config file, is never served;
//! - the page's folder is not the root of a file system, the top of a disk
//!   mounted under another included on macOS and Linux, nor the home
//!   directory or a folder above it, which would put the whole of a user's
//!   files in reach of a page left there;
//! - a whole read is at most [`PAGE_FILE_CAP`]; a ranged one, which is how
//!   audio and video are read, at most [`PAGE_FILE_CHUNK`] at a time.
//!
//! When the user asks for it with "Load anyhow", one drawing of the page
//! may also load two more kinds of file, and only those the page's own
//! HTML names by a relative path: an image, stylesheet, font, audio or
//! video file above the page's folder, and a script file (`.js`, `.mjs`)
//! in the page's folder or a folder under it, or only in the page's folder
//! itself when that is the project's top or the page is in no project. A
//! script above the folder is never loaded: the page's own scripts can
//! read what a script they load defines, and a project's scripts are where
//! its keys are kept. Each file
//! is checked on every read, where the files are, after `..` and symlinks
//! resolve:
//!
//! - the page names it, with `..` and `.` taken as written, where a page
//!   loads a file: `src` or `href` on a `link`, `script`, `img`, `source`,
//!   `video` or `audio` tag, `srcset` on `img` or `source`, `poster` on
//!   `video`, or `url()` or a stylesheet's `@import` in its `<style>`
//!   elements and `style` attributes; nothing in a comment counts, and a
//!   script's text is not looked into. This is read more simply than a
//!   browser reads HTML, so a few odd pages are taken to name a file a
//!   browser would not see named; that loads only what the list shows;
//! - no name in the path, nor in where it resolves to below the folder it
//!   shares with the page's, starts with a dot, so a page in a hidden
//!   folder may load its neighbours there;
//! - one above the page's folder resolves inside the project the page is
//!   in: the top of its git repository or the Chord project folder holding
//!   it, whichever is nearer the page, and never the home directory, a
//!   folder above it, or the root of a disk; a script resolves inside the
//!   page's folder, or beside the page when it may load only those;
//! - it is of a kind a page loads, or a script in the page's folder;
//! - on macOS and Linux, it has one name: a hard link may lead to a file
//!   anywhere on the disk;
//! - the page's folder may be loaded from at all, as above, and the size
//!   caps hold.
//!
//! A file is checked, opened where the page's path leads without waiting
//! on it, refused unless it is a regular file, and checked again, and, on
//! macOS and Linux, is read only when what was opened is the file the
//! second check allowed.
//!
//! Nothing here remembers that the user asked: the app keeps that for the
//! one drawing, and this module answers whether a file may be loaded
//! anyhow, never whether it was asked for.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The most a file is read at once in whole: the cap a presented file has.
pub const PAGE_FILE_CAP: u64 = crate::show::MEDIA_CAP;

/// The most one ranged read returns, whatever range was asked for.
pub const PAGE_FILE_CHUNK: u64 = 1024 * 1024;

/// The type a file is served to a page as, by extension, for the kinds a
/// page may load from its folder; None for any other.
pub fn page_file_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "css" => "text/css",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        _ => return None,
    })
}

/// Whether a type is read a range at a time, and so may be larger than
/// [`PAGE_FILE_CAP`].
pub(crate) fn streamed(mime: &str) -> bool {
    mime.starts_with("video/") || mime.starts_with("audio/")
}

/// A file the page may load: what it is and how big.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PageFileInfo {
    pub mime: String,
    pub size: u64,
}

/// Part or all of a file the page loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageFile {
    pub mime: String,
    pub bytes: Vec<u8>,
    /// The whole file's size, which a ranged answer names.
    pub total: u64,
    /// Where `bytes` starts in the file.
    pub start: u64,
}

/// [`PageFile`] as the wire carries it, the bytes encoded.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageFileWire {
    pub mime: String,
    pub data: String,
    pub total: u64,
    pub start: u64,
}

impl TryFrom<PageFileWire> for PageFile {
    type Error = String;

    fn try_from(wire: PageFileWire) -> Result<Self, String> {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(wire.data)
            .map_err(|e| format!("came back unreadable: {e}"))?;
        Ok(PageFile {
            mime: wire.mime,
            bytes,
            total: wire.total,
            start: wire.start,
        })
    }
}

impl From<PageFile> for PageFileWire {
    fn from(file: PageFile) -> Self {
        use base64::Engine;
        PageFileWire {
            mime: file.mime,
            data: base64::engine::general_purpose::STANDARD.encode(file.bytes),
            total: file.total,
            start: file.start,
        }
    }
}

fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// The names of a path the page gave, or why it is refused. The path comes
/// decoded, as the page meant it.
fn names(file: &str) -> Result<Vec<&str>, String> {
    if file.is_empty() || file.starts_with('/') {
        return Err("is not a path inside the page's folder".into());
    }
    if file.contains(['\\', ':', '\0']) {
        return Err("is not a plain relative path".into());
    }
    let names: Vec<&str> = file.split('/').collect();
    for name in &names {
        match *name {
            "" | "." | ".." => return Err("is outside the page's folder".into()),
            name if hidden(name) => return Err("is hidden, and hidden files are not loaded".into()),
            _ => {}
        }
    }
    Ok(names)
}

/// Whether a folder is the root of a file system: it has no parent, or, on
/// macOS and Linux, another file system than its parent's is mounted
/// there, as a disk under `/Volumes` or `/mnt` is.
fn file_system_root(folder: &Path) -> bool {
    let Some(parent) = folder.parent() else {
        return true;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(folder), std::fs::metadata(parent)) {
            (Ok(at), Ok(above)) => at.dev() != above.dev(),
            _ => true,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = parent;
        false
    }
}

/// The folder a page may load from: the page's own, as it resolves, unless
/// it is a root or holds the home directory.
fn folder(page: &Path, home: Option<&Path>) -> Result<PathBuf, String> {
    let parent = page
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or("has no folder the page is in")?;
    let folder = std::fs::canonicalize(parent).map_err(|e| {
        format!("could not be looked for: the page's folder could not be read ({e})")
    })?;
    let root = file_system_root(&folder);
    let holds_home = home
        .and_then(|home| std::fs::canonicalize(home).ok())
        .is_some_and(|home| home.starts_with(&folder));
    if root || holds_home {
        return Err(
            "is not loaded: the page's folder holds the home directory or is a root, so a page there loads nothing from it"
                .into(),
        );
    }
    Ok(folder)
}

/// Where a file a page names resolves to, when the page may load it.
/// `file` is the path relative to the page's folder, decoded.
pub fn resolve(page: &Path, file: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    let (folder, joined) = joined(page, file, home)?;
    checked(&folder, &joined)
}

/// The page's folder and the path a file it names is at, as written.
fn joined(page: &Path, file: &str, home: Option<&Path>) -> Result<(PathBuf, PathBuf), String> {
    let names = names(file)?;
    let folder = folder(page, home)?;
    let joined = names
        .iter()
        .fold(folder.clone(), |path, name| path.join(name));
    Ok((folder, joined))
}

/// Where `joined` resolves, when a page in `folder` may load it.
fn checked(folder: &Path, joined: &Path) -> Result<PathBuf, String> {
    let target = std::fs::canonicalize(joined).map_err(|_| "is not there".to_string())?;
    let inside = target
        .strip_prefix(folder)
        .map_err(|_| "is outside the page's folder".to_string())?;
    for part in inside.components() {
        match part {
            Component::Normal(name) if name.to_str().is_some_and(|name| !hidden(name)) => {}
            Component::Normal(_) => {
                return Err("is hidden, and hidden files are not loaded".into());
            }
            _ => return Err("is outside the page's folder".into()),
        }
    }
    if page_file_type(&target).is_none() {
        return Err(
            "is not a kind a page loads: images, stylesheets, fonts, audio and video".into(),
        );
    }
    if !target.is_file() {
        return Err("is not a file".into());
    }
    Ok(target)
}

fn too_large(size: u64) -> String {
    format!(
        "is {} MB, more than the {} MB a page loads",
        size.div_ceil(1024 * 1024),
        PAGE_FILE_CAP / (1024 * 1024)
    )
}

/// What a file the page names is, or why the page may not load it.
pub fn check(page: &Path, file: &str, home: Option<&Path>) -> Result<PageFileInfo, String> {
    let target = resolve(page, file, home)?;
    let mime = page_file_type(&target).unwrap_or("application/octet-stream");
    let size = std::fs::metadata(&target)
        .map_err(|e| format!("could not be read: {e}"))?
        .len();
    if size > PAGE_FILE_CAP && !streamed(mime) {
        return Err(too_large(size));
    }
    Ok(PageFileInfo {
        mime: mime.to_string(),
        size,
    })
}

/// A file the page names, whole, or from `from` to `to` inclusive when a
/// range is asked for, cut to [`PAGE_FILE_CHUNK`].
pub fn read(
    page: &Path,
    file: &str,
    home: Option<&Path>,
    range: Option<(u64, Option<u64>)>,
) -> Result<PageFile, String> {
    let (folder, joined) = joined(page, file, home)?;
    let (handle, target) = opened(&joined, false, |joined| checked(&folder, joined))?;
    let mime = page_file_type(&target).unwrap_or("application/octet-stream");
    read_handle(handle, mime, range)
}

/// Why a file with more than one name is not loaded anyhow.
#[cfg(unix)]
const HARD_LINK: &str = "has more than one name, a hard link, and is not loaded anyhow";

/// A file opened at `joined` as written, and where it resolves, when
/// `check` allows that. The file is checked, opened without waiting on it,
/// refused unless it is a regular file, and checked again. On macOS and
/// Linux it is read only when what was opened is the file the second check
/// allowed, so a folder swapped for a symlink around the open is found out,
/// and with `single`, a file with more than one name is refused: a hard
/// link may lead to a file anywhere on the disk.
fn opened(
    joined: &Path,
    single: bool,
    check: impl Fn(&Path) -> Result<PathBuf, String>,
) -> Result<(std::fs::File, PathBuf), String> {
    check(joined)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let handle = options
        .open(joined)
        .map_err(|e| format!("could not be read: {e}"))?;
    let at = handle
        .metadata()
        .map_err(|e| format!("could not be read: {e}"))?;
    if !at.is_file() {
        return Err("is not a file".into());
    }
    let target = check(joined)?;
    let checked = std::fs::metadata(&target).map_err(|e| format!("could not be read: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (at.dev(), at.ino()) != (checked.dev(), checked.ino()) {
            return Err("changed while it was read, and was not loaded".into());
        }
        if single && at.nlink() > 1 {
            return Err(HARD_LINK.into());
        }
    }
    #[cfg(not(unix))]
    let _ = (checked, single);
    Ok((handle, target))
}

/// A file found to be one the page may load, whole or a range of it.
fn read_handle(
    mut handle: std::fs::File,
    mime: &str,
    range: Option<(u64, Option<u64>)>,
) -> Result<PageFile, String> {
    let mime = mime.to_string();
    let total = handle
        .metadata()
        .map_err(|e| format!("could not be read: {e}"))?
        .len();
    let Some((from, to)) = range else {
        if total > PAGE_FILE_CAP {
            return Err(too_large(total));
        }
        // Read no further than the cap, whatever the file has grown to
        // since its size was taken.
        let mut bytes = Vec::with_capacity(total as usize);
        (&mut handle)
            .take(PAGE_FILE_CAP + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("could not be read: {e}"))?;
        let total = bytes.len() as u64;
        if total > PAGE_FILE_CAP {
            return Err(too_large(total));
        }
        return Ok(PageFile {
            mime,
            bytes,
            total,
            start: 0,
        });
    };
    if from >= total {
        return Err(format!("has no byte {from}: it is {total} bytes"));
    }
    let last = to
        .unwrap_or(total - 1)
        .min(total - 1)
        .min(from + PAGE_FILE_CHUNK - 1);
    if last < from {
        return Err(format!("has no bytes from {from} to {last}"));
    }
    handle
        .seek(SeekFrom::Start(from))
        .map_err(|e| format!("could not be read: {e}"))?;
    let mut bytes = vec![0; (last - from + 1) as usize];
    handle
        .read_exact(&mut bytes)
        .map_err(|e| format!("could not be read: {e}"))?;
    Ok(PageFile {
        mime,
        bytes,
        total,
        start: from,
    })
}

/// The type a script file is served as, by extension; None for any other.
fn script_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    matches!(extension.as_str(), "js" | "mjs").then_some("text/javascript")
}

/// The type a file loaded anyhow is served as: a kind a page loads, or a
/// script.
fn anyhow_type(path: &Path) -> Option<&'static str> {
    page_file_type(path).or_else(|| script_type(path))
}

/// The most names in a page looked at for what it names.
const NAMES_LOOKED_AT: usize = 1024;

/// A file a page names that the narrow rule refuses for being above its
/// folder or a script, and why it may not be loaded anyhow either; None
/// when it may.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AnyhowFile {
    /// The path relative to the page's folder, `..` and `.` taken, decoded.
    pub file: String,
    pub refused: Option<String>,
}

/// What a page could load anyhow.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Anyhow {
    /// The names of the folders from the project's down to the page's,
    /// empty when the page is at the project's top or in no project. The
    /// app serves a drawing loaded anyhow at an address that holds them,
    /// so a path that climbs above the project leaves the drawing's
    /// address and is never answered.
    pub folder: Vec<String>,
    pub files: Vec<AnyhowFile>,
}

/// A relative path as a page names it, `.` and `..` taken as written: how
/// many folders it climbs above the page's, and the names under that. A
/// `..` that follows a name takes the name back.
fn lexical(file: &str) -> Result<(usize, Vec<&str>), String> {
    if file.is_empty() || file.starts_with('/') {
        return Err("is not a path inside the page's project".into());
    }
    if file.contains(['\\', ':', '\0']) {
        return Err("is not a plain relative path".into());
    }
    let mut ups = 0;
    let mut names: Vec<&str> = Vec::new();
    for name in file.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                if names.pop().is_none() {
                    ups += 1;
                }
            }
            name => names.push(name),
        }
    }
    if names.is_empty() {
        return Err("is not a file".into());
    }
    Ok((ups, names))
}

/// The path written as [`AnyhowFile::file`] is: `..` for each folder
/// climbed, then the names.
fn written(ups: usize, names: &[&str]) -> String {
    let mut parts = vec![".."; ups];
    parts.extend_from_slice(names);
    parts.join("/")
}

/// The tags whose text is not markup: what they hold names nothing, but
/// for the CSS a `<style>` holds.
const RAW_TEXT: [&str; 10] = [
    "script",
    "style",
    "textarea",
    "title",
    "xmp",
    "iframe",
    "noembed",
    "noframes",
    "noscript",
    "plaintext",
];

/// An attribute's value as the browser reads it: numeric character
/// references and the named ones a path may hold decoded. Any other is
/// left as written, so the name differs from the one the browser asks for
/// and is never matched.
fn attribute_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest[1..]
            .find(';')
            .filter(|end| *end <= 10)
            .and_then(|end| Some((character(&rest[1..1 + end])?, end + 2)));
        match decoded {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The character a reference names, between its `&` and `;`.
fn character(reference: &str) -> Option<char> {
    if let Some(number) = reference.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code).filter(|c| *c != '\0');
    }
    Some(match reference {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "period" => '.',
        "sol" => '/',
        "bsol" => '\\',
        "colon" => ':',
        "num" => '#',
        "quest" => '?',
        "percnt" => '%',
        "lowbar" => '_',
        "hyphen" | "dash" => '-',
        "nbsp" => '\u{a0}',
        _ => return None,
    })
}

/// A tag's attributes from `at`, just past its name, to its `>`: each
/// name lowercased and value as the browser reads it, and where the tag
/// ends.
fn attributes(html: &str, mut at: usize) -> (Vec<(String, String)>, usize) {
    let mut found = Vec::new();
    loop {
        let rest = &html[at..];
        let skipped = rest.len()
            - rest
                .trim_start_matches(|c: char| c.is_whitespace() || c == '/')
                .len();
        at += skipped;
        let rest = &html[at..];
        if rest.is_empty() {
            return (found, at);
        }
        if rest.starts_with('>') {
            return (found, at + 1);
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/'))
            .unwrap_or(rest.len())
            // A stray `=` is stepped over, so every turn moves on.
            .max(1);
        let name = rest[..end].to_ascii_lowercase();
        at += end;
        let after = &html[at..];
        let spaced = after.len() - after.trim_start().len();
        let Some(value) = after.trim_start().strip_prefix('=') else {
            found.push((name, String::new()));
            continue;
        };
        at += spaced + 1;
        let value_at = at + (value.len() - value.trim_start().len());
        let value = value.trim_start();
        let (text, used) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => match value[1..].find(quote) {
                Some(close) => (&value[1..1 + close], close + 2),
                None => (&value[1..], value.len()),
            },
            _ => {
                let close = value
                    .find(|c: char| c.is_whitespace() || c == '>')
                    .unwrap_or(value.len());
                (&value[..close], close)
            }
        };
        found.push((name, attribute_value(text)));
        at = value_at + used;
    }
}

/// What CSS names in `url()`.
fn css_urls(css: &str) -> Vec<String> {
    let mut names = Vec::new();
    for after in css.split("url(").skip(1) {
        let after = after.trim_start();
        let (quote, after) = match after.chars().next() {
            Some(quote @ ('"' | '\'')) => (quote, &after[1..]),
            _ => (')', after),
        };
        if let Some((name, _)) = after.split_once(quote) {
            names.push(name.trim().to_string());
        }
    }
    names
}

/// What a stylesheet names: in `url()`, and by a string after `@import`.
fn css_loads(css: &str) -> Vec<String> {
    let mut names = css_urls(css);
    for after in css.split("@import").skip(1) {
        let after = after.trim_start();
        if let Some(quote @ ('"' | '\'')) = after.chars().next() {
            if let Some((name, _)) = after[1..].split_once(quote) {
                names.push(name.to_string());
            }
        }
    }
    names
}

/// The files a page's HTML names where a page loads one: `src` and `href`
/// on `link`, `script`, `img`, `source`, `video` and `audio`, `srcset` on
/// `img` and `source`, `poster` on `video`, and in its `<style>` elements
/// and `style` attributes, `url()` and a stylesheet's `@import`. Comments
/// name nothing, and the text of a script or of any tag whose text is not
/// markup is not looked into.
fn html_names(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut names = Vec::new();
    let mut at = 0;
    while let Some(open) = html[at..].find('<') {
        let start = at + open;
        let rest = &html[start..];
        if rest.starts_with("<!--") {
            match html[start + 4..].find("-->") {
                Some(end) => at = start + 4 + end + 3,
                None => break,
            }
            continue;
        }
        let named = rest[1..]
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len() - 1);
        if named == 0 || !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            // An end tag, a doctype or a stray `<`.
            match rest.starts_with("</") || rest.starts_with("<!") || rest.starts_with("<?") {
                true => match html[start..].find('>') {
                    Some(end) => at = start + end + 1,
                    None => break,
                },
                false => at = start + 1,
            }
            continue;
        }
        let tag = &lower[start + 1..start + 1 + named];
        let (found, end) = attributes(html, start + 1 + named);
        at = end;
        for (name, value) in found {
            match (tag, name.as_str()) {
                ("link" | "script" | "img" | "source" | "video" | "audio", "src" | "href")
                | ("video", "poster") => names.push(value),
                ("img" | "source", "srcset") => names.extend(
                    value
                        .split(',')
                        .filter_map(|one| one.split_whitespace().next().map(str::to_string)),
                ),
                (_, "style") => names.extend(css_urls(&value)),
                _ => {}
            }
        }
        if RAW_TEXT.contains(&tag) {
            let close = raw_end(&lower, at, tag);
            if tag == "style" {
                names.extend(css_loads(&html[at..close]));
            }
            at = close;
        }
    }
    names
}

/// Where the text of a `tag` whose text is not markup ends, from `at` in
/// the lowercased HTML: at its end tag, `</` and the tag's name followed by
/// whitespace, `/` or `>`, or at the end of the HTML.
fn raw_end(lower: &str, at: usize, tag: &str) -> usize {
    let close = format!("</{tag}");
    let mut from = at;
    while let Some(found) = lower[from..].find(&close) {
        let end = from + found;
        match lower[end + close.len()..].chars().next() {
            None | Some('/' | '>') => return end,
            Some(c) if c.is_ascii_whitespace() => return end,
            _ => from = end + close.len(),
        }
    }
    lower.len()
}

/// What a page's HTML names by a relative path, as [`html_names`] finds
/// it, each written as [`written`] has it.
fn named(html: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    html_names(html)
        .into_iter()
        .take(NAMES_LOOKED_AT)
        .filter_map(|name| {
            let name = name.trim();
            let name = name.split(['?', '#']).next()?;
            if name.is_empty() || name.starts_with('/') || name.contains(':') {
                return None;
            }
            let name = crate::media_copies::percent_decoded(name)?;
            let (ups, names) = lexical(&name).ok()?;
            Some(written(ups, &names))
        })
        .filter(|name| seen.insert(name.clone()))
        .collect()
}

/// The page's HTML, up to the cap a presented file has.
fn page_html(page: &Path) -> Result<String, String> {
    let file =
        std::fs::File::open(page).map_err(|e| format!("could not be read: the page ({e})"))?;
    let mut bytes = Vec::new();
    file.take(PAGE_FILE_CAP)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("could not be read: the page ({e})"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The project the page's folder is in, as it resolves: the top of its git
/// repository or the Chord project folder `root`, whichever is nearer the
/// page. None when it is in neither, or the nearer is the home directory,
/// a folder above it, or the root of a disk.
fn project(folder: &Path, root: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    let git = folder
        .ancestors()
        .find(|at| at.join(".git").symlink_metadata().is_ok())
        .map(Path::to_path_buf);
    let chord = root
        .and_then(|root| std::fs::canonicalize(root).ok())
        .filter(|root| folder.starts_with(root));
    let nearer = [git, chord]
        .into_iter()
        .flatten()
        .max_by_key(|at| at.components().count())?;
    let home = home.and_then(|home| std::fs::canonicalize(home).ok());
    let reaches_home = home.is_some_and(|home| home.starts_with(&nearer));
    (!file_system_root(&nearer) && !reaches_home).then_some(nearer)
}

/// Why a script in a folder under the page's is refused for a page at its
/// project's top or in no project.
const SCRIPT_BELOW: &str = "is a script in a folder under the page's, and a page at its project's top loads anyhow only the scripts beside it";

/// Where a file the page names to load anyhow is, as written, and what
/// bounds it.
struct Place {
    folder: PathBuf,
    bound: PathBuf,
    ups: usize,
    /// Whether a script may be in a folder under the page's.
    scripts_below: bool,
    outside: &'static str,
    joined: PathBuf,
}

/// Where a file the page names resolves to, when it may be loaded anyhow.
/// `named` is what the page names, as [`named`] gives it.
fn resolve_anyhow(
    page: &Path,
    root: Option<&Path>,
    file: &str,
    home: Option<&Path>,
    named: &[String],
) -> Result<PathBuf, String> {
    let place = place_anyhow(page, root, file, home, named)?;
    checked_anyhow(&place, &place.joined)
}

/// Where a file the page names to load anyhow is, as written, when what
/// is written may be.
fn place_anyhow(
    page: &Path,
    root: Option<&Path>,
    file: &str,
    home: Option<&Path>,
    named: &[String],
) -> Result<Place, String> {
    let (ups, names) = lexical(file)?;
    if names.iter().any(|name| hidden(name)) {
        return Err("is hidden, and hidden files are not loaded".into());
    }
    let script = script_type(Path::new(names[names.len() - 1])).is_some();
    if ups == 0 && !script {
        return Err("is in the page's folder, and loads without Load anyhow".into());
    }
    if ups > 0 && script {
        return Err(
            "is a script above the page's folder, and only scripts in its folder load anyhow"
                .into(),
        );
    }
    if !named.iter().any(|one| *one == written(ups, &names)) {
        return Err("is not named by the page, and only what a page names loads anyhow".into());
    }
    let folder = folder(page, home)?;
    let top = project(&folder, root, home);
    // A page at its project's top, or in none, would otherwise reach every
    // script in the project: it loads anyhow only those beside it.
    let scripts_below = top.as_ref().is_some_and(|top| *top != folder);
    if script && names.len() > 1 && !scripts_below {
        return Err(SCRIPT_BELOW.into());
    }
    let bound = if ups == 0 {
        folder.clone()
    } else {
        top.ok_or(
            "is outside the page's folder, and the page is in no project files above it load from",
        )?
    };
    let outside = if ups == 0 {
        "is outside the page's folder"
    } else {
        "is outside the project the page is in"
    };
    let mut start = folder.as_path();
    for _ in 0..ups {
        start = start.parent().ok_or(outside)?;
    }
    let joined = names
        .iter()
        .fold(start.to_path_buf(), |path, name| path.join(name));
    Ok(Place {
        folder,
        bound,
        ups,
        scripts_below,
        outside,
        joined,
    })
}

/// Where `joined` resolves, when the file placed at `place` may be loaded
/// anyhow from there.
fn checked_anyhow(place: &Place, joined: &Path) -> Result<PathBuf, String> {
    let Place {
        folder,
        bound,
        ups,
        scripts_below,
        outside,
        ..
    } = place;
    let (ups, outside, scripts_below) = (*ups, *outside, *scripts_below);
    // `joined` is built from the page's folder, its parents and plain
    // names, so a path that leaves the bound as written is refused before
    // anything outside it is looked for: whether a file exists there is
    // not the page's to learn.
    if !joined.starts_with(bound) {
        return Err(outside.into());
    }
    let target = std::fs::canonicalize(joined).map_err(|_| "is not there".to_string())?;
    let inside = target
        .strip_prefix(bound)
        .map_err(|_| outside.to_string())?;
    if inside
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(outside.into());
    }
    // A hidden folder the page itself is in does not count: only a name
    // where the target's path leaves the page's folder does.
    let shared = target
        .components()
        .zip(folder.components())
        .take_while(|(a, b)| a == b)
        .count();
    for part in target.components().skip(shared) {
        match part {
            Component::Normal(name) if name.to_str().is_some_and(|name| !hidden(name)) => {}
            _ => return Err("is hidden, and hidden files are not loaded".into()),
        }
    }
    // The kind is taken from where the path resolves, so a name above the
    // folder that leads to a script by a symlink is refused as one.
    if ups > 0 && script_type(&target).is_some() {
        return Err(
            "is a script above the page's folder, and only scripts in its folder load anyhow"
                .into(),
        );
    }
    if !scripts_below && script_type(&target).is_some() && target.parent() != Some(folder.as_path())
    {
        return Err(SCRIPT_BELOW.into());
    }
    if anyhow_type(&target).is_none() {
        return Err(
            "is not a kind a page loads: images, stylesheets, fonts, audio, video and scripts"
                .into(),
        );
    }
    if !target.is_file() {
        return Err("is not a file".into());
    }
    Ok(target)
}

/// What a page could load anyhow: each file it names that the narrow rule
/// refuses for being above its folder or a script, with why it may not be
/// loaded anyhow either. `root` is the Chord project folder the page was
/// presented in, when there is one. Nothing is allowed by asking.
pub fn anyhow(page: &Path, root: Option<&Path>, home: Option<&Path>) -> Result<Anyhow, String> {
    let names = named(&page_html(page)?);
    let folder_at = folder(page, home)?;
    let folder = project(&folder_at, root, home)
        .and_then(|top| {
            folder_at
                .strip_prefix(&top)
                .ok()?
                .components()
                .map(|part| match part {
                    Component::Normal(name) => name.to_str().map(str::to_string),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
        })
        .unwrap_or_default();
    let files = names
        .iter()
        .filter(|name| name.starts_with("../") || script_type(Path::new(name.as_str())).is_some())
        .map(|name| AnyhowFile {
            file: name.clone(),
            refused: anyhow_info(page, root, name, home, &names).err(),
        })
        .collect();
    Ok(Anyhow { folder, files })
}

fn anyhow_info(
    page: &Path,
    root: Option<&Path>,
    file: &str,
    home: Option<&Path>,
    named: &[String],
) -> Result<PageFileInfo, String> {
    let target = resolve_anyhow(page, root, file, home, named)?;
    let mime = anyhow_type(&target).unwrap_or("application/octet-stream");
    let at = std::fs::metadata(&target).map_err(|e| format!("could not be read: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if at.nlink() > 1 {
            return Err(HARD_LINK.into());
        }
    }
    let size = at.len();
    if size > PAGE_FILE_CAP && !streamed(mime) {
        return Err(too_large(size));
    }
    Ok(PageFileInfo {
        mime: mime.to_string(),
        size,
    })
}

/// What a file the page names is, when it may be loaded anyhow, or why
/// not.
pub fn check_anyhow(
    page: &Path,
    root: Option<&Path>,
    file: &str,
    home: Option<&Path>,
) -> Result<PageFileInfo, String> {
    let names = named(&page_html(page)?);
    anyhow_info(page, root, file, home, &names)
}

/// A file the page names, read when it may be loaded anyhow, whole or a
/// range of it as [`read`] reads one.
pub fn read_anyhow(
    page: &Path,
    root: Option<&Path>,
    file: &str,
    home: Option<&Path>,
    range: Option<(u64, Option<u64>)>,
) -> Result<PageFile, String> {
    let names = named(&page_html(page)?);
    let place = place_anyhow(page, root, file, home, &names)?;
    let (handle, target) = opened(&place.joined, true, |joined| checked_anyhow(&place, joined))?;
    let mime = anyhow_type(&target).unwrap_or("application/octet-stream");
    read_handle(handle, mime, range)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// A page in `site/` with a picture beside it, one in a folder under
    /// it, and a secret above it.
    fn site() -> (Scratch, PathBuf) {
        let dir = Scratch::new("page-files");
        let site = dir.join("site");
        std::fs::create_dir_all(site.join("shots")).unwrap();
        std::fs::write(site.join("page.html"), "<img src=a.png>").unwrap();
        std::fs::write(site.join("a.png"), [137, 80, 78, 71]).unwrap();
        std::fs::write(site.join("shots/b c.jpg"), [255, 216, 255]).unwrap();
        std::fs::write(dir.join("secret.png"), [1, 2, 3]).unwrap();
        let page = site.join("page.html");
        (dir, page)
    }

    #[test]
    fn serves_a_file_beside_the_page_and_in_a_folder_under_it() {
        let (_dir, page) = site();
        let a = read(&page, "a.png", None, None).unwrap();
        assert_eq!(a.mime, "image/png");
        assert_eq!(a.bytes, [137, 80, 78, 71]);
        assert_eq!((a.total, a.start), (4, 0));
        let b = check(&page, "shots/b c.jpg", None).unwrap();
        assert_eq!(
            b,
            PageFileInfo {
                mime: "image/jpeg".into(),
                size: 3
            }
        );
    }

    #[test]
    fn refuses_a_path_that_climbs_out_or_names_another_place() {
        let (dir, page) = site();
        for file in [
            "../secret.png",
            "shots/../../secret.png",
            "..",
            "./a.png",
            "shots//b c.jpg",
        ] {
            let why = check(&page, file, None).unwrap_err();
            assert!(why.contains("outside"), "{file}: {why}");
        }
        let absolute = dir.join("secret.png").to_string_lossy().to_string();
        assert!(check(&page, &absolute, None).is_err(), "{absolute}");
        assert!(check(&page, "/etc/hosts", None)
            .unwrap_err()
            .contains("not a path inside"));
        for file in [
            "file:///etc/hosts",
            "https://example.com/a.png",
            "C:/Windows/win.ini",
            "..\\secret.png",
            "a.png:stream",
            "a.png\0",
        ] {
            let why = check(&page, file, None).unwrap_err();
            assert!(why.contains("not a plain relative path"), "{file}: {why}");
        }
        assert!(check(&page, "", None).is_err());
        assert!(check(&page, "~/secret.png", None)
            .unwrap_err()
            .contains("not there"));
    }

    #[test]
    fn refuses_hidden_files_and_folders() {
        let (_dir, page) = site();
        let site = page.parent().unwrap();
        std::fs::create_dir_all(site.join(".git")).unwrap();
        std::fs::write(site.join(".git/logo.png"), [1]).unwrap();
        std::fs::write(site.join(".env.png"), [1]).unwrap();
        for file in [".git/logo.png", ".env.png", "shots/.hidden.png"] {
            let why = check(&page, file, None).unwrap_err();
            assert!(why.contains("hidden"), "{file}: {why}");
        }
    }

    #[test]
    fn refuses_what_is_not_a_kind_a_page_loads_or_is_not_there() {
        let (_dir, page) = site();
        let site = page.parent().unwrap();
        std::fs::write(site.join("id_rsa"), "key").unwrap();
        std::fs::write(site.join("notes.txt"), "text").unwrap();
        std::fs::create_dir_all(site.join("dir.png")).unwrap();
        assert!(check(&page, "id_rsa", None)
            .unwrap_err()
            .contains("not a kind"));
        assert!(check(&page, "notes.txt", None)
            .unwrap_err()
            .contains("not a kind"));
        assert!(check(&page, "page.html", None)
            .unwrap_err()
            .contains("not a kind"));
        assert!(check(&page, "dir.png", None)
            .unwrap_err()
            .contains("not a file"));
        assert!(check(&page, "gone.png", None)
            .unwrap_err()
            .contains("not there"));
        assert_eq!(page_file_type(Path::new("x.WOFF2")), Some("font/woff2"));
        assert_eq!(page_file_type(Path::new("x.css")), Some("text/css"));
        assert_eq!(page_file_type(Path::new("x.mp4")), Some("video/mp4"));
        assert_eq!(page_file_type(Path::new("x.js")), None);
        assert_eq!(page_file_type(Path::new("x.json")), None);
    }

    #[cfg(unix)]
    #[test]
    fn follows_a_symlink_only_while_it_stays_in_the_folder() {
        let (dir, page) = site();
        let site = page.parent().unwrap();
        std::os::unix::fs::symlink(dir.join("secret.png"), site.join("out.png")).unwrap();
        std::os::unix::fs::symlink(dir.path(), site.join("up")).unwrap();
        std::os::unix::fs::symlink(site.join("a.png"), site.join("same.png")).unwrap();
        std::fs::create_dir_all(site.join(".cache")).unwrap();
        std::fs::write(site.join(".cache/k.png"), [9]).unwrap();
        std::os::unix::fs::symlink(site.join(".cache/k.png"), site.join("k.png")).unwrap();
        std::os::unix::fs::symlink(site.join("missing.png"), site.join("dangling.png")).unwrap();
        assert!(check(&page, "out.png", None)
            .unwrap_err()
            .contains("outside"));
        assert!(check(&page, "up/secret.png", None)
            .unwrap_err()
            .contains("outside"));
        assert!(check(&page, "k.png", None).unwrap_err().contains("hidden"));
        assert!(check(&page, "dangling.png", None)
            .unwrap_err()
            .contains("not there"));
        assert_eq!(
            read(&page, "same.png", None, None).unwrap().bytes,
            [137, 80, 78, 71]
        );
    }

    #[test]
    fn loads_nothing_for_a_page_in_the_home_directory_or_above_it() {
        let (dir, page) = site();
        let site = page.parent().unwrap();
        let home = site.join("user");
        std::fs::create_dir_all(&home).unwrap();
        assert!(check(&page, "a.png", Some(&home))
            .unwrap_err()
            .contains("home directory"));
        assert!(check(&page, "a.png", Some(site))
            .unwrap_err()
            .contains("home directory"));
        assert!(check(&page, "a.png", Some(&dir.join("elsewhere"))).is_ok());
        let in_home = home.join("report.html");
        std::fs::write(home.join("shot.png"), [1]).unwrap();
        std::fs::create_dir_all(home.join("out")).unwrap();
        assert!(check(&home.join("out/page.html"), "../shot.png", Some(&home)).is_err());
        assert!(check(&in_home, "shot.png", Some(&home))
            .unwrap_err()
            .contains("home directory"));
    }

    #[test]
    fn reads_a_range_at_a_time_and_caps_a_whole_read() {
        let (_dir, page) = site();
        let site = page.parent().unwrap();
        let film: Vec<u8> = (0..=255)
            .cycle()
            .take(3 * PAGE_FILE_CHUNK as usize)
            .collect();
        std::fs::write(site.join("film.mp4"), &film).unwrap();
        let part = read(&page, "film.mp4", None, Some((10, Some(19)))).unwrap();
        assert_eq!(
            (part.start, part.total, part.bytes.len()),
            (10, film.len() as u64, 10)
        );
        assert_eq!(part.bytes, film[10..20]);
        let open = read(&page, "film.mp4", None, Some((5, None))).unwrap();
        assert_eq!(open.bytes.len() as u64, PAGE_FILE_CHUNK);
        let tail = read(&page, "film.mp4", None, Some((film.len() as u64 - 3, None))).unwrap();
        assert_eq!(tail.bytes, film[film.len() - 3..]);
        assert!(read(&page, "film.mp4", None, Some((film.len() as u64, None))).is_err());

        let big = std::fs::File::create(site.join("big.png")).unwrap();
        big.set_len(PAGE_FILE_CAP + 1).unwrap();
        assert!(check(&page, "big.png", None)
            .unwrap_err()
            .contains("more than the 8 MB"));
        assert!(read(&page, "big.png", None, None)
            .unwrap_err()
            .contains("more than"));
        let reel = std::fs::File::create(site.join("reel.webm")).unwrap();
        reel.set_len(PAGE_FILE_CAP + 1).unwrap();
        assert!(check(&page, "reel.webm", None).is_ok());
    }

    /// A repository with a page in `site/` that names a stylesheet and a
    /// script above it, a script beside it, and the ways out of the rule;
    /// a stylesheet above the repository.
    fn project_site() -> (Scratch, PathBuf, PathBuf) {
        let dir = Scratch::new("page-anyhow");
        let repo = dir.join("repo");
        for folder in [
            "repo/.git",
            "repo/styles",
            "repo/.secret",
            "repo/lib",
            "repo/site",
        ] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        std::fs::write(repo.join("styles/x.css"), "h1{color:teal}").unwrap();
        std::fs::write(repo.join("styles/.hidden.css"), "h1{}").unwrap();
        std::fs::write(repo.join("styles/unnamed.css"), "h1{}").unwrap();
        std::fs::write(repo.join("styles/notes.txt"), "notes").unwrap();
        std::fs::write(repo.join(".secret/k.css"), "h1{}").unwrap();
        std::fs::write(repo.join("lib/app.js"), "run()").unwrap();
        std::fs::write(repo.join("site/x.js"), "draw()").unwrap();
        std::fs::write(dir.join("outside.css"), "h1{}").unwrap();
        let page = repo.join("site/page.html");
        std::fs::write(
            &page,
            r#"<!doctype html><link rel=stylesheet href="../styles/x.css">
<link rel="stylesheet" href="../styles/.hidden.css"><link rel="stylesheet" href="../.secret/k.css">
<link rel="stylesheet" href="../../outside.css"><link rel="stylesheet" href="../styles/notes.txt">
<link rel="stylesheet" href="../link-out.css"><link rel="stylesheet" href="../styles/k.css">
<script src="./x.js"></script><script src="x-out.js"></script><script src="../lib/app.js?v=1"></script>
<script src="https://cdn.example.com/a.js"></script><img src="a.png">"#,
        )
        .unwrap();
        (dir, repo, page)
    }

    fn refused(anyhow: &Anyhow, file: &str) -> Option<String> {
        anyhow
            .files
            .iter()
            .find(|one| one.file == file)
            .unwrap_or_else(|| panic!("{file} is not listed in {anyhow:?}"))
            .refused
            .clone()
    }

    #[test]
    fn loads_anyhow_what_the_page_names_above_its_folder_and_its_scripts() {
        let (_dir, repo, page) = project_site();
        let found = anyhow(&page, None, None).unwrap();
        assert_eq!(found.folder, ["site"]);
        assert_eq!(refused(&found, "../styles/x.css"), None);
        assert_eq!(refused(&found, "x.js"), None);
        // What loads narrowly, or is on the network, is not listed.
        assert!(found.files.iter().all(|one| one.file != "a.png"));
        assert!(found.files.iter().all(|one| !one.file.contains("cdn")));

        let css = read_anyhow(&page, None, "../styles/x.css", None, None).unwrap();
        assert_eq!(
            (css.mime.as_str(), css.bytes.as_slice()),
            ("text/css", &b"h1{color:teal}"[..])
        );
        let js = read_anyhow(&page, None, "x.js", None, None).unwrap();
        assert_eq!(
            (js.mime.as_str(), js.bytes.as_slice()),
            ("text/javascript", &b"draw()"[..])
        );
        assert_eq!(
            check_anyhow(&page, Some(&repo), "x.js", None).unwrap(),
            PageFileInfo {
                mime: "text/javascript".into(),
                size: 6
            }
        );
    }

    #[test]
    fn refuses_anyhow_a_script_above_the_page_s_folder() {
        let (_dir, repo, page) = project_site();
        let found = anyhow(&page, Some(&repo), None).unwrap();
        assert!(refused(&found, "../lib/app.js")
            .unwrap()
            .contains("script above the page's folder"));
        assert!(read_anyhow(&page, Some(&repo), "../lib/app.js", None, None)
            .unwrap_err()
            .contains("script above"));
        // Nor one a name of another kind leads to by a symlink.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(repo.join("lib/app.js"), repo.join("styles/k.css")).unwrap();
            assert!(check_anyhow(&page, Some(&repo), "../styles/k.css", None)
                .unwrap_err()
                .contains("script above"));
        }
    }

    #[test]
    fn loads_anyhow_only_the_scripts_beside_a_page_at_its_project_s_top() {
        let (_dir, repo, page) = project_site();
        // A page in a folder under the project's top keeps its folder and
        // the folders under it.
        std::fs::create_dir_all(repo.join("site/sub")).unwrap();
        std::fs::write(repo.join("site/sub/y.js"), "y()").unwrap();
        std::fs::write(&page, r#"<script src="sub/y.js"></script>"#).unwrap();
        assert!(check_anyhow(&page, None, "sub/y.js", None).is_ok());

        let top = repo.join("report.html");
        std::fs::write(repo.join("run.js"), "run()").unwrap();
        std::fs::write(
            &top,
            r#"<script src="run.js"></script><script src="lib/app.js"></script><script src="site/sub/y.js"></script>"#,
        )
        .unwrap();
        let found = anyhow(&top, None, None).unwrap();
        assert_eq!(refused(&found, "run.js"), None);
        for file in ["lib/app.js", "site/sub/y.js"] {
            assert!(
                refused(&found, file)
                    .unwrap()
                    .contains("only the scripts beside it"),
                "{file}"
            );
        }
        assert!(read_anyhow(&top, None, "lib/app.js", None, None).is_err());
        // Nor one beside it that leads into a folder under it.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(repo.join("lib/app.js"), repo.join("app.js")).unwrap();
            std::fs::write(&top, r#"<script src="app.js"></script>"#).unwrap();
            assert!(check_anyhow(&top, None, "app.js", None)
                .unwrap_err()
                .contains("only the scripts beside it"));
        }
        // A page in no project is held the same way.
        let (_alone, page) = site();
        let alone = page.parent().unwrap();
        std::fs::create_dir_all(alone.join("sub")).unwrap();
        std::fs::write(alone.join("sub/y.js"), "y()").unwrap();
        std::fs::write(alone.join("x.js"), "x()").unwrap();
        std::fs::write(
            &page,
            r#"<script src="sub/y.js"></script><script src="x.js"></script>"#,
        )
        .unwrap();
        assert!(check_anyhow(&page, None, "x.js", None).is_ok());
        assert!(check_anyhow(&page, None, "sub/y.js", None)
            .unwrap_err()
            .contains("only the scripts beside it"));
    }

    #[test]
    fn loads_nothing_more_without_the_click() {
        let (_dir, _repo, page) = project_site();
        assert!(check(&page, "../styles/x.css", None)
            .unwrap_err()
            .contains("outside"));
        assert!(read(&page, "x.js", None, None)
            .unwrap_err()
            .contains("not a kind"));
        assert!(read(&page, "../lib/app.js", None, None).is_err());
    }

    #[test]
    fn refuses_anyhow_a_hidden_name_in_the_path_or_where_it_resolves() {
        #[cfg_attr(not(unix), allow(unused_variables))]
        let (_dir, repo, page) = project_site();
        let found = anyhow(&page, None, None).unwrap();
        for file in ["../styles/.hidden.css", "../.secret/k.css"] {
            assert!(refused(&found, file).unwrap().contains("hidden"), "{file}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(repo.join(".secret/k.css"), repo.join("styles/k.css"))
                .unwrap();
            assert!(check_anyhow(&page, None, "../styles/k.css", None)
                .unwrap_err()
                .contains("hidden"));
        }
    }

    #[test]
    fn loads_anyhow_beside_a_page_in_a_hidden_folder_but_enters_none() {
        let (_dir, repo, _page) = project_site();
        let v2 = repo.join(".claude/mockups/v2");
        std::fs::create_dir_all(&v2).unwrap();
        std::fs::create_dir_all(repo.join(".claude/mockups/.cache")).unwrap();
        std::fs::write(repo.join(".claude/mockups/shared.css"), "h1{}").unwrap();
        std::fs::write(repo.join(".claude/mockups/.cache/k.css"), "h1{}").unwrap();
        let page = v2.join("x.html");
        std::fs::write(
            &page,
            r#"<link rel=stylesheet href="../shared.css"><link rel=stylesheet href="../../../styles/x.css">
<link rel=stylesheet href="../.cache/k.css"><link rel=stylesheet href="../../../.claude/mockups/shared.css">"#,
        )
        .unwrap();
        let found = anyhow(&page, None, None).unwrap();
        assert_eq!(found.folder, [".claude", "mockups", "v2"]);
        assert_eq!(refused(&found, "../shared.css"), None);
        assert_eq!(refused(&found, "../../../styles/x.css"), None);
        for file in ["../.cache/k.css", "../../../.claude/mockups/shared.css"] {
            assert!(refused(&found, file).unwrap().contains("hidden"), "{file}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                repo.join(".claude/mockups/.cache/k.css"),
                repo.join(".claude/mockups/k.css"),
            )
            .unwrap();
            std::fs::write(&page, r#"<link rel=stylesheet href="../k.css">"#).unwrap();
            assert!(check_anyhow(&page, None, "../k.css", None)
                .unwrap_err()
                .contains("hidden"));
        }
    }

    #[test]
    fn refuses_anyhow_what_resolves_outside_the_project() {
        let (_dir, _repo, page) = project_site();
        let found = anyhow(&page, None, None).unwrap();
        assert!(refused(&found, "../../outside.css")
            .unwrap()
            .contains("outside the project"));
        // A missing file outside it reads the same as one that is there.
        std::fs::write(
            &page,
            r#"<img src="../styles/x.css"><img src="../../outside.png"><img src="../../missing.png">"#,
        )
        .unwrap();
        std::fs::write(page.parent().unwrap().join("../../outside.png"), "png").unwrap();
        let found = anyhow(&page, None, None).unwrap();
        assert_eq!(
            refused(&found, "../../outside.png"),
            refused(&found, "../../missing.png")
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_anyhow_a_symlink_that_leads_out() {
        let (dir, repo, page) = project_site();
        std::os::unix::fs::symlink(dir.join("outside.css"), repo.join("link-out.css")).unwrap();
        std::os::unix::fs::symlink(repo.join("lib/app.js"), repo.join("site/x-out.js")).unwrap();
        let found = anyhow(&page, None, None).unwrap();
        assert!(refused(&found, "../link-out.css")
            .unwrap()
            .contains("outside the project"));
        // A script beside the page stays in the page's folder.
        assert!(refused(&found, "x-out.js")
            .unwrap()
            .contains("outside the page's folder"));
    }

    #[test]
    fn refuses_anyhow_above_a_folder_in_no_project_or_one_that_is_the_home_directory() {
        let (dir, repo, page) = project_site();
        // The repository is the home directory, or below a home with a
        // repository of its own: nothing above the page's folder loads,
        // while the script beside the page still does.
        for home in [repo.clone(), dir.to_path_buf()] {
            if home == dir.to_path_buf() {
                std::fs::remove_dir(repo.join(".git")).unwrap();
                std::fs::create_dir_all(dir.join(".git")).unwrap();
            }
            let found = anyhow(&page, None, Some(&home)).unwrap();
            assert_eq!(found.folder, Vec::<String>::new());
            assert!(refused(&found, "../styles/x.css")
                .unwrap()
                .contains("no project"));
            assert_eq!(refused(&found, "x.js"), None);
        }
        // The Chord project nearer the page than the home's repository is
        // the bound.
        let found = anyhow(&page, Some(&repo), Some(&dir)).unwrap();
        assert_eq!(found.folder, ["site"]);
        assert_eq!(refused(&found, "../styles/x.css"), None);
        // One that does not hold the page is none.
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        assert!(
            check_anyhow(&page, Some(&other), "../styles/x.css", Some(&dir))
                .unwrap_err()
                .contains("no project")
        );
        std::fs::remove_dir(dir.join(".git")).unwrap();
        assert!(check_anyhow(&page, None, "../styles/x.css", None)
            .unwrap_err()
            .contains("no project"));
        assert!(project(Path::new("/"), Some(Path::new("/")), None).is_none());
    }

    #[test]
    fn takes_a_mounted_file_system_s_top_as_a_root() {
        let dir = Scratch::new("page-mount");
        assert!(file_system_root(Path::new("/")));
        assert!(!file_system_root(dir.path()));
        #[cfg(unix)]
        {
            // `/dev` is a file system of its own on every Unix this runs on.
            assert!(file_system_root(Path::new("/dev")));
            assert!(project(Path::new("/dev"), Some(Path::new("/dev")), None).is_none());
        }
    }

    #[test]
    fn refuses_anyhow_what_is_not_a_kind_a_page_loads() {
        let (_dir, _repo, page) = project_site();
        let found = anyhow(&page, None, None).unwrap();
        assert!(refused(&found, "../styles/notes.txt")
            .unwrap()
            .contains("not a kind"));
        assert_eq!(script_type(Path::new("x.MJS")), Some("text/javascript"));
        assert_eq!(script_type(Path::new("x.json")), None);
    }

    #[test]
    fn refuses_anyhow_a_file_the_page_does_not_name_or_that_needs_no_click() {
        let (_dir, _repo, page) = project_site();
        for file in [
            "../styles/unnamed.css",
            "../lib/../styles/unnamed.css",
            "y.js",
        ] {
            assert!(
                read_anyhow(&page, None, file, None, None)
                    .unwrap_err()
                    .contains("not named"),
                "{file}"
            );
        }
        // The page's names are taken as written, `.` and `..` included.
        assert!(read_anyhow(&page, None, "sub/../../styles/x.css", None, None).is_ok());
        assert!(read_anyhow(&page, None, "a.png", None, None)
            .unwrap_err()
            .contains("without Load anyhow"));
        for file in ["/etc/hosts", "..\\x.js", "C:/x.js", ".."] {
            assert!(
                read_anyhow(&page, None, file, None, None).is_err(),
                "{file}"
            );
        }
    }

    #[test]
    fn takes_as_named_only_where_a_page_loads_a_file() {
        let html = r#"<!doctype html>
<!-- <script src="../in-comment.js"></script> url(../comment.css) -->
<link rel=stylesheet href='../a.css'><script src=b.js></script>
<img src="../c.png" srcset="../d.png 1x, ../e.png 2x" alt="x > y">
<source srcset="../f.webp"><video src="../g.mp4" poster="../h.png"></video><audio src="../i.mp3">
<a href="../link.css">a</a><object data="../object.png"></object><iframe src="../frame.png"></iframe>
<div style="background: url('../j.png')">text url(../text.png)</div>
<style>@import "../k.css"; h1 { background: url(../l.png) }</style>
<script>var s = '<link href="../in-script.css">'; css = "url(../in-script.png)";</script>
<script>var t = "</scripts><img src='../after-scripts.png'>";</script >
<textarea><img src="../in-textarea.png"></textarea>
<img src="m.png&amp;n.png"><link href="&#46;&#x2E;&sol;o&period;css"><img src="&bogus;p.png">"#;
        assert_eq!(
            named(html),
            [
                "../a.css",
                "b.js",
                "../c.png",
                "../d.png",
                "../e.png",
                "../f.webp",
                "../g.mp4",
                "../h.png",
                "../i.mp3",
                "../j.png",
                "../l.png",
                "../k.css",
                "m.png&n.png",
                "../o.css",
                "&bogus;p.png",
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_anyhow_a_file_with_a_hard_link() {
        let (dir, repo, page) = project_site();
        std::fs::write(dir.join("outside.png"), [1]).unwrap();
        std::fs::hard_link(dir.join("outside.png"), repo.join("styles/linked.png")).unwrap();
        std::fs::write(
            &page,
            r#"<img src="../styles/linked.png"><img src="../styles/x.css">"#,
        )
        .unwrap();
        assert!(read_anyhow(&page, None, "../styles/linked.png", None, None)
            .unwrap_err()
            .contains("hard link"));
        // Nor is it offered on the list as one the click could load.
        let found = anyhow(&page, None, None).unwrap();
        assert!(refused(&found, "../styles/linked.png")
            .unwrap()
            .contains("hard link"));
        assert!(read_anyhow(&page, None, "../styles/x.css", None, None).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_file_that_is_not_the_one_checked() {
        let (dir, _repo, page) = project_site();
        let site = page.parent().unwrap();
        std::fs::create_dir_all(site.join("shots")).unwrap();
        std::fs::write(site.join("shots/a.png"), [1]).unwrap();
        std::fs::write(dir.join("secret.png"), [2]).unwrap();
        let joined = site.join("shots/a.png");
        assert!(opened(&joined, false, |at| Ok(std::fs::canonicalize(at).unwrap())).is_ok());
        // The folder is swapped for a symlink out of it after the first
        // check, so the open follows it, and back before the second: that
        // check finds the file in the folder, which is not the one open.
        let checks = std::cell::Cell::new(0);
        let swapped = opened(&joined, false, |joined| {
            checks.set(checks.get() + 1);
            if checks.get() == 1 {
                let target = std::fs::canonicalize(joined).map_err(|e| e.to_string())?;
                std::fs::rename(site.join("shots"), site.join("shots-was")).unwrap();
                std::os::unix::fs::symlink(dir.path(), site.join("shots")).unwrap();
                std::fs::rename(dir.join("secret.png"), dir.join("a.png")).unwrap();
                return Ok(target);
            }
            std::fs::remove_file(site.join("shots")).unwrap();
            std::fs::rename(site.join("shots-was"), site.join("shots")).unwrap();
            std::fs::canonicalize(joined).map_err(|e| e.to_string())
        });
        assert!(swapped.unwrap_err().contains("changed"));
        // A FIFO is refused without waiting for a writer.
        let fifo = site.join("pipe.png");
        assert!(std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success());
        assert!(opened(&fifo, false, |at| Ok(at.to_path_buf()))
            .unwrap_err()
            .contains("not a file"));
        assert_eq!(read(&page, "shots/a.png", None, None).unwrap().bytes, [1]);
    }

    #[test]
    fn holds_a_file_loaded_anyhow_to_the_size_cap() {
        let (_dir, repo, page) = project_site();
        let big = std::fs::File::create(repo.join("site/x.js")).unwrap();
        big.set_len(PAGE_FILE_CAP + 1).unwrap();
        assert!(check_anyhow(&page, None, "x.js", None)
            .unwrap_err()
            .contains("more than"));
        assert!(read_anyhow(&page, None, "x.js", None, None)
            .unwrap_err()
            .contains("more than"));
    }
}
