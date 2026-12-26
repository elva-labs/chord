//! Bounded, account-bound history in the no-backup folder. The worker owns
//! disk IO; callers queue saves without waiting for it or an account lock.
use chord_link::account_crypto::{
    envelope::{open_record, seal_record, RecordPlace},
    keyring::EpochKeys,
    wire::Id,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
};

const FILE: &str = "history.sealed";
const PARTIAL: &str = "history.partial";
pub const PER_CONVERSATION: usize = 1024 * 1024;
pub const TOTAL: usize = 8 * 1024 * 1024;

const PICTURES: &str = "pictures.sealed";
const PICTURES_PARTIAL: &str = "pictures.partial";
const PICTURE_BYTES: usize = 6 * 1024 * 1024;
const PRESENTED: &str = "presented.sealed";
const PRESENTED_PARTIAL: &str = "presented.partial";
const PRESENTED_BYTES: usize = 24 * 1024 * 1024;
const PICTURE_COUNT: usize = 32;

#[derive(Serialize, Deserialize)]
pub(crate) struct Picture {
    id: String,
    full: bool,
    #[serde(default)]
    presented: bool,
    #[serde(default)]
    preview: bool,
    image: Option<Value>,
}

#[derive(Serialize, Deserialize)]
struct CachedPicture {
    machine: String,
    token: String,
    picture: Picture,
}

// Presented ids are [presentation, index, relative path or null].
fn document(entry: &CachedPicture) -> Option<(String, usize, Option<String>)> {
    serde_json::from_str(&entry.picture.id).ok()
}

fn picture_cache(
    folder: &Path,
    account: &Id,
    keys: &EpochKeys,
    entries: &mut Option<Vec<CachedPicture>>,
    dirty: &mut bool,
    request: CachedPicture,
) -> Option<Value> {
    let presented = request.picture.presented;
    let (file, partial, budget, kind, id) = if presented {
        (
            PRESENTED,
            PRESENTED_PARTIAL,
            PRESENTED_BYTES,
            "phone-presented",
            "presented",
        )
    } else {
        (
            PICTURES,
            PICTURES_PARTIAL,
            PICTURE_BYTES,
            "phone-pictures",
            "pictures",
        )
    };
    let place = RecordPlace {
        account,
        kind,
        id,
        version: 1,
        schema: 1,
    };
    let entries = entries.get_or_insert_with(|| {
        fs::metadata(folder.join(file))
            .ok()
            .filter(|m| m.len() <= (budget + 4096) as u64)
            .and_then(|_| fs::read(folder.join(file)).ok())
            .and_then(|data| open_record(keys, &place, &data).ok())
            .and_then(|plain| serde_json::from_slice(&plain).ok())
            .unwrap_or_default()
    });
    let key = &request.picture;
    let found = entries.iter().position(|entry| {
        entry.machine == request.machine
            && entry.token == request.token
            && entry.picture.id == key.id
            && entry.picture.full == key.full
    });
    let result = if let Some(image) = &key.image {
        let data = image["data"].as_str()?;
        if presented {
            if data.len() > (8 * 1024 * 1024_usize).div_ceil(3) * 4
                || image["digest"].as_str()?.len() > 64
                || key.preview
            {
                return None;
            }
        } else {
            let limit = if key.full { 4 * 1024 * 1024 } else { 32 * 1024 };
            if data.len() > limit
                || !matches!(
                    image["mediaType"].as_str()?,
                    "image/jpeg" | "image/png" | "image/webp" | "image/gif"
                )
            {
                return None;
            }
        }
        let size =
            |entry: &CachedPicture| serde_json::to_vec(entry).map_or(budget, |v| v.len() + 1);
        let mut bytes = size(&request) + 2;
        if bytes > budget {
            return None;
        }
        if let Some(at) = found {
            entries.remove(at);
        }
        let group = presented.then(|| document(&request)).flatten();
        let same = |entry: &CachedPicture| {
            group.as_ref().is_some_and(|(id, index, _)| {
                entry.machine == request.machine
                    && entry.token == request.token
                    && document(entry).is_some_and(|(other, i, _)| other == *id && i == *index)
            })
        };
        let resource = |entry: &CachedPicture| {
            same(entry) && document(entry).is_some_and(|(_, _, path)| path.is_some())
        };
        if group.is_some() {
            while entries.iter().filter(|e| same(e)).count() >= PICTURE_COUNT / 2 {
                let at = entries.iter().position(&resource)?;
                entries.remove(at);
            }
        }
        bytes += entries.iter().map(size).sum::<usize>();
        while entries.len() >= PICTURE_COUNT || bytes > budget {
            let at = if entries.first().is_some_and(|e| same(e) && !resource(e)) {
                entries
                    .iter()
                    .position(&resource)
                    .or_else(|| entries.iter().position(|e| !same(e)))?
            } else {
                0
            };
            bytes -= size(&entries.remove(at));
        }
        let parent = entries.iter().position(|e| same(e) && !resource(e));
        entries.insert(parent.unwrap_or(entries.len()), request);
        None
    } else {
        let at = found?;
        let value = entries[at].picture.image.clone();
        if key.preview || at + 1 == entries.len() {
            return value;
        }
        let entry = entries.remove(at);
        let parent = document(&entry).and_then(|(id, index, path)| {
            path?;
            entries.iter().position(|other| {
                other.machine == entry.machine
                    && other.token == entry.token
                    && document(other)
                        .is_some_and(|(key, i, p)| key == id && i == index && p.is_none())
            })
        });
        entries.insert(parent.unwrap_or(entries.len()), entry);
        if !presented {
            return value;
        }
        value
    };
    if presented {
        *dirty = true;
        return result;
    }
    write_pictures(folder, file, partial, keys, &place, entries);
    result
}

fn write_pictures(
    folder: &Path,
    file: &str,
    partial: &str,
    keys: &EpochKeys,
    place: &RecordPlace,
    entries: &[CachedPicture],
) {
    if let Some(bytes) = serde_json::to_vec(entries)
        .ok()
        .and_then(|plain| seal_record(keys, place, &plain).ok())
    {
        let _ = replace(folder, file, partial, &bytes);
    }
}

pub struct Cache {
    pub generation: u64,
    alive: Arc<AtomicBool>,
    enabled: AtomicBool,
    tx: SyncSender<Work>,
    pending: Arc<Mutex<Vec<Entry>>>,
}
enum Work {
    Stop,
    Picture(CachedPicture, mpsc::Sender<Option<Value>>),
    Read(String, String, mpsc::Sender<Option<Value>>),
    Save,
    #[cfg(test)]
    Flush(mpsc::Sender<()>),
}
#[derive(Serialize, Deserialize)]
struct Entry {
    #[serde(default)]
    opened: u64,
    machine: String,
    token: String,
    history: Value,
}

#[cfg(any(test, target_os = "android"))]
pub(crate) fn listed(folder: &Path, account: Id, keys: &EpochKeys) -> Option<Value> {
    let place = RecordPlace {
        account: &account,
        kind: "phone-history",
        id: "history",
        version: 1,
        schema: 1,
    };
    let path = folder.join(FILE);
    if fs::metadata(&path).ok()?.len() > (TOTAL + 4096) as u64 {
        return None;
    }
    let entries: Vec<Entry> =
        serde_json::from_slice(&open_record(keys, &place, &fs::read(path).ok()?).ok()?).ok()?;
    let entry = entries
        .into_iter()
        .find(|e| e.machine.is_empty() && e.token.is_empty())?;
    entry.history["listed"]["rows"]
        .as_object()
        .cloned()
        .map(Value::Object)
}
impl Cache {
    #[cfg(test)]
    pub fn new(
        generation: u64,
        account: Id,
        folder: PathBuf,
        keys: EpochKeys,
        io: Arc<Mutex<()>>,
    ) -> Arc<Self> {
        let mut keys = Some(keys);
        Self::start(generation, account, folder, io, move || keys.take())
    }

    pub fn from_words(
        generation: u64,
        account: Id,
        folder: PathBuf,
        words: crate::outgoing::Words,
        io: Arc<Mutex<()>>,
    ) -> Arc<Self> {
        Self::start(generation, account, folder, io, move || {
            words.key(false).ok().flatten()
        })
    }

    fn start(
        generation: u64,
        account: Id,
        folder: PathBuf,
        io: Arc<Mutex<()>>,
        mut load: impl FnMut() -> Option<EpochKeys> + Send + 'static,
    ) -> Arc<Self> {
        let alive = Arc::new(AtomicBool::new(true));
        let running = alive.clone();
        let (tx, rx) = mpsc::sync_channel(4);
        let pending = Arc::new(Mutex::new(Vec::<Entry>::new()));
        let queued = pending.clone();
        std::thread::spawn(move || {
            let place = RecordPlace {
                account: &account,
                kind: "phone-history",
                id: "history",
                version: 1,
                schema: 1,
            };
            let mut pictures = None;
            let mut presented = None;
            let mut keys = load();
            let guard = io.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !running.load(Ordering::SeqCst) {
                return;
            }
            let read_entries = |keys: &EpochKeys| -> Vec<Entry> {
                fs::metadata(folder.join(FILE))
                    .ok()
                    .filter(|m| m.len() <= (TOTAL + 4096) as u64)
                    .and_then(|_| fs::read(folder.join(FILE)).ok())
                    .and_then(|bytes| open_record(keys, &place, &bytes).ok())
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_default()
            };
            let mut entries = keys.as_ref().map(read_entries).unwrap_or_default();
            drop(guard);
            let mut clock = entries.iter().map(|e| e.opened).max().unwrap_or(0);
            let mut opened = std::collections::HashMap::new();
            // Oldest opened first. A read moves the entry to the end.
            let mut dirty = false;
            loop {
                let work = if dirty {
                    match rx.recv_timeout(std::time::Duration::from_millis(750)) {
                        Ok(work) => work,
                        Err(mpsc::RecvTimeoutError::Timeout) => Work::Save,
                        Err(_) => break,
                    }
                } else if let Ok(work) = rx.recv() {
                    work
                } else {
                    break;
                };

                let _guard = io.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !running.load(Ordering::SeqCst) {
                    break;
                }
                if keys.is_none() {
                    keys = load();
                    if let Some(keys) = keys.as_ref() {
                        entries = read_entries(keys);
                    }
                }
                let Some(keys) = keys.as_ref() else {
                    if let Work::Read(_, _, reply) | Work::Picture(_, reply) = work {
                        let _ = reply.send(None);
                    }
                    continue;
                };
                // Coalesce resource saves and recency changes during a document read.
                if dirty && !matches!(work, Work::Picture(..) | Work::Read(..)) {
                    let place = RecordPlace {
                        account: &account,
                        kind: "phone-presented",
                        id: "presented",
                        version: 1,
                        schema: 1,
                    };
                    write_pictures(
                        &folder,
                        PRESENTED,
                        PRESENTED_PARTIAL,
                        keys,
                        &place,
                        presented.as_deref().unwrap_or_default(),
                    );
                    dirty = false;
                }
                let updates = std::mem::take(
                    &mut *queued
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                );
                let changed = !updates.is_empty();
                for mut update in updates {
                    strip_images(&mut update.history);
                    if !bound_history(&mut update.history) {
                        eprintln!("phone history cache: save refused (size or shape limit)");
                        if update.machine.is_empty() && update.token.is_empty() {
                            entries.retain(|e| !e.machine.is_empty() || !e.token.is_empty());
                        }
                        continue;
                    }
                    if let Some(at) = entries
                        .iter()
                        .position(|e| e.machine == update.machine && e.token == update.token)
                    {
                        entries[at].history = update.history;
                    } else {
                        update.opened = opened
                            .get(&(update.machine.clone(), update.token.clone()))
                            .copied()
                            .unwrap_or(0);
                        entries.push(update);
                    }
                }
                let flushed: Option<mpsc::Sender<()>> = match work {
                    Work::Stop => break,
                    Work::Picture(request, reply) => {
                        let _ = reply.send(picture_cache(
                            &folder,
                            &account,
                            keys,
                            if request.picture.presented {
                                &mut presented
                            } else {
                                &mut pictures
                            },
                            &mut dirty,
                            request,
                        ));
                        if !changed {
                            continue;
                        }
                        None
                    }
                    #[cfg(test)]
                    Work::Flush(reply) => Some(reply),
                    Work::Read(machine, token, reply) => {
                        clock = clock.saturating_add(1);
                        opened.insert((machine.clone(), token.clone()), clock);
                        if opened.len() > 64 {
                            if let Some(key) = opened
                                .iter()
                                .min_by_key(|(_, value)| *value)
                                .map(|(key, _)| key.clone())
                            {
                                opened.remove(&key);
                            }
                        }
                        let found = entries
                            .iter()
                            .position(|e| e.machine == machine && e.token == token)
                            .map(|at| entries.remove(at));
                        let history = found.as_ref().map(|e| e.history.clone());
                        if let Some(mut entry) = found {
                            entry.opened = clock;
                            entries.push(entry);
                        }
                        let _ = reply.send(history);
                        None
                    }
                    Work::Save => {
                        if !changed {
                            continue;
                        }
                        None
                    }
                };
                entries.sort_by_key(|entry| (entry.machine.is_empty(), entry.opened));
                while serde_json::to_vec(&entries).map_or(usize::MAX, |v| v.len()) > TOTAL
                    && !entries.is_empty()
                {
                    entries.remove(0);
                }
                if let Ok(plain) = serde_json::to_vec(&entries) {
                    if let Ok(bytes) = seal_record(keys, &place, &plain) {
                        if running.load(Ordering::SeqCst) {
                            let _ = replace(&folder, FILE, PARTIAL, &bytes);
                        }
                    }
                }
                if let Some(reply) = flushed {
                    let _ = reply.send(());
                }
            }
        });
        Arc::new(Self {
            generation,
            alive,
            enabled: AtomicBool::new(true),
            tx,
            pending,
        })
    }

    pub(crate) fn picture(
        &self,
        machine: String,
        token: String,
        picture: Picture,
    ) -> Option<Value> {
        if !self.enabled.load(Ordering::SeqCst) {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(Work::Picture(
                CachedPicture {
                    machine,
                    token,
                    picture,
                },
                tx,
            ))
            .ok()?;
        let image = rx.recv().ok().flatten();
        self.enabled
            .load(Ordering::SeqCst)
            .then_some(image)
            .flatten()
    }

    pub fn read(&self, machine: String, token: String) -> Option<Value> {
        if !self.enabled.load(Ordering::SeqCst) {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        self.tx.send(Work::Read(machine, token, tx)).ok()?;
        let read = rx.recv().ok().flatten();
        if self.enabled.load(Ordering::SeqCst) {
            read
        } else {
            None
        }
    }

    pub fn save(&self, machine: String, token: String, history: Value) {
        if !self.enabled.load(Ordering::SeqCst) {
            return;
        }
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.enabled.load(Ordering::SeqCst) {
            return;
        }
        if let Some(entry) = pending
            .iter_mut()
            .find(|e| e.machine == machine && e.token == token)
        {
            entry.history = history;
        } else {
            if pending.len() == 16 {
                pending.remove(0);
            }
            pending.push(Entry {
                opened: 0,
                machine,
                token,
                history,
            });
        }
        let _ = self.tx.try_send(Work::Save);
    }
    /// Stops access immediately, including when key deletion needs a retry.
    pub fn disable(&self) {
        self.enabled.store(false, Ordering::SeqCst);
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Stops this generation without waiting for disk IO.
    pub fn revoke(&self) {
        self.disable();
        self.alive.store(false, Ordering::SeqCst);
        let _ = self.tx.try_send(Work::Stop);
    }
}

fn strip_images(value: &mut Value) {
    match value {
        Value::Object(values) => {
            for (key, value) in values {
                if key == "images" {
                    let images = value.as_array().into_iter().flatten()
                        .filter(|image| image["data"] == "" && image["ref"].is_string())
                        .map(|image| serde_json::json!({"data":"","ref":image["ref"],"mediaType":image["mediaType"],"picture":image["picture"]}))
                        .collect();
                    *value = Value::Array(images);
                } else {
                    strip_images(value);
                }
            }
        }
        Value::Array(values) => values.iter_mut().for_each(strip_images),
        _ => {}
    }
}
fn bound_history(history: &mut Value) -> bool {
    loop {
        if serde_json::to_vec(history).map_or(usize::MAX, |v| v.len()) <= PER_CONVERSATION {
            return history["items"].is_array();
        }
        let source = if history["items"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
        {
            "items"
        } else {
            "live"
        };
        let host_edge = if source == "items" {
            history["part"]["edges"].as_array().map(|edges| {
                edges
                    .iter()
                    .enumerate()
                    .skip(1)
                    .find(|(_, edge)| **edge == Value::Bool(true))
                    .map(|(at, _)| at)
            })
        } else {
            None
        };
        let Some(items) = history[source].as_array() else {
            return false;
        };
        let count = match host_edge {
            Some(edge) => edge.unwrap_or(items.len()).min(items.len()),
            None => {
                let Some(end) = items
                    .iter()
                    .position(|item| item["event"]["type"] == "turnEnded")
                else {
                    return false;
                };
                items
                    .iter()
                    .enumerate()
                    .skip(end + 1)
                    .find(|(_, item)| {
                        matches!(
                            item["event"]["type"].as_str(),
                            Some("message" | "turnStarted" | "text")
                        )
                    })
                    .map_or(items.len(), |(at, _)| at)
            }
        };
        history[source].as_array_mut().unwrap().drain(..count);
        if source == "items" {
            for key in ["ids", "keys", "edges"] {
                if let Some(values) = history["part"][key].as_array_mut() {
                    values.drain(..count.min(values.len()));
                }
            }
        }
        history["cut"] = Value::Bool(true);
        if history["part"].is_object() {
            history["part"]["before"] = Value::Bool(true);
        }
    }
}
fn replace(folder: &Path, name: &str, partial: &str, bytes: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(folder.join(partial))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(folder.join(partial), folder.join(name))?;
    #[cfg(unix)]
    fs::File::open(folder)?.sync_all()?;
    Ok(())
}
pub fn clear_files(folder: &Path) -> Result<(), String> {
    for name in [
        FILE,
        PARTIAL,
        PICTURES,
        PICTURES_PARTIAL,
        PRESENTED,
        PRESENTED_PARTIAL,
    ] {
        match fs::remove_file(folder.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("The saved history could not be removed.".into()),
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chord_link::{account_crypto::keyring::EpochKey, scratch::Scratch};
    use serde_json::json;
    fn keys() -> EpochKeys {
        EpochKeys::from_keys(vec![EpochKey::from_bytes(1, &mut [7; 32])]).unwrap()
    }
    pub(crate) fn cache(home: &Scratch, account: u8) -> Arc<Cache> {
        Cache::new(
            1,
            Id::from([account; 16]),
            home.path().to_path_buf(),
            keys(),
            Arc::new(Mutex::new(())),
        )
    }
    pub(crate) fn flush(cache: &Cache) {
        let (tx, rx) = mpsc::channel();
        cache.tx.send(Work::Flush(tx)).unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
    }
    pub(crate) fn assert_stopped(cache: &Cache) {
        let (tx, rx) = mpsc::channel();
        if cache.tx.send(Work::Flush(tx)).is_ok() {
            assert_eq!(
                rx.recv_timeout(std::time::Duration::from_secs(30)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
        }
    }
    #[test]
    fn background_notices_find_only_the_paired_accounts_listed_folders() {
        let home = Scratch::new("notices");
        let cache = cache(&home, 1);
        cache.save(String::new(),String::new(),json!({"items":[],"listed":{"rows":{"machine":[{"token":"session","project":"private"}]}}}));
        flush(&cache);
        assert_eq!(
            listed(home.path(), Id::from([1; 16]), &keys()).unwrap()["machine"][0]["project"],
            "private"
        );
        assert!(listed(home.path(), Id::from([2; 16]), &keys()).is_none());
    }
    fn history(text: &str) -> Value {
        json!({"items":[{"at":1,"event":{"type":"text","text":text,"images":[{"data":"DO NOT KEEP","ref":"image"}]}},{"at":2,"event":{"type":"turnEnded"}}],"cut":false,"part":{"ids":["1","2"],"before":false,"after":false}})
    }
    #[test]
    fn refused_list_save_does_not_leave_stale_private_metadata() {
        let folder = Scratch::new("refused-list");
        let cache = cache(&folder, 1);
        cache.save(
            String::new(),
            String::new(),
            json!({"items": [], "listed": {"rows": {"removed": []}}}),
        );
        flush(&cache);
        assert!(cache.read(String::new(), String::new()).is_some());
        cache.save(
            String::new(),
            String::new(),
            json!({"items": [], "listed": "x".repeat(PER_CONVERSATION + 1)}),
        );
        flush(&cache);
        assert!(cache.read(String::new(), String::new()).is_none());
        flush(&cache);
    }

    #[test]
    fn history_keeps_only_references_for_offline_pictures() {
        let mut history = json!({"images":[
            {"data":"private","mediaType":"image/png"},
            {"data":"","mediaType":"image/png","ref":"m/0","picture":{"id":"a","width":6,"height":3}}
        ]});
        strip_images(&mut history);
        assert_eq!(history["images"].as_array().unwrap().len(), 1);
        assert_eq!(history["images"][0]["picture"]["width"], 6);
        assert!(!history.to_string().contains("private"));
    }

    #[test]
    fn presented_writes_are_gathered_before_sealing() {
        let home = Scratch::new("batch-images");
        let mut entries = None;
        let mut dirty = false;
        for n in 0..4 {
            let item = CachedPicture {
                machine: "host".into(),
                token: "session".into(),
                picture: Picture {
                    id: json!(["doc", 0, n.to_string()]).to_string(),
                    full: true,
                    presented: true,
                    preview: false,
                    image: Some(json!({"digest":"known","data":"image"})),
                },
            };
            picture_cache(
                home.path(),
                &Id::from([1; 16]),
                &keys(),
                &mut entries,
                &mut dirty,
                item,
            );
            assert!(dirty);
            assert!(!home.path().join(PRESENTED).exists());
        }
    }

    #[test]
    fn document_images_share_half_the_slots_and_keep_the_document() {
        let home = Scratch::new("document-images");
        let store = cache(&home, 1);
        let access = |id: Value, save: bool| {
            store.picture(
                "host".into(),
                "session".into(),
                Picture {
                    id: id.to_string(),
                    full: true,
                    presented: true,
                    preview: false,
                    image: save.then(|| json!({"digest":"known","data":"image"})),
                },
            )
        };
        let doc = json!(["doc", 0, null]);
        let other = json!(["other", 0, null]);
        access(other.clone(), true);
        access(doc.clone(), true);
        for n in 0..40 {
            access(json!(["doc", 0, n.to_string()]), true);
        }
        flush(&store);
        assert!(access(other, false).is_some());
        assert!(access(doc, false).is_some());
        assert!(access(json!(["doc", 0, "24"]), false).is_none());
        assert!(access(json!(["doc", 0, "25"]), false).is_some());
    }

    #[test]
    fn presented_copies_are_sealed_and_only_opening_refreshes_recency() {
        let home = Scratch::new("presented");
        let store = cache(&home, 1);
        let file = json!({"digest":"known","data":"private-document"});
        let access = |cache: &Cache, id: usize, preview, image| {
            cache.picture(
                "host".into(),
                "session".into(),
                Picture {
                    id: id.to_string(),
                    full: true,
                    presented: true,
                    preview,
                    image,
                },
            )
        };
        for id in 0..PICTURE_COUNT {
            access(&store, id, false, Some(file.clone()));
        }
        assert_eq!(access(&store, 0, false, None), Some(file.clone()));
        flush(&store);
        store.revoke();
        let data = fs::read(home.path().join(PRESENTED)).unwrap();
        assert!(!data.windows(16).any(|w| w == b"private-document"));
        let reopened = cache(&home, 1);
        assert_eq!(access(&reopened, 1, true, None), Some(file.clone()));
        access(&reopened, PICTURE_COUNT, false, Some(file.clone()));
        assert_eq!(access(&reopened, 1, false, None), None);
        assert_eq!(access(&reopened, 0, false, None), Some(file));
        assert_eq!(access(&cache(&home, 2), 0, false, None), None);
        reopened.revoke();
        clear_files(home.path()).unwrap();
        assert!(!home.path().join(PRESENTED).exists());
    }

    #[test]
    fn pictures_restart_sealed_and_evict_independently_of_history() {
        let home = Scratch::new("cached-pictures");
        let store = cache(&home, 1);
        let image = json!({"mediaType":"image/png","data":"private-picture"});
        let read = |cache: &Cache, id: usize, image: Option<Value>| {
            cache.picture(
                "host".into(),
                "session".into(),
                Picture {
                    id: id.to_string(),
                    full: false,
                    presented: false,
                    preview: false,
                    image,
                },
            )
        };
        for id in 0..=PICTURE_COUNT {
            read(&store, id, Some(image.clone()));
        }
        store.revoke();
        let data = fs::read(home.path().join(PICTURES)).unwrap();
        assert!(!data.windows(15).any(|w| w == b"private-picture"));
        let reopened = cache(&home, 1);
        assert_eq!(read(&reopened, 0, None), None);
        assert_eq!(read(&reopened, 1, None), Some(image));
        assert_eq!(read(&cache(&home, 2), 1, None), None);
        reopened.revoke();
        assert_eq!(read(&reopened, 1, None), None);
        clear_files(home.path()).unwrap();
        assert!(!home.path().join(PICTURES).exists());
    }

    #[test]
    fn ciphertext_restarts_for_its_account_without_any_images() {
        let home = Scratch::new("history-cache-restart");
        let first = cache(&home, 1);
        first.save("m".into(), "s".into(), history("Private conversation"));
        flush(&first);
        let bytes = fs::read(home.path().join(FILE)).unwrap();
        assert!(!bytes.windows(20).any(|p| p == b"Private conversation"));
        let reopened = cache(&home, 1);
        let read = reopened.read("m".into(), "s".into()).unwrap();
        assert_eq!(read["items"][0]["event"]["text"], "Private conversation");
        assert_eq!(read["items"][0]["event"]["images"], json!([]));
        flush(&reopened);
        let other = cache(&home, 2);
        assert!(other.read("m".into(), "s".into()).is_none());
        flush(&other);
        first.revoke();
        reopened.revoke();
        other.revoke();
    }
    #[test]
    fn per_conversation_bound_keeps_complete_recent_turns_and_aligned_ids() {
        let text = "x".repeat(400_000);
        let one = history(&text);
        let mut value = one.clone();
        value["items"] = json!([
            one["items"][0],
            one["items"][1],
            one["items"][0],
            one["items"][1],
            one["items"][0],
            one["items"][1]
        ]);
        value["part"]["ids"] = json!(["1", "2", "3", "4", "5", "6"]);
        assert!(bound_history(&mut value));
        assert!(serde_json::to_vec(&value).unwrap().len() <= PER_CONVERSATION);
        assert_eq!(value["items"].as_array().unwrap().len(), 4);
        assert_eq!(value["part"]["ids"], json!(["3", "4", "5", "6"]));
        assert_eq!(value["cut"], true);
    }
    #[test]
    fn global_bound_evicts_the_least_recently_opened_not_the_last_saved() {
        let home = Scratch::new("history-cache-eviction");
        let cache = cache(&home, 1);
        let large = history(&"x".repeat(900_000));
        for n in 0..9 {
            cache.save("m".into(), n.to_string(), large.clone());
            flush(&cache);
        }
        assert!(cache.read("m".into(), "0".into()).is_some());
        flush(&cache);
        // Saving an older entry does not count as opening it.
        cache.save("m".into(), "1".into(), large.clone());
        flush(&cache);
        cache.save("m".into(), "9".into(), large);
        flush(&cache);
        assert!(cache.read("m".into(), "1".into()).is_none());
        assert!(cache.read("m".into(), "0".into()).is_some());
        flush(&cache);
        assert!(fs::metadata(home.path().join(FILE)).unwrap().len() < (TOTAL + 4096) as u64);
    }
    #[test]
    fn a_queued_save_never_waits_for_io_and_can_be_revoked_while_it_waits() {
        let home = Scratch::new("history-cache-slow-disk");
        let io = Arc::new(Mutex::new(()));
        let guard = io.lock().unwrap();
        let cache = Cache::new(
            1,
            Id::from([1; 16]),
            home.path().to_path_buf(),
            keys(),
            io.clone(),
        );
        cache.save("m".into(), "s".into(), history("private"));
        let (tx, rx) = mpsc::channel();
        cache.tx.send(Work::Flush(tx)).unwrap();
        cache.revoke();
        drop(guard);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(30)).is_err());
        assert!(!home.path().join(FILE).exists());
    }

    #[test]
    fn a_full_wake_queue_coalesces_to_the_latest_words() {
        let home = Scratch::new("history-cache-coalesce");
        let io = Arc::new(Mutex::new(()));
        let guard = io.lock().unwrap();
        let cache = Cache::new(
            1,
            Id::from([1; 16]),
            home.path().to_path_buf(),
            keys(),
            io.clone(),
        );
        for n in 0..100 {
            cache.save("m".into(), "s".into(), history(&n.to_string()));
        }
        drop(guard);
        flush(&cache);
        assert_eq!(
            cache.read("m".into(), "s".into()).unwrap()["items"][0]["event"]["text"],
            "99"
        );
    }

    #[test]
    fn a_late_first_save_keeps_the_order_in_which_conversations_were_opened() {
        let home = Scratch::new("history-cache-late-save");
        let cache = cache(&home, 1);
        let large = history(&"x".repeat(900_000));
        assert!(cache.read("m".into(), "a".into()).is_none());
        assert!(cache.read("m".into(), "b".into()).is_none());
        cache.save("m".into(), "b".into(), large.clone());
        flush(&cache);
        cache.save("m".into(), "a".into(), large.clone());
        flush(&cache);
        for n in 0..8 {
            let token = n.to_string();
            cache.read("m".into(), token.clone());
            cache.save("m".into(), token, large.clone());
            flush(&cache);
        }
        assert!(cache.read("m".into(), "a".into()).is_none());
        assert!(cache.read("m".into(), "b".into()).is_some());
        flush(&cache);
    }

    #[test]
    fn refused_key_deletion_can_disable_access_without_deleting_ciphertext() {
        let home = Scratch::new("history-cache-disabled");
        let cache = cache(&home, 1);
        cache.save("m".into(), "s".into(), history("private"));
        flush(&cache);
        cache.disable();
        assert!(cache.read("m".into(), "s".into()).is_none());
        cache.save("m".into(), "s".into(), history("late"));
        assert!(home.path().join(FILE).exists());
        cache.revoke();
        clear_files(home.path()).unwrap();
    }

    #[test]
    fn revocation_refuses_stale_handles_and_queued_saves() {
        let home = Scratch::new("history-cache-revoke");
        let cache = cache(&home, 1);
        cache.save("m".into(), "s".into(), history("private"));
        flush(&cache);
        cache.revoke();
        clear_files(home.path()).unwrap();
        cache.save("m".into(), "s".into(), history("stale"));
        assert!(cache.read("m".into(), "s".into()).is_none());
        assert!(!home.path().join(FILE).exists());
    }
    /// What is left starts where the host's part would: the cursor of its
    /// first item is what earlier messages are asked for by.
    #[test]
    fn the_cut_leaves_nothing_of_the_turn_it_takes() {
        let turn = |n: u32| {
            vec![
                json!({"at":n,"event":{"type":"message","message":format!("m{n}"),"state":"sent","text":"x".repeat(600_000)}}),
                json!({"at":n,"event":{"type":"turnStarted","messages":[format!("m{n}")]}}),
                json!({"at":n,"event":{"type":"turnEnded"}}),
                json!({"at":n,"event":{"type":"compacted"}}),
            ]
        };
        let items: Vec<Value> = [turn(0), turn(1)].concat();
        let ids: Vec<String> = (0..items.len()).map(|n| n.to_string()).collect();
        let mut value =
            json!({"items":items,"cut":false,"part":{"ids":ids,"before":false,"after":false}});
        assert!(bound_history(&mut value));
        assert_eq!(
            value["items"][0]["event"]["type"], "message",
            "first id {}",
            value["part"]["ids"][0]
        );
    }

    #[test]
    fn unfinished_turn_is_trimmed_at_host_page_edges() {
        let mut history = json!({"items":[
            {"event":{"type":"text","text":"a".repeat(600_000)}},
            {"event":{"type":"toolStarted"}},
            {"event":{"type":"text","text":"b".repeat(600_000)}},
            {"event":{"type":"toolStarted"}}
        ], "cut":false, "part":{"ids":["0","1","2","3"],"edges":[true,false,true,false]}});
        assert!(bound_history(&mut history));
        assert_eq!(history["part"]["ids"], json!(["2", "3"]));
        assert_eq!(history["part"]["edges"], json!([true, false]));
    }
}
