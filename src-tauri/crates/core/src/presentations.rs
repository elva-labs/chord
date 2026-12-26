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
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const KEEP: usize = 128;
const UNAVAILABLE: &str = "This conversation is unavailable.";
const CHANGED: &str = "This file changed since it was presented.";
const LARGE: &str = "This file is too large for the phone.";
const INVALID: &str = "This file is not available to the phone.";

#[derive(Serialize, Deserialize)]
struct Call {
    id: String,
    at: SystemTime,
    caption: Option<String>,
    files: Vec<Presented>,
}

#[derive(Serialize, Deserialize)]
struct Presented {
    path: PathBuf,
    size: u64,
    digest: Option<String>,
    assets: Vec<Asset>,
    copy: Option<(PathBuf, SystemTime)>,
}

#[derive(Serialize, Deserialize)]
struct Asset {
    name_hash: String,
    size: u64,
    digest: String,
}

fn digest(bytes: &[u8]) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

// Tool inputs in a transcript can also contain the absolute arguments
// the agent supplied to present. The phone has the public call description.
pub(crate) fn redact(history: &mut crate::integrated::History) {
    use crate::integrated::Event;
    let mut calls = HashSet::new();
    for item in &mut history.items {
        match &mut item.event {
            Event::ToolStarted { call, name, .. }
                if matches!(
                    name.as_str(),
                    "mcp__chord__present" | "chord.present" | "present"
                ) =>
            {
                calls.insert(call.clone());
            }
            Event::ToolInput {
                call, input, delta, ..
            } if calls.contains(call) => {
                *input = None;
                *delta = None;
            }
            Event::ToolFinished { call, output, .. } if calls.remove(call) => {
                output.clear();
            }
            _ => {}
        }
    }
}

fn journal(home: &Path, token: &str) -> PathBuf {
    crate::home::dir(home)
        .join("presentations")
        .join(digest(token.as_bytes()))
}

fn load(path: &Path) -> Result<Vec<Call>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE.into()),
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
    let relative = carry::RelativePath::new(relative).map_err(|_| INVALID)?;
    carry::open_regular_under(root, &relative).map_err(|e| match e {
        carry::Error::NotFound(_) => show::GONE.into(),
        _ => CHANGED.into(),
    })
}

fn bytes(file: &File, size: u64) -> Result<Vec<u8>, String> {
    if size > show::MEDIA_CAP {
        return Err(LARGE.into());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| CHANGED)?;
    if bytes.len() as u64 != size {
        return Err(CHANGED.into());
    }
    Ok(bytes)
}

pub(crate) fn present(home: &Path, request: &show::PresentRequest) -> Result<(), String> {
    let Some(token) = request.session.as_deref().filter(|s| !s.is_empty()) else {
        return show::append(home, &show::Request::Present(request.clone()));
    };
    let path = journal(home, token);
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
                assets: vec![],
                copy: None,
            }
        })
        .collect();
    let call = Call {
        id: uuid::Uuid::new_v4().to_string(),
        at,
        caption: request
            .caption
            .as_ref()
            .map(|s| s.chars().take(512).collect()),
        files,
    };
    let _lock = session_store::lock_resolved(&path).map_err(|_| UNAVAILABLE)?;
    let mut calls = load(&path)?;
    // A frequently revised file must not crowd other rows out of Media.
    calls.insert(0, call);
    let mut seen = HashSet::new();
    let mut index = 0;
    calls.retain(|call| {
        index += 1;
        let latest = seen.len() < KEEP && seen.insert(call.key());
        index <= KEEP || latest
    });
    show::append(home, &show::Request::Present(request.clone()))?;
    save(&path, &calls)
}

fn authorized(core: &Core, token: &str) -> Result<PathBuf, String> {
    if !caller::phone() {
        return Err("Only a paired phone can read presentations.".into());
    }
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
pub(crate) struct List {
    token: String,
    #[serde(default)]
    history: bool,
}

// A window keeps copies outside the checkout. Only a matching presentation
// can use a copy, and its content must still match the original digest.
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
        let Some(call) = calls.iter_mut().find(|call| {
            call.files
                .iter()
                .map(|f| f.path.as_path())
                .eq(files.iter().map(Path::new))
        }) else {
            continue;
        };
        for (file, copy) in call.files.iter_mut().zip(copies) {
            if let Some(slot) = copy
                .as_deref()
                .and_then(|path| Path::new(path).strip_prefix(&folder).ok())
            {
                file.copy = Some((root.join(slot), at));
            }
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
        let mut paths: Vec<_> = self.files.iter().map(|f| f.path.clone()).collect();
        paths.sort_unstable();
        paths
    }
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
    json!({
        "id":call.id,
        "at":call.at.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
        "caption":call.caption,
        "files":files
    })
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

const PART: usize = 24 * 1024;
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
    next: usize,
    used: Instant,
}

#[derive(Default)]
pub(crate) struct Transfers(Mutex<Vec<Transfer>>);

fn check(file: &File, path: &Path, at: SystemTime) -> Result<u64, String> {
    let meta = file.metadata().map_err(|_| CHANGED)?;
    if !meta.is_file() || meta.modified().map_err(|_| CHANGED)? > at {
        return Err(CHANGED.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let when = at.duration_since(UNIX_EPOCH).unwrap_or_default();
        if (meta.ctime(), meta.ctime_nsec()) > (when.as_secs() as i64, when.subsec_nanos() as i64) {
            return Err(CHANGED.into());
        }
    }
    let identity = |file| same_file::Handle::from_file(file).map_err(|_| CHANGED);
    if identity(file.try_clone().map_err(|_| CHANGED)?)? != identity(open(path)?)? {
        return Err(CHANGED.into());
    }
    if meta.len() > show::MEDIA_CAP {
        return Err(LARGE.into());
    }
    Ok(meta.len())
}

fn resource(page: &Path, name: &str) -> Result<PathBuf, String> {
    if kind(page) != "page" || name.contains('%') || name.len() > 1024 {
        return Err(INVALID.into());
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
    let target = dunce::simplified(&target).to_path_buf();
    if !target.starts_with(page.parent().ok_or(INVALID)?) {
        return Err(INVALID.into());
    }
    Ok(target)
}

struct Checked {
    mime: &'static str,
    size: u64,
    data: Option<Vec<u8>>,
}

impl Presented {
    // Every part checks the live paths. Only the first part fills a buffer.
    fn checked(
        &self,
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
        if check(&primary, page, at)? != self.size || self.digest.is_none() {
            return Err(CHANGED.into());
        }
        let (target, handle, mime) = match path {
            None => (
                page.to_path_buf(),
                primary,
                show::media_type(page).ok_or(INVALID)?,
            ),
            Some(name) => {
                if first && self.digest.as_ref() != Some(&digest(&bytes(&primary, self.size)?)) {
                    return Err(CHANGED.into());
                }
                let target = resource(page, name)?;
                let mime = page_files::page_file_type(&target).ok_or(INVALID)?;
                if !(mime.starts_with("image/") || mime.starts_with("font/") || mime == "text/css")
                {
                    return Err(INVALID.into());
                }
                let handle = open(&target)?;
                if resource(page, name)? != target {
                    return Err(CHANGED.into());
                }
                (target, handle, mime)
            }
        };
        let size = check(&handle, &target, at)?;
        let data = if first {
            if let Some(name) = path {
                let key = digest(name.as_bytes());
                if !self.assets.iter().any(|a| a.name_hash == key)
                    && (self.assets.len() >= media_copies::PAGE_FILES
                        || size + self.assets.iter().map(|a| a.size).sum::<u64>()
                            > media_copies::PAGE_BYTES)
                {
                    return Err("This page is too large for the phone.".into());
                }
            }
            let data = bytes(&handle, size)?;
            check(&handle, &target, at)?;
            Some(data)
        } else {
            None
        };
        Ok(Checked { mime, size, data })
    }
}

impl Transfers {
    pub(crate) fn read(&self, core: &Core, request: Request) -> Result<Value, String> {
        let Request {
            token,
            id,
            index,
            path,
            offset,
        } = request;
        let store = authorized(core, &token)?;
        if !offset.is_multiple_of(PART) || offset as u64 >= show::MEDIA_CAP {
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
        let mut active = self.0.lock().unwrap();
        active.retain(|t| t.used.elapsed() < Duration::from_secs(30));
        let current = active.iter().position(|t| {
            t.source.connection == source.connection && t.source.device == source.device
        });
        if offset != 0
            && !current.is_some_and(|i| active[i].source == source && active[i].next == offset)
        {
            return Err(EXPIRED.into());
        }
        if offset == 0
            && (current.is_some_and(|i| active[i].source != source)
                || current.is_none() && active.len() >= 4)
        {
            return Err(BUSY.into());
        }
        let previous = current
            .map(|i| active.swap_remove(i))
            .filter(|_| offset != 0);
        let _lock = session_store::lock_resolved(&store).map_err(|_| UNAVAILABLE)?;
        let mut calls = load(&store)?;
        let call = calls
            .iter_mut()
            .find(|c| c.id == source.id)
            .ok_or(INVALID)?;
        let file = call.files.get_mut(index).ok_or(INVALID)?;
        let Checked { mime, size, data } =
            file.checked(call.at, source.path.as_deref(), offset == 0)?;
        let mut transfer = if let Some(data) = data {
            let content = digest(&data);
            if let Some(name) = &source.path {
                let name_hash = digest(name.as_bytes());
                if let Some(asset) = file.assets.iter().find(|a| a.name_hash == name_hash) {
                    if content != asset.digest {
                        return Err(CHANGED.into());
                    }
                } else {
                    file.assets.push(Asset {
                        name_hash,
                        size,
                        digest: content,
                    });
                    save(&store, &calls)?;
                }
            } else if file.digest.as_ref() != Some(&content) {
                return Err(CHANGED.into());
            }
            Transfer {
                source,
                data,
                next: 0,
                used: Instant::now(),
            }
        } else {
            previous.ok_or(EXPIRED)?
        };
        let total = transfer.data.len();
        if size != total as u64 {
            return Err(CHANGED.into());
        }
        let end = (offset + PART).min(total);
        let answer = page_files::PageFileWire::from(page_files::PageFile {
            bytes: transfer.data[offset..end].to_vec(),
            mime: mime.into(),
            start: offset as u64,
            total: size,
        });
        if end < total {
            transfer.next = end;
            transfer.used = Instant::now();
            active.push(transfer);
        }
        Ok(json!(answer))
    }
}

#[cfg(test)]
mod tests;
