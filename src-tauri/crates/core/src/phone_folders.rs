//! A place authorizes one level of names. The same checks apply to a
//! name supplied directly and to an entry discovered in a listing.
use super::{child, digest, error, identity, Book, Core, Identity, Job, JobFolder, State, LIMIT};
use crate::adapter::Harness;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, Weak},
    time::{Duration, SystemTime},
};

const MAX_FOLDERS: usize = 2000;
const WAIT: Duration = Duration::from_secs(5);

pub(in crate::api::phone) struct Private(Vec<PathBuf>);

impl Private {
    pub(in crate::api::phone) fn new(home: &Path) -> Self {
        let paths = [crate::home::dir(home), crate::chats::path(home)];
        Self(
            paths
                .into_iter()
                .map(|p| crate::trust::resolved(&p))
                .collect(),
        )
    }

    pub(in crate::api::phone) fn contains(&self, path: &Path) -> bool {
        self.0.iter().any(|root| path.starts_with(root))
    }

    pub(super) fn place(&self, path: &Path, home: &Path) -> bool {
        path.parent().is_some()
            && Some(path) != home.parent()
            && !self.contains(path)
            && identity(path).is_some()
            && !volume_root(path)
            && (path == home
                || path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| !n.starts_with('.') && visible(path)))
    }
}

fn volume_root(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let dev = |p: &Path| p.metadata().ok().map(|m| m.dev());
        path.parent().and_then(dev) != dev(path)
    }
    #[cfg(windows)]
    {
        path.parent().is_none()
    }
}

fn system_folder(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "library"
            | "applications"
            | "desktop"
            | "documents"
            | "downloads"
            | "movies"
            | "music"
            | "pictures"
            | "public"
            | "videos"
            | "templates"
            | "appdata"
            | "contacts"
            | "favorites"
            | "links"
            | "onedrive"
            | "saved games"
            | "searches"
            | "3d objects"
    )
}

#[cfg(windows)]
fn visible(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
    };
    path.symlink_metadata().is_ok_and(|m| {
        m.file_attributes()
            & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_SYSTEM)
            == 0
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn visible(_: &Path) -> bool {
    true
}

#[cfg(target_os = "macos")]
fn visible(path: &Path) -> bool {
    use std::{ffi::c_void, os::unix::ffi::OsStrExt, ptr};
    type Ref = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: Ref,
            bytes: *const u8,
            len: isize,
            dir: u8,
        ) -> Ref;
        fn CFURLCopyResourcePropertyForKey(
            url: Ref,
            key: Ref,
            value: *mut Ref,
            error: *mut Ref,
        ) -> u8;
        fn CFRelease(value: Ref);
        static kCFBooleanFalse: Ref;
        static kCFURLIsHiddenKey: Ref;
        static kCFURLIsPackageKey: Ref;
    }
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: CF copies the live path. Both properties are CFBooleans.
    // The URL and each copied property are released once after use.
    unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(
            ptr::null(),
            bytes.as_ptr(),
            bytes.len() as isize,
            1,
        );
        if url.is_null() {
            return false;
        }
        let show = [kCFURLIsHiddenKey, kCFURLIsPackageKey]
            .into_iter()
            .all(|key| {
                let mut value = ptr::null();
                if CFURLCopyResourcePropertyForKey(url, key, &mut value, ptr::null_mut()) == 0
                    || value.is_null()
                {
                    return false;
                }
                let clear = value == kCFBooleanFalse;
                CFRelease(value);
                clear
            });
        CFRelease(url);
        show
    }
}

fn refusal(e: io::Error) -> Value {
    error(match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => "gone",
        _ => "noAccess",
    })
}

struct Place {
    path: PathBuf,
    home: PathBuf,
    private: Private,
    projects: HashSet<PathBuf>,
    pending: HashMap<PathBuf, Identity>,
    nested: HashMap<PathBuf, usize>,
}

impl Place {
    fn new(core: &Core, path: &str) -> Result<Self, Value> {
        let home =
            dunce::canonicalize(core.home().ok_or_else(|| error("failed"))?).map_err(refusal)?;
        let private = Private::new(&home);
        // Read pending adoptions first so a window taking one over cannot
        // leave a gap between the two reports.
        let pending: HashMap<_, _> = core
            .opened(false)
            .unwrap_or_default()
            .into_iter()
            .map(|(p, stamp)| (PathBuf::from(p), stamp))
            .collect();
        let projects: HashSet<_> = core
            .reported_folders()
            .map_err(|_| error("failed"))?
            .into_iter()
            .collect();
        let mut nested = HashMap::new();
        let mut offered = home.to_str() == Some(path);
        for project in projects
            .iter()
            .chain(pending.keys().filter(|p| !projects.contains(*p)))
        {
            if let Some(parent) = project.parent() {
                offered |= parent.to_str() == Some(path);
                if parent.parent().and_then(Path::to_str) == Some(path) {
                    *nested.entry(parent.to_owned()).or_default() += 1;
                }
            }
        }
        if !offered {
            return Err(error("invalidPlace"));
        }
        Ok(Self {
            path: path.into(),
            home,
            private,
            projects,
            pending,
            nested,
        })
    }

    fn project(&self, path: &Path) -> bool {
        self.projects.contains(path)
            || self
                .pending
                .get(path)
                .is_some_and(|id| identity(path).as_ref() == Some(id))
    }

    fn check(&self) -> Result<Identity, Value> {
        if !self.private.place(&self.path, &self.home) {
            return Err(error("invalidPlace"));
        }
        if self.path != self.home
            && !self.projects.iter().chain(self.pending.keys()).any(|p| {
                p.parent() == Some(&self.path)
                    && !self.private.contains(p)
                    && self.project(p)
                    && identity(p).is_some()
            })
        {
            self.path.read_dir().map_err(refusal)?;
            return Err(error("invalidPlace"));
        }
        identity(&self.path).ok_or_else(|| error("gone"))
    }

    fn entry(&self, name: &str) -> Result<(PathBuf, Identity), Value> {
        let path = child(self.path.to_str().unwrap(), name).ok_or_else(|| error("invalidName"))?;
        if self.private.contains(&path)
            || self.private.0.iter().any(|root| root.starts_with(&path))
            || self.home.starts_with(&path)
            || (self.path == self.home && system_folder(name) && !self.nested.contains_key(&path))
        {
            return Err(error("gone"));
        }
        let meta = path.symlink_metadata().map_err(refusal)?;
        if !meta.is_dir() || !visible(&path) || volume_root(&path) {
            return Err(error("gone"));
        }
        let stamp = identity(&path).ok_or_else(|| error("gone"))?;
        Ok((path, stamp))
    }

    fn pick(&self, name: &str) -> Result<(PathBuf, Identity), Value> {
        let parent = self.check()?;
        let (path, stamp) = self.entry(name)?;
        if self.nested.contains_key(&path) {
            return Err(error("invalidPlace"));
        }
        // Case folding, Unicode normalization and short aliases must not
        // turn a guessed spelling into a different entry.
        for item in self.path.read_dir().map_err(refusal)? {
            if item.map_err(refusal)?.file_name() == name {
                path.read_dir().map_err(refusal)?;
                if identity(&self.path) == Some(parent) && identity(&path).as_ref() == Some(&stamp)
                {
                    return Ok((path, stamp));
                }
                break;
            }
        }
        Err(error("gone"))
    }

    fn list(&self, limit: usize) -> Result<Value, Value> {
        let parent = self.check()?;
        let mut rows = BinaryHeap::new();
        let mut cut = false;
        for entry in self.path.read_dir().map_err(refusal)? {
            let Ok(name) = entry.map_err(refusal)?.file_name().into_string() else {
                continue;
            };
            let Ok((path, _)) = self.entry(&name) else {
                continue;
            };
            let count = self.nested.get(&path).copied();
            let (rank, kind) = if count.is_some() {
                (1, "place")
            } else if self.project(&path) {
                (2, "project")
            } else if path
                .join(".git")
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() || m.is_file())
            {
                (0, "git")
            } else {
                (1, "folder")
            };
            let modified = (rank == 0)
                .then(|| path.metadata().and_then(|m| m.modified()).ok())
                .flatten();
            rows.push((
                rank,
                Reverse(modified.unwrap_or(SystemTime::UNIX_EPOCH)),
                name.to_lowercase(),
                name,
                kind,
                count,
            ));
            if rows.len() > limit {
                rows.pop();
                cut = true;
            }
        }
        if identity(&self.path) != Some(parent) {
            return Err(error("gone"));
        }
        let folders: Vec<_> = rows
            .into_sorted_vec()
            .into_iter()
            .map(|(_, _, _, name, kind, count)| {
                let mut row = json!({"name":name, "kind":kind});
                if let Some(count) = count {
                    row["count"] = json!(count);
                }
                row
            })
            .collect();
        Ok(json!({"folders":folders,"cut":cut}))
    }
}

#[derive(Default)]
struct Read {
    result: Mutex<Option<Value>>,
    ready: Condvar,
}

#[derive(Default)]
pub(in crate::api::phone) struct Listings(Mutex<HashMap<String, Weak<Read>>>);

impl Listings {
    fn get(
        &self,
        path: String,
        wait: Duration,
        list: impl FnOnce() -> Value + Send + 'static,
    ) -> Value {
        let mut active = self.0.lock().unwrap();
        active.retain(|_, read| read.strong_count() > 0);
        let read = if let Some(read) = active.get(&path).and_then(Weak::upgrade) {
            read
        } else {
            let read = Arc::new(Read::default());
            active.insert(path, Arc::downgrade(&read));
            let worker = read.clone();
            std::thread::spawn(move || {
                let value = list();
                *worker.result.lock().unwrap() = Some(value);
                worker.ready.notify_all();
            });
            read
        };
        drop(active);
        let (result, _) = read
            .ready
            .wait_timeout_while(read.result.lock().unwrap(), wait, |r| r.is_none())
            .unwrap();
        result.clone().unwrap_or_else(|| error("noAnswer"))
    }
}

fn stamp(path: &Path, id: &Identity) -> String {
    digest(&json!([path, id]).to_string())
}

fn found(folder: &Path, agent: &dyn Harness) -> Result<Vec<String>, Value> {
    let mut names = Vec::new();
    if let Some(installer) = agent.installer() {
        names.extend_from_slice(installer.own_folders());
        names.extend_from_slice(installer.instruction_files());
    }
    names.sort_unstable();
    names.dedup();
    let mut has = Vec::new();
    for name in names {
        match folder.join(name).symlink_metadata() {
            Ok(_) => has.push(name.to_owned()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(refusal(e)),
        }
    }
    Ok(has)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Open {
    id: String,
    path: String,
    name: String,
    agent: String,
    text: String,
    trust: bool,
    stamp: String,
    seen: Vec<String>,
}

impl Open {
    fn replay(&self, book: &Book, owner: &str, core: &Core) -> Option<Value> {
        let job = book.jobs.iter().find(|j| j.id == self.id)?;
        if job.device != owner {
            return Some(error("unknownJob"));
        }
        let matches = matches!(&job.folder, Some(JobFolder::Existing {identity, seen, trust})
            if stamp(&job.project(), identity) == self.stamp && seen == &self.seen && *trust == self.trust);
        Some(
            if matches
                && job.state != State::Removed
                && job.path == self.path
                && job.name == self.name
                && job.agent.as_ref() == Some(&self.agent)
                && (job.text.as_ref() == Some(&self.text)
                    || job.digest.as_ref() == Some(&digest(&self.text)))
            {
                job.view(core)
            } else {
                error("conflict")
            },
        )
    }
}

impl Job {
    pub(super) fn prepare_start(&self, core: &Core, path: &Path) -> Result<(), &'static str> {
        if let Some(JobFolder::Existing { identity, .. }) = &self.folder {
            let place = Place::new(core, &self.path).map_err(|_| "invalidPlace")?;
            let (_, current) = place.pick(&self.name).map_err(|_| "gone")?;
            if &current != identity {
                return Err("gone");
            }
            if !core.phone_allowed(&self.device) {
                return Err("refused");
            }
            if !place.project(path) {
                core.record_open(path, identity).map_err(|e| {
                    if e == "gone" {
                        "gone"
                    } else {
                        "failed"
                    }
                })?;
            }
        } else if !self.matches_folder(path) {
            return Err("invalidPlace");
        }
        Ok(())
    }

    pub(in crate::api::phone) fn existing(&self) -> bool {
        matches!(self.folder, Some(JobFolder::Existing { .. }))
    }

    pub(in crate::api::phone) fn review(
        &self,
        core: &Core,
        agent: &dyn Harness,
        needs_trust: bool,
    ) -> Result<(), String> {
        let Some(JobFolder::Existing {
            identity,
            seen,
            trust,
        }) = &self.folder
        else {
            return Ok(());
        };
        let (path, current) = Place::new(core, &self.path)
            .and_then(|p| p.pick(&self.name))
            .map_err(|_| "gone")?;
        if &current != identity {
            return Err("gone".into());
        }
        if (!trust && (needs_trust || agent.describe().trust_scope.is_none()))
            || &found(&path, agent).map_err(|_| "gone")? != seen
        {
            return Err("trustRequired".into());
        }
        if !self.matches_folder(&path) {
            return Err("gone".into());
        }
        Ok(())
    }
}

impl Core {
    pub(super) fn list_place(&self, owner: &str, path: String) -> Result<Value, String> {
        let place = match Place::new(self, &path) {
            Ok(place) => place,
            Err(answer) => return Ok(answer),
        };
        let answer = self.phone_starts.listings.get(path, WAIT, move || {
            place.list(MAX_FOLDERS).unwrap_or_else(|e| e)
        });
        Ok(if self.phone_allowed(owner) {
            answer
        } else {
            error("refused")
        })
    }

    pub(super) fn inspect_folder(
        &self,
        owner: &str,
        path: &str,
        name: &str,
    ) -> Result<(Value, Identity), Value> {
        let (folder, id) = Place::new(self, path)?.pick(name)?;
        let failed = |_| error("failed");
        let mut result = self
            .project_choices(vec![folder.clone()])
            .map_err(failed)?
            .remove(0);
        let settings = self.phone_defaults().map_err(failed)?;
        let (_, dirs) = self
            .phone_account(&settings, result["value"].as_str().unwrap())
            .map_err(failed)?;
        let registry = self.registry.snapshot();
        let mut trusted = Vec::new();
        let mut has = json!({});
        let mut scope = json!({});
        for option in result["agents"].as_array().unwrap() {
            let agent = option["value"].as_str().unwrap();
            let harness = registry
                .adapter_for(agent)
                .ok_or_else(|| error("agentUnavailable"))?;
            has[agent] = json!(found(&folder, harness)?);
            if let Some(sentence) = harness.describe().trust_scope {
                scope[agent] = json!(sentence);
                if self
                    .integrated_trust_status(agent, &folder, dirs.of(agent))
                    .map_err(failed)?["trusted"]
                    == true
                {
                    trusted.push(agent.to_owned());
                }
            }
        }
        if !self.phone_allowed(owner) {
            return Err(error("refused"));
        }
        if identity(&folder).as_ref() != Some(&id) {
            return Err(error("gone"));
        }
        result["state"] = json!("folder");
        result["stamp"] = json!(stamp(&folder, &id));
        result["has"] = has;
        result["trusted"] = json!(trusted);
        result["scope"] = scope;
        Ok((result, id))
    }

    pub(super) fn open_folder(&self, owner: String, open: Open) -> Result<Value, String> {
        if uuid::Uuid::parse_str(&open.id).is_err()
            || open.text.trim().is_empty()
            || open.text.len() > 65536
        {
            return Ok(error("conflict"));
        }
        if let Some(reply) = open.replay(&Book::read(self, false)?, &owner, self) {
            return Ok(reply);
        }
        let (offered, identity) = match self.inspect_folder(&owner, &open.path, &open.name) {
            Ok(choice) => choice,
            Err(answer) => return Ok(answer),
        };
        if offered["stamp"] != open.stamp {
            return Ok(error("gone"));
        }
        let has = &offered["has"][&open.agent];
        if has.is_null() {
            return Ok(error("agentUnavailable"));
        }
        if *has != json!(open.seen)
            || (!open.trust
                && !offered["trusted"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a == &open.agent))
        {
            return Ok(json!({"state":"error","kind":"trustRequired","has":has}));
        }

        let mut book = Book::open(self)?;
        if !self.phone_allowed(&owner) {
            return Ok(error("refused"));
        }
        if let Some(reply) = open.replay(&book, &owner, self) {
            return Ok(reply);
        }
        if book
            .jobs
            .iter()
            .filter(|j| j.device == owner && j.state != State::Removed)
            .count()
            >= LIMIT
        {
            return Ok(error("tooMany"));
        }
        let i = book.jobs.len();
        let mut job = Job::new(owner, open.id, open.path, open.name, &offered);
        job.folder = Some(JobFolder::Existing {
            identity,
            seen: open.seen,
            trust: open.trust,
        });
        job.state = State::Ready;
        job.agent = Some(open.agent);
        job.text = Some(open.text);
        book.jobs.push(job);
        book.finish(self, i)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{call, host};
    use super::*;
    use crate::{adapter, integrated, scratch::Scratch};
    use std::fs;

    fn list(core: &Core, path: &Path) -> Value {
        call(core, 1, json!({"op":"folders","path":path}))
    }

    fn pick(core: &Core, name: &str) -> Value {
        call(
            core,
            1,
            json!({"op":"folder","path":core.home(),"name":name}),
        )
    }

    #[test]
    fn only_listed_places_and_visible_siblings_can_be_picked() {
        let home = Scratch::new("phone-siblings");
        let core = host(&home);
        let root = core.home().unwrap();
        let private = crate::home::dir(root).join("internal");
        for name in [
            "work/project",
            "work/sub/child",
            "Documents",
            "Desktop",
            "Downloads",
            ".hidden",
            "other",
            "repo/.git",
        ] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        fs::create_dir_all(&private).unwrap();
        fs::write(root.join("file"), "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(root.join("other"), root.join("link")).unwrap();
            symlink(root.parent().unwrap(), root.join("outside")).unwrap();
        }
        #[cfg(target_os = "macos")]
        fs::create_dir(root.join("Example.app")).unwrap();
        core.plugin_projects(
            [root.to_owned(), root.join("work/project"), private.clone()]
                .map(|p| p.to_str().unwrap().to_owned())
                .to_vec(),
        )
        .unwrap();
        let choices = call(&core, 1, json!({"op":"choices"}));
        assert_eq!(choices["places"].as_array().unwrap().len(), 2, "{choices}");
        assert_eq!(
            list(&core, root),
            json!({"folders":[
            {"name":"repo","kind":"git"},{"name":"other","kind":"folder"},
            {"name":"work","kind":"place","count":1}],"cut":false})
        );
        assert_eq!(
            list(&core, &root.join("work"))["folders"],
            json!([
            {"name":"sub","kind":"folder"},{"name":"project","kind":"project"}])
        );
        for path in [
            root.parent().unwrap(),
            root.ancestors().last().unwrap(),
            &root.join("work/sub"),
            private.parent().unwrap(),
            &root.join("work/.."),
        ] {
            assert_eq!(list(&core, path)["kind"], "invalidPlace");
        }
        for name in [
            "work",
            "Documents",
            "Desktop",
            "Downloads",
            "file",
            ".hidden",
            "link",
            "outside",
            "OTHER",
            "a:b",
            "work/project",
            "a\\b",
            "..",
            "nonexistent",
        ] {
            assert_eq!(pick(&core, name)["state"], "error", "{name}");
        }
        assert_eq!(pick(&core, "other")["state"], "folder");
        assert!(core.phone_opened_projects().unwrap().is_empty());
        core.plugin_projects(vec![]).unwrap();
        assert_eq!(list(&core, &root.join("work"))["kind"], "invalidPlace");
        core.phone_host_closed();
        assert_eq!(list(&core, root)["kind"], "refused");
        assert_eq!(pick(&core, "other")["kind"], "refused");
    }

    #[test]
    fn settings_are_top_level_names_for_the_selected_harness() {
        let home = Scratch::new("phone-settings");
        for name in [".claude", ".mcp.json", "CLAUDE.md", "GEMINI.md"] {
            fs::write(home.join(name), "private").unwrap();
        }
        assert_eq!(
            found(&home, &adapter::ClaudeCode).unwrap(),
            [".claude", ".mcp.json", "CLAUDE.md"]
        );
        assert_eq!(
            found(&home, &crate::antigravity::Antigravity).unwrap(),
            ["GEMINI.md"]
        );
    }

    #[test]
    fn listing_keeps_the_first_sorted_names_and_no_times() {
        let home = Scratch::new("phone-limit");
        let core = host(&home);
        let root = core.home().unwrap();
        for n in 0..3 {
            fs::create_dir(root.join(format!("dir{n:04}"))).unwrap();
        }
        fs::create_dir_all(root.join("z/.git")).unwrap();
        let answer = Place::new(&core, root.to_str().unwrap())
            .unwrap()
            .list(3)
            .unwrap();
        assert_eq!(answer["cut"], true);
        assert_eq!(answer["folders"].as_array().unwrap().len(), 3);
        assert_eq!(answer["folders"][0], json!({"name":"z","kind":"git"}));
        assert_eq!(answer["folders"][2]["name"], "dir0001");
    }

    #[test]
    fn a_timed_out_read_is_shared_and_does_not_block_another_place() {
        let listings = Listings::default();
        let (send, recv) = std::sync::mpsc::channel();
        let answer = listings.get("one".into(), Duration::ZERO, move || recv.recv().unwrap());
        assert_eq!(answer, error("noAnswer"));
        assert_eq!(
            listings.get("one".into(), Duration::ZERO, || unreachable!()),
            error("noAnswer")
        );
        assert_eq!(
            listings.get("two".into(), Duration::from_secs(30), || json!(2)),
            json!(2)
        );
        send.send(json!(1)).unwrap();
        assert_eq!(
            refusal(io::ErrorKind::PermissionDenied.into()),
            error("noAccess")
        );
    }

    fn request(core: &Core, agent: &str) -> Value {
        let choice = pick(core, "notes");
        assert_eq!(choice["state"], "folder", "{choice}");
        assert_eq!(choice["trusted"], json!([]));
        json!({"op":"open","id":uuid::Uuid::new_v4().to_string(),"path":core.home(),
            "name":"notes","text":"Hello","agent":agent,"stamp":choice["stamp"],
            "trust":false,"seen":choice["has"][agent]})
    }

    #[cfg(unix)]
    #[test]
    fn an_agent_without_a_trust_record_needs_consent_and_opens_once() {
        let home = Scratch::new("phone-opens");
        let root = dunce::canonicalize(&home).unwrap();
        let core = Core::with_store(
            crate::hub::Hub::new(Default::default()),
            Some(root.clone()),
            crate::api::tests::phone_test_registry(),
            false,
        );
        core.sessions_held_here(vec![]);
        let folder = root.join("notes");
        fs::create_dir(&folder).unwrap();
        let mut open = request(&core, "reforking");
        assert_eq!(
            call(&core, 1, open.clone()),
            json!({"kind":"trustRequired","state":"error","has":[]})
        );
        assert!(core.phone_folders().unwrap().is_empty());
        open["trust"] = json!(true);
        let job = call(&core, 1, open.clone());
        assert_eq!(job["state"], "started", "{job}");
        assert_eq!(job["text"], Value::Null);
        assert!(job["token"].is_string());
        assert_eq!(call(&core, 1, open.clone()), job);
        assert_eq!(call(&host(&home), 1, open.clone()), job);
        assert_eq!(call(&core, 2, open.clone())["kind"], "unknownJob");
        open["text"] = json!("Changed");
        assert_eq!(call(&core, 1, open.clone())["kind"], "conflict");
        assert_eq!(
            call(
                &core,
                1,
                json!({"op":"make","id":open["id"],"path":root,"name":"notes"})
            )["kind"],
            "conflict"
        );
        assert_eq!(
            fs::read_to_string(folder.join("launched"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        assert_eq!(core.phone_folders().unwrap(), std::slice::from_ref(&folder));
        core.plugin_projects(vec![folder.to_str().unwrap().into()])
            .unwrap();
        assert_eq!(core.phone_folders().unwrap(), std::slice::from_ref(&folder));
        core.projects_held_here(vec![crate::sessions_held::HeldProject {
            path: folder.to_str().unwrap().into(),
            name: "notes".into(),
            identity: None,
            inactive: false,
        }]);
        assert!(core.phone_opened_projects().unwrap().is_empty());
        assert_eq!(core.phone_folders().unwrap(), [folder]);
        let run = core
            .sessions_held()
            .into_iter()
            .find(|r| r.token == job["token"])
            .unwrap();
        integrated::stop_for_takeover(&core.integrated, run.run.as_deref().unwrap()).unwrap();
    }

    struct Local;
    impl Harness for Local {
        fn describe(&self) -> &adapter::Description {
            &crate::codex_harness::CODEX_HARNESS
        }
        fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
            Some("local".into())
        }
        fn launch(&self, _: &adapter::LaunchCtx, _: &str) -> Result<adapter::Surface, String> {
            unreachable!()
        }
        fn resume(&self, _: &adapter::LaunchCtx, _: &str) -> Result<adapter::Surface, String> {
            unreachable!()
        }
        fn integrated(&self) -> Option<&dyn integrated::Protocol> {
            Some(self)
        }
        fn installer(&self) -> Option<&dyn crate::installer::Installer> {
            adapter::Codex.installer()
        }
    }

    impl integrated::Protocol for Local {
        fn name(&self) -> &'static str {
            "local"
        }
        fn command(&self, _: &integrated::Launch) -> Result<integrated::Prepared, String> {
            Err("Cannot start".into())
        }
        fn driver(&self, _: &integrated::Launch) -> Box<dyn integrated::Driver> {
            unreachable!()
        }
        fn trusted(
            &self,
            home: &Path,
            _: Option<&Path>,
            _: &HashMap<String, String>,
            folder: &Path,
        ) -> bool {
            crate::codex_install::codex_trusts(&home.join("local.toml"), folder)
        }
        fn trust_target(
            &self,
            home: &Path,
            _: Option<&Path>,
            _: &HashMap<String, String>,
            folder: &Path,
        ) -> PathBuf {
            crate::codex_install::codex_trust_target(home, &home.join("local.toml"), folder)
        }
        fn trust(
            &self,
            home: &Path,
            _: Option<&Path>,
            _: &HashMap<String, String>,
            folder: &Path,
        ) -> Result<(), String> {
            crate::codex_install::codex_trust(&home.join("local.toml"), folder)
        }
    }

    #[test]
    fn opening_rechecks_the_stamp_and_shown_names_and_trusts_only_the_worktree() {
        let home = Scratch::new("phone-trust");
        let root = dunce::canonicalize(&home).unwrap();
        let core = Core::with_store(
            crate::hub::Hub::new(Default::default()),
            Some(root.clone()),
            adapter::Registry::for_test(vec![Arc::new(Local)]),
            true,
        );
        let folder = root.join("notes");
        fs::create_dir(&folder).unwrap();
        let mut old = request(&core, "codex");
        old["trust"] = json!(true);
        fs::rename(&folder, root.join("moved")).unwrap();
        assert_eq!(call(&core, 1, old.clone())["kind"], "gone");
        fs::create_dir(&folder).unwrap();
        assert_eq!(call(&core, 1, old)["kind"], "gone");
        let main = root.join("outside/main");
        let git = main.join(".git/worktrees/notes");
        fs::create_dir_all(&git).unwrap();
        fs::write(folder.join(".git"), format!("gitdir: {}", git.display())).unwrap();
        fs::write(git.join("commondir"), "../..").unwrap();
        fs::write(git.join("gitdir"), folder.join(".git").to_str().unwrap()).unwrap();
        fs::create_dir_all(folder.join(".codex")).unwrap();
        fs::write(folder.join(".codex/private"), "hidden").unwrap();
        let mut open = request(&core, "codex");
        assert_eq!(open["seen"], json!([".codex"]));
        assert_eq!(
            core.integrated_trust_status("codex", &folder, None)
                .unwrap()["target"],
            json!(main)
        );
        open["trust"] = json!(true);
        fs::write(folder.join("AGENTS.md"), "private").unwrap();
        let refusal = call(&core, 1, open.clone());
        assert_eq!(
            refusal,
            json!({"state":"error","kind":"trustRequired","has":[".codex","AGENTS.md"]})
        );
        assert!(!root.join("local.toml").exists());
        assert!(core.phone_folders().unwrap().is_empty());
        open["seen"] = refusal["has"].clone();
        let job = call(&core, 1, open.clone());
        assert_eq!(job["kind"], "startFailed", "{job}");
        assert_eq!(job["text"], "Hello");
        assert_eq!(call(&host(&home), 1, open), job);
        assert_eq!(pick(&core, "notes")["trusted"], json!(["codex"]));
        assert!(!crate::codex_install::codex_trusts(
            &root.join("local.toml"),
            &main
        ));
        assert_eq!(host(&home).phone_folders().unwrap(), [folder]);
    }
}
