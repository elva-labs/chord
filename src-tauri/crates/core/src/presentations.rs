//! The MCP server and the relay host can be different processes. The session
//! token names a private journal shared by both, independent of the window.
use crate::{caller, carry, media_copies, page_files, session_store, show, Core};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const KEEP: usize = 128;
const UNAVAILABLE: &str = "This conversation is unavailable.";
const RETRY: &str = "This file changed while being read. Open it again.";
const LARGE: &str = "This file is too large for the phone.";
const INVALID: &str = "This file is not available to the phone.";

#[derive(Serialize, Deserialize)]
struct Call {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser: Option<Page>,
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    call: Option<String>,
    at: SystemTime,
    caption: Option<String>,
    files: Vec<Presented>,
}

#[derive(Serialize, Deserialize)]
struct Presented {
    path: PathBuf,
    size: u64,
    digest: Option<String>,
    // Older readers require an array here. No resource contents or hashes
    // are needed to measure the current page.
    #[serde(skip_deserializing)]
    assets: [(); 0],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    resources: Vec<String>,
    copy: Option<(PathBuf, SystemTime)>,
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

fn journal(home: &Path, token: &str) -> PathBuf {
    crate::home::dir(home)
        .join("presentations")
        .join(digest(token.as_bytes()))
}

fn remove_journal(path: &Path) {
    let _ = fs::remove_dir_all(path.with_extension("pages"));
    for file in [
        path.to_owned(),
        path.with_extension("tmp"),
        path.with_extension("lock"),
    ] {
        let _ = fs::remove_file(file);
    }
}

pub(crate) fn forget(home: &Path, tokens: &[String]) {
    for token in tokens {
        remove_journal(&journal(home, token));
    }
}

// A window may omit sessions that are still kept on disk.
pub(crate) fn sweep(core: &Core, rows: &[crate::sessions_held::HeldRow]) {
    let Some(home) = core.home() else { return };
    let Ok(entries) = fs::read_dir(crate::home::dir(home).join("presentations")) else {
        return;
    };
    let Ok(store) = core.session_store_get() else {
        return;
    };
    if store.unreadable {
        return;
    }
    let kept: HashSet<_> = rows
        .iter()
        .map(|r| &r.token)
        .chain(store.data.tokens.values().map(|t| &t.token))
        .map(|t| journal(home, t))
        .collect();
    for entry in entries.flatten() {
        let path = entry.path();
        let base = match path.extension().and_then(|s| s.to_str()) {
            Some("tmp" | "lock") => path.with_extension(""),
            None => path.clone(),
            _ => continue,
        };
        if kept.contains(&base)
            || !base.file_name().and_then(|s| s.to_str()).is_some_and(|s| {
                s.len() == 43
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
        {
            continue;
        }
        let newest = [
            &base,
            &base.with_extension("tmp"),
            &base.with_extension("lock"),
        ]
        .into_iter()
        .filter_map(|p| fs::symlink_metadata(p).ok()?.modified().ok())
        .max();
        if newest
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > crate::usage::KEPT)
        {
            remove_journal(&base);
        }
    }
}

fn load(path: &Path) -> Result<Vec<Call>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err(UNAVAILABLE.into()),
    }
}

fn save(path: &Path, calls: &[Call]) -> Result<(), String> {
    let text = serde_json::to_string(calls).map_err(|_| UNAVAILABLE)?;
    session_store::write_atomic_resolved(path, &text).map_err(|_| UNAVAILABLE.into())
}

fn kind(path: &Path) -> &'static str {
    match show::media_type(path) {
        Some("text/html") => "page",
        Some("text/markdown") => "document",
        Some("text/vnd.mermaid") => "diagram",
        Some(mime) if mime.starts_with("image/") => "image",
        _ => "unsupported",
    }
}

// Start at the volume root so even an ancestor of the page's folder
// cannot be exchanged for a link between resolution and open.
fn open(path: &Path) -> Result<File, String> {
    let root = path
        .ancestors()
        .last()
        .filter(|p| p.is_absolute())
        .ok_or(INVALID)?;
    let relative = path
        .strip_prefix(root)
        .map_err(|_| INVALID)?
        .to_str()
        .ok_or(INVALID)?;
    #[cfg(windows)]
    let relative = relative.replace(std::path::MAIN_SEPARATOR, "/");
    #[cfg(not(unix))]
    let opened = carry::open_regular_under(
        root,
        &carry::RelativePath::new(relative).map_err(|_| INVALID)?,
    );
    #[cfg(unix)]
    let opened = carry::open_native_under(root, relative);
    opened.map_err(|e| match e {
        carry::Error::NotFound(_) => show::GONE.into(),
        _ => INVALID.into(),
    })
}

fn bytes(file: &File, size: u64) -> Result<Vec<u8>, String> {
    if size > show::MEDIA_CAP {
        return Err(LARGE.into());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| RETRY)?;
    if bytes.len() as u64 != size {
        return Err(RETRY.into());
    }
    Ok(bytes)
}

#[cfg(test)]
pub(crate) fn present(home: &Path, request: &show::PresentRequest) -> Result<(), String> {
    present_from(home, request, None)
}

pub(crate) fn present_from(
    home: &Path,
    request: &show::PresentRequest,
    call: Option<&str>,
) -> Result<(), String> {
    show::append(home, &show::Request::Present(request.clone()))?;
    let _ = record(home, request, call);
    Ok(())
}

fn record(home: &Path, request: &show::PresentRequest, call: Option<&str>) -> Result<(), String> {
    let Some(token) = request.session.as_deref().filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let at = SystemTime::now();
    let files = request
        .files
        .iter()
        .map(|name| {
            let path = PathBuf::from(name);
            let size = fs::metadata(&path).map_or(0, |m| m.len());
            let digest = open(&path)
                .and_then(|f| bytes(&f, size))
                .ok()
                .map(|data| digest(&data));
            Presented {
                path,
                size,
                digest,
                assets: [],
                resources: vec![],
                copy: None,
            }
        })
        .collect();
    let call = Call {
        browser: None,
        id: uuid::Uuid::new_v4().to_string(),
        call: call
            .filter(|id| {
                !id.is_empty()
                    && id.len() <= 256
                    && !id.contains(['/', '\\'])
                    && !id.chars().any(char::is_control)
            })
            .map(str::to_owned),
        at,
        caption: request
            .caption
            .as_ref()
            .map(|s| s.chars().take(512).collect()),
        files,
    };
    insert(home, token, call)
}

#[derive(Serialize, Deserialize)]
struct Page {
    address: String,
    source: String,
}

impl Core {
    pub fn present_browser(
        &self,
        token: &str,
        title: &str,
        address: &str,
        picture: &[u8],
        source: &str,
    ) -> Result<(), String> {
        let home = self.home().ok_or(UNAVAILABLE)?;
        // The media reader opens each component without following links.
        // On macOS even the supplied home can start under /var.
        let root = dunce::canonicalize(home).map_err(|_| INVALID)?;
        let folder = journal(&root, token).with_extension("pages");

        let id = uuid::Uuid::new_v4().to_string();
        let path = folder.join(format!("{id}.png"));
        media_copies::write_own(&path, picture).map_err(|_| INVALID)?;
        let call = Call {
            browser: Some(Page {
                address: address.to_owned(),
                source: source.to_owned(),
            }),
            id,
            call: None,
            at: SystemTime::now(),
            caption: Some(title.chars().take(512).collect()),
            files: vec![Presented {
                path,
                size: picture.len() as u64,
                digest: Some(digest(picture)),
                assets: [],
                resources: vec![],
                copy: None,
            }],
        };
        insert(home, token, call)
    }
}

fn insert(home: &Path, token: &str, call: Call) -> Result<(), String> {
    let path = journal(home, token);
    let _lock = session_store::lock_resolved(&path).map_err(|_| UNAVAILABLE)?;
    let mut calls = load(&path)?;
    // A frequently revised file must not crowd other rows out of Media.
    calls.insert(0, call);
    let mut seen = HashSet::new();
    let mut index = 0;
    let mut expired = Vec::new();
    calls.retain(|call| {
        index += 1;
        let latest = seen.len() < KEEP && seen.insert(call.key());
        if index > KEEP
            && !latest
            && call.browser.is_some()
            && uuid::Uuid::parse_str(&call.id).is_ok()
        {
            expired.push(
                path.with_extension("pages")
                    .join(format!("{}.png", call.id)),
            );
        }
        index <= KEEP || latest
    });
    save(&path, &calls)?;
    for file in expired {
        let _ = fs::remove_file(file);
    }
    show::append(
        home,
        &show::Request::Presented {
            token: token.to_owned(),
            id: calls[0].id.clone(),
        },
    )
}

pub(crate) fn browser(core: &Core, token: &str, id: &str) -> Result<String, String> {
    load(&authorized(core, token)?)?
        .into_iter()
        .find(|row| row.id == id)
        .and_then(|row| row.browser)
        .map(|p| p.source)
        .ok_or_else(|| UNAVAILABLE.into())
}

fn authorized(core: &Core, token: &str) -> Result<PathBuf, String> {
    if !caller::phone() {
        return Err("Only a paired phone can read presentations.".into());
    }
    readable(core, token)
}

fn readable(core: &Core, token: &str) -> Result<PathBuf, String> {
    let held = core.sessions_held();
    if !core
        .phone_rows(&held)
        .iter()
        .any(|r| r.token == token && !r.terminal && r.conversation.is_some())
    {
        return Err(UNAVAILABLE.into());
    }
    Ok(journal(core.home().ok_or(UNAVAILABLE)?, token))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Follow {
    token: String,
    follow: bool,
}

pub(crate) fn follow(core: &Core, request: Follow) -> Result<Value, String> {
    if request.follow {
        authorized(core, &request.token)?;
    } else if !caller::phone() {
        return Err(UNAVAILABLE.into());
    }
    Ok(json!(request.follow))
}

/// The log names a row, never the description sent across the relay.
pub(crate) fn event(core: &Core, token: &str, id: &str) -> Option<Value> {
    let calls = load(&readable(core, token).ok()?).ok()?;
    Some(describe(calls.iter().find(|call| call.id == id)?, false))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct List {
    token: String,
    #[serde(default)]
    history: bool,
}

// A window keeps copies outside the checkout. Only a matching presentation
// can use a copy, and only while the original is gone.
pub(crate) fn kept(
    core: &Core,
    home: &Path,
    project: &Path,
    files: &[String],
    copies: &[Option<String>],
) {
    if copies.iter().all(Option::is_none) {
        return;
    }
    let folder = media_copies::folder(home);
    let Ok(root) = dunce::canonicalize(&folder) else {
        return;
    };
    let at = SystemTime::now();
    for row in core
        .sessions_held()
        .into_iter()
        .filter(|row| Path::new(&row.project) == project)
    {
        let path = journal(home, &row.token);
        if !path.is_file() {
            continue;
        }
        let Ok(_lock) = session_store::lock_resolved(&path) else {
            continue;
        };
        let Ok(mut calls) = load(&path) else { continue };
        let mut updated = false;
        for (original, copy) in files.iter().zip(copies) {
            let Some(slot) = copy
                .as_deref()
                .and_then(|path| Path::new(path).strip_prefix(&folder).ok())
            else {
                continue;
            };
            for file in calls.iter_mut().flat_map(|call| &mut call.files) {
                if file.path == Path::new(original)
                    && file.copy.as_ref().is_none_or(|(_, when)| *when <= at)
                {
                    file.copy = Some((root.join(slot), at));
                    updated = true;
                }
            }
        }
        if !updated {
            continue;
        }
        let _ = save(&path, &calls);
    }
}

impl Presented {
    fn location(&self, at: SystemTime) -> (&Path, SystemTime) {
        if let Some((copy, kept)) = &self.copy {
            if fs::symlink_metadata(&self.path).is_err_and(|e| show::is_gone(&e)) {
                return (copy, *kept);
            }
        }
        (&self.path, at)
    }
}

impl Call {
    fn key(&self) -> Vec<PathBuf> {
        if let Some(page) = &self.browser {
            return vec![PathBuf::from(format!("browser:{}", page.source))];
        }
        let mut paths: Vec<_> = self.files.iter().map(|f| f.path.clone()).collect();
        paths.sort_unstable();
        paths
    }
}

/// Only the most recent call in the uninterrupted part of this turn.
pub(crate) fn recent(
    home: &Path,
    token: &str,
    since: SystemTime,
    now: SystemTime,
) -> Option<(SystemTime, Value)> {
    let calls = load(&journal(home, token)).ok()?;
    let call = calls.first()?;
    if call.at < since || call.at > now {
        return None;
    }
    let first = kind(&call.files.first()?.path);
    let noun = if call.browser.is_some() {
        "page"
    } else if call.files.iter().all(|f| kind(&f.path) == first) {
        match first {
            "page" => "mockup",
            "image" => "image",
            "diagram" => "diagram",
            "document" => "document",
            _ => "file",
        }
    } else {
        "file"
    };
    let about = match call.files.len() {
        1 if noun == "image" => "an image".into(),
        1 => format!("a {noun}"),
        n => format!("{n} {noun}s"),
    };
    Some((
        call.at,
        json!({"id":call.id, "about":about, "row":describe(call, false)}),
    ))
}

fn describe(call: &Call, media: bool) -> Value {
    let mut files = Vec::new();
    for (index, file) in call.files.iter().enumerate() {
        if media {
            let (path, _) = file.location(call.at);
            if media_copies::gone(&[path.to_string_lossy().into_owned()])[0] {
                continue;
            }
        }
        files.push(json!({
            "index":index,
            "name":file.path.file_name().and_then(|n| n.to_str()),
            "size":file.size,
            "kind":kind(&file.path)
        }));
    }
    let mut description = json!({
        "id":call.id,
        "call":call.call,
        "at":call.at.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
        "caption":call.caption,
        "files":files
    });
    if let Some(page) = &call.browser {
        description["browser"] = json!(page.address);
    }
    description
}

pub(crate) fn list(core: &Core, request: List) -> Result<Value, String> {
    if request.history {
        return history(core, &request.token);
    }
    let calls = load(&authorized(core, &request.token)?)?;
    let mut seen = HashSet::new();
    let rows: Vec<_> = calls
        .iter()
        .filter(|call| seen.insert(call.key()))
        .take(KEEP)
        .map(|call| describe(call, true))
        .filter(|row| row["files"][0].is_object())
        .collect();
    Ok(json!(rows))
}

pub(crate) fn since(core: &Core, token: &str, after: &str) -> Result<Value, String> {
    let calls = load(&readable(core, token)?)?;
    let count = calls
        .iter()
        .take(KEEP)
        .take_while(|row| row.id != after)
        .count();
    Ok(Value::Array(
        calls[..count]
            .iter()
            .rev()
            .map(|row| describe(row, false))
            .collect(),
    ))
}

pub(crate) fn history(core: &Core, token: &str) -> Result<Value, String> {
    let calls = load(&authorized(core, token)?)?;
    Ok(Value::Array(
        calls
            .iter()
            .take(KEEP)
            .rev()
            .map(|call| describe(call, false))
            .collect(),
    ))
}

mod preview;

const PART: usize = 24 * 1024;
const LARGE_PART: usize = PART * 4;
pub(crate) const BUSY: &str = "Another presentation is still transferring.";
const EXPIRED: &str = "This transfer expired. Open the file again.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    token: String,
    id: String,
    index: usize,
    path: Option<String>,
    offset: usize,
    #[serde(rename = "knownDigest")]
    known_digest: Option<String>,
    snapshot: Option<String>,
    #[serde(default)]
    preview: bool,
    #[serde(default)]
    large: bool,
    #[serde(default)]
    utf8: bool,
}

#[derive(PartialEq, Eq)]
struct Source {
    connection: Option<caller::By>,
    device: Option<String>,
    token: String,
    id: String,
    index: usize,
    path: Option<String>,
}

struct Transfer {
    source: Source,
    data: Vec<u8>,
    changed: bool,
    next: usize,
    used: Instant,
}

#[derive(Default)]
struct Active {
    slots: Vec<Slot>,
    sweeping: bool,
}

struct Slot {
    owner: Option<caller::By>,
    device: Option<String>,
    key: uuid::Uuid,
    parked: Option<Transfer>,
}

#[derive(Default, Clone)]
pub(crate) struct Transfers(Arc<Mutex<Active>>);

struct Reservation<'a> {
    transfers: &'a Transfers,
    key: uuid::Uuid,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.transfers
            .0
            .lock()
            .unwrap()
            .slots
            .retain(|s| s.key != self.key || s.parked.is_some());
    }
}

const IDLE: Duration = Duration::from_secs(30);

impl Active {
    fn expire(&mut self) {
        self.slots
            .retain(|s| s.parked.as_ref().is_none_or(|t| t.used.elapsed() < IDLE));
    }
}

impl Transfers {
    pub(crate) fn disconnect(&self, owner: &caller::By) {
        self.0
            .lock()
            .unwrap()
            .slots
            .retain(|s| s.owner.as_ref() != Some(owner));
    }

    fn begin(
        &self,
        source: &Source,
        offset: usize,
    ) -> Result<(Reservation<'_>, Option<Transfer>), String> {
        let mut active = self.0.lock().unwrap();
        active.expire();
        let slots = &mut active.slots;
        let current = slots
            .iter()
            .position(|s| s.owner == source.connection && s.device == source.device);
        if offset != 0
            && !current
                .and_then(|i| slots[i].parked.as_ref())
                .is_some_and(|t| t.source == *source && t.next == offset)
        {
            return Err(EXPIRED.into());
        }
        let mut previous = None;
        if let Some(i) = current {
            if slots[i].parked.is_none() {
                return Err(BUSY.into());
            }
            previous = slots.swap_remove(i).parked.filter(|_| offset != 0);
        } else if slots.iter().filter(|s| s.device == source.device).count() >= 4 {
            let oldest = slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.device == source.device)
                .filter_map(|(i, s)| Some((s.parked.as_ref()?.used, i)))
                .min()
                .ok_or(BUSY)?;
            slots.swap_remove(oldest.1);
        }
        let key = uuid::Uuid::new_v4();
        slots.push(Slot {
            owner: source.connection.clone(),
            device: source.device.clone(),
            key,
            parked: None,
        });
        Ok((
            Reservation {
                transfers: self,
                key,
            },
            previous,
        ))
    }

    fn park(&self, key: uuid::Uuid, transfer: Transfer) {
        let mut active = self.0.lock().unwrap();
        let Some(slot) = active.slots.iter_mut().find(|s| s.key == key) else {
            return;
        };
        slot.parked = Some(transfer);
        if active.sweeping {
            return;
        }
        active.sweeping = true;
        let weak = Arc::downgrade(&self.0);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let Some(state) = weak.upgrade() else { return };
            let mut active = state.lock().unwrap();
            active.expire();
            if !active.slots.iter().any(|s| s.parked.is_some()) {
                active.sweeping = false;
                return;
            }
        });
    }
}

fn check(file: &File, path: &Path) -> Result<fs::Metadata, String> {
    let meta = file.metadata().map_err(|_| RETRY)?;
    if !meta.is_file() {
        return Err(INVALID.into());
    }
    let identity = |file| same_file::Handle::from_file(file).map_err(|_| RETRY);
    if identity(file.try_clone().map_err(|_| RETRY)?)? != identity(open(path)?)? {
        return Err(RETRY.into());
    }
    if meta.len() > show::MEDIA_CAP {
        return Err(LARGE.into());
    }
    Ok(meta)
}

fn resource(page: &Path, name: &str) -> Result<PathBuf, String> {
    if name.contains('%') || name.len() > 1024 {
        return Err(INVALID.into());
    }
    let mime = page_files::page_file_type(Path::new(name)).ok_or(INVALID)?;
    match kind(page) {
        "page" | "document" if mime.starts_with("image/") => {}
        "page" if mime.starts_with("font/") || mime == "text/css" || page_files::streamed(mime) => {
        }
        _ => return Err(INVALID.into()),
    }
    let target = page_files::resolve(page, name, crate::api::home_directory().as_deref()).map_err(
        |why| {
            if why == "is not there" {
                show::GONE
            } else {
                INVALID
            }
        },
    )?;
    // Open the spelling the phone supplied. Opening the resolved path
    // would silently follow a link to another file inside the folder.
    let requested = page.parent().ok_or(INVALID)?.join(name);
    let resolved = dunce::simplified(&target);
    if resolved != requested {
        // Only the filesystem can decide whether two spellings are aliases.
        // Both walks must reach the same file without following links.
        check(&open(&requested)?, resolved)?;
    }
    Ok(requested)
}

struct Checked {
    mime: &'static str,
    data: Option<Vec<u8>>,
    modified: bool,
    save_budget: bool,
}

// Count each live name once at its current size, including cache checks.
// The caller verifies the names again under the journal lock before saving.
fn reserve(page: &Path, names: &mut Vec<String>, name: &str, size: u64) -> Result<bool, String> {
    let player =
        |path: &str| page_files::page_file_type(Path::new(path)).is_some_and(page_files::streamed);
    let media = player(name);
    let limit = if media {
        32 * 1024 * 1024
    } else {
        media_copies::PAGE_BYTES
    };
    let mut count = 0;
    let mut total = size;
    let before = names.len();
    names.retain(|other| {
        if other == name || player(other) != media {
            return true;
        }
        let Ok(path) = resource(page, other) else {
            return false;
        };
        let Some(meta) = open(&path).ok().and_then(|f| f.metadata().ok()) else {
            return false;
        };
        count += 1;
        total = total.saturating_add(meta.len());
        true
    });
    let added = !names.iter().any(|other| other == name);
    if total > limit || count >= media_copies::PAGE_FILES {
        return Err("This page is too large for the phone.".into());
    }
    if added {
        names.push(name.to_owned());
    }
    Ok(added || names.len() != before)
}

impl Presented {
    // Every part checks the live paths. Only the first part fills a buffer.
    fn checked(
        &mut self,
        presented: SystemTime,
        path: Option<&str>,
        first: bool,
    ) -> Result<Checked, String> {
        let (page, at) = self.location(presented);
        if kind(page) == "unsupported"
            || page
                .file_name()
                .is_none_or(|n| n.to_string_lossy().starts_with('.'))
        {
            return Err(INVALID.into());
        }
        let primary = open(page)?;
        let (target, handle, mime) = match path {
            None => (
                page.to_path_buf(),
                primary,
                show::media_type(page).ok_or(INVALID)?,
            ),
            Some(name) => {
                check(&primary, page)?;
                let target = resource(page, name)?;
                let mime = page_files::page_file_type(&target).ok_or(INVALID)?;
                let handle = open(&target)?;
                if resource(page, name)? != target {
                    return Err(RETRY.into());
                }
                (target, handle, mime)
            }
        };
        let meta = check(&handle, &target)?;
        let mut save_budget = false;
        let data = if first {
            if let Some(name) = path {
                let page = page.to_path_buf();
                save_budget = reserve(&page, &mut self.resources, name, meta.len())?;
            } else if matches!(mime, "text/html" | "text/markdown") && !self.resources.is_empty() {
                self.resources.clear();
                save_budget = true;
            }
            #[cfg(test)]
            tests::AT_READ.with(|hook| {
                if let Some(check) = hook.take() {
                    check();
                }
            });
            let data = bytes(&handle, meta.len())?;
            let after = check(&handle, &target)?;
            if after.len() != meta.len() || after.modified().ok() != meta.modified().ok() {
                return Err(RETRY.into());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if (meta.ctime(), meta.ctime_nsec()) != (after.ctime(), after.ctime_nsec()) {
                    return Err(RETRY.into());
                }
            }
            Some(data)
        } else {
            None
        };
        Ok(Checked {
            mime,
            data,
            modified: meta.modified().is_ok_and(|time| time > at),
            save_budget,
        })
    }
}

// A 96 KiB range fits a 120 KiB frame before base64 encoding. Leave
// room for metadata and JSON escapes. A range can split a UTF-8 character.
fn put_part(answer: &mut Value, bytes: &[u8], utf8: bool) {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if utf8 {
        if let Ok(text) = std::str::from_utf8(bytes) {
            let escapes = bytes
                .iter()
                .filter(|&&b| b < 32 || matches!(b, b'"' | b'\\'))
                .count();
            // Each escape adds at most five bytes. Allow 20% expansion.
            if escapes * 5 <= bytes.len() / 5 {
                answer["utf8"] = Value::String(text.to_owned());
                return;
            }
        }
    }
    answer["data"] = Value::String(STANDARD.encode(bytes));
}

impl Transfers {
    pub(crate) fn read(&self, core: &Core, request: Request) -> Result<Value, String> {
        let Request {
            token,
            id,
            index,
            path,
            mut offset,
            known_digest,
            snapshot,
            preview,
            large,
            utf8,
        } = request;
        let part = if large { LARGE_PART } else { PART };
        let store = authorized(core, &token)?;
        if (preview && (large || offset != 0 || path.is_some() || known_digest.is_some()))
            || snapshot
                .as_ref()
                .is_some_and(|key| offset == 0 || known_digest.is_some() || key.len() != 36)
            || !offset.is_multiple_of(part)
            || offset as u64 >= show::MEDIA_CAP
            || known_digest.as_ref().is_some_and(|d| d.len() > 64)
        {
            return Err(INVALID.into());
        }
        let source = Source {
            connection: caller::current(),
            device: caller::device(),
            token,
            id,
            index,
            path,
        };
        // A resume opens a fresh snapshot and charges the same
        // allowance as a new read, even when the previous slot is gone.
        let opening = if known_digest.is_some() { 0 } else { offset };
        // Journal writes use atomic replacement. No lock spans a media read.
        let mut calls = load(&store)?;
        let call = calls
            .iter_mut()
            .find(|c| c.id == source.id)
            .ok_or(INVALID)?;
        let file = call.files.get_mut(index).ok_or(INVALID)?;
        let reservation = if snapshot.is_none() {
            Some(self.begin(&source, opening)?)
        } else {
            None
        };
        let mut before = file.resources.clone();
        let Checked {
            mime,
            data,
            modified,
            save_budget,
        } = file.checked(call.at, source.path.as_deref(), opening == 0)?;
        let utf8 = large && utf8 && mime == "text/html";
        let mut answer = json!({"mime":mime,"start":offset});
        use base64::{engine::general_purpose::STANDARD, Engine};
        if let Some(key) = snapshot {
            let id = uuid::Uuid::parse_str(&key).map_err(|_| INVALID)?;
            // Copy only the requested range. A replacement can release the
            // whole snapshot as soon as the lock is dropped.
            let (bytes, total, changed) = {
                let mut active = self.0.lock().unwrap();
                active.expire();
                let transfer = active
                    .slots
                    .iter_mut()
                    .find(|slot| slot.key == id)
                    .and_then(|slot| slot.parked.as_mut())
                    .filter(|t| t.source == source && offset < t.data.len())
                    .ok_or(EXPIRED)?;
                transfer.used = Instant::now();
                let total = transfer.data.len();
                (
                    transfer.data[offset..(offset + part).min(total)].to_vec(),
                    total,
                    transfer.changed,
                )
            };
            answer["snapshot"] = json!(key);
            answer["total"] = json!(total);
            answer["changed"] = json!(changed);
            if large {
                answer["large"] = json!(true);
            }
            put_part(&mut answer, &bytes, utf8);
            return Ok(answer);
        }
        let (reservation, previous) = reservation.ok_or(EXPIRED)?;
        let mut transfer = if let Some(data) = data {
            let content = digest(&data);
            let changed = match (&source.path, &file.digest) {
                (None, Some(original)) => *original != content,
                (None, None) => file.size != data.len() as u64 || modified,
                (Some(_), _) => modified,
            };
            if preview {
                let (mime, bytes) = preview::make(mime, data)?;
                return Ok(
                    json!({"mime":mime,"start":0,"total":bytes.len(),"changed":changed,
                    "digest":digest(&bytes),"data":STANDARD.encode(bytes)}),
                );
            }
            if save_budget {
                // Another connection can add a resource during the read.
                // Recount outside the lock, bounding work under contention.
                let mut retries = 4;
                loop {
                    let lock = session_store::lock_resolved(&store).map_err(|_| UNAVAILABLE)?;
                    let mut latest = load(&store)?;
                    let current = latest
                        .iter_mut()
                        .find(|c| c.id == source.id)
                        .and_then(|c| c.files.get_mut(index))
                        .ok_or(INVALID)?;
                    if current.copy != file.copy {
                        return Err(RETRY.into());
                    }
                    if current.resources == before || source.path.is_none() {
                        current.resources = std::mem::take(&mut file.resources);
                        save(&store, &latest)?;
                        break;
                    }
                    drop(lock);
                    if retries == 0 {
                        return Err(RETRY.into());
                    }
                    retries -= 1;
                    before = std::mem::take(&mut current.resources);
                    file.resources.clone_from(&before);
                    let page = file.location(call.at).0.to_owned();
                    let name = source.path.as_deref().ok_or(INVALID)?;
                    if !reserve(&page, &mut file.resources, name, data.len() as u64)? {
                        break;
                    }
                }
            }
            answer["digest"] = json!(content);
            if offset != 0 {
                if known_digest.as_ref() != Some(&content) || offset >= data.len() {
                    offset = 0;
                    answer["start"] = json!(0);
                }
            } else if known_digest.as_ref() == Some(&content) {
                answer["unchanged"] = json!(true);
                answer["total"] = json!(data.len());
                answer["changed"] = json!(changed);
                return Ok(answer);
            }
            Transfer {
                source,
                data,
                changed,
                next: 0,
                used: Instant::now(),
            }
        } else {
            previous.ok_or(EXPIRED)?
        };
        let total = transfer.data.len();
        let end = (offset + part).min(total);
        if large {
            answer["large"] = json!(true);
        }
        put_part(&mut answer, &transfer.data[offset..end], utf8);
        answer["changed"] = json!(transfer.changed);
        answer["total"] = json!(total);
        if opening == 0 && (offset > 0 || end < total) {
            answer["snapshot"] = json!(reservation.key.to_string());
        }
        if end < total {
            transfer.next = end;
            transfer.used = Instant::now();
            self.park(reservation.key, transfer);
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests;
