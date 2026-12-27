use super::*;
use git2::{Repository, Status};
// Restrict the revision grammar to operands before Git's path separator.
// A leading parent traversal must always go through path resolution.
fn revision(word: &str) -> bool {
    static REV: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^(?:[a-zA-Z0-9_][a-zA-Z0-9_/-]*)?(?:@\{u\}|[~^][0-9]*)*(?:\.{2,3}[a-zA-Z0-9_][a-zA-Z0-9_/-]*(?:@\{u\}|[~^][0-9]*)*)?$").unwrap()
    });
    !word.is_empty()
        && !word.starts_with(['/', '~', '^'])
        && !word.contains("../")
        && !word.contains("/.")
        && (word == "HEAD"
            || word.contains(['~', '^'])
            || word.contains("..")
            || word.contains("@{u}"))
        && REV.is_match(word)
}
fn standard_lfs_filter(key: &str, value: &str) -> bool {
    matches!(
        (key, value),
        ("filter.lfs.clean", "git-lfs clean -- %f")
            | ("filter.lfs.smudge", "git-lfs smudge -- %f")
            | ("filter.lfs.process", "git-lfs filter-process")
    )
}

fn plain_push(
    repo: &Repository,
    config: &git2::Config,
    args: &[String],
) -> Result<bool, git2::Error> {
    let operands = match args {
        [flag, tail @ ..] if matches!(flag.as_str(), "-u" | "--set-upstream") => tail,
        _ => args,
    };
    let head = repo.find_reference("HEAD")?;
    let current = head
        .symbolic_target()?
        .and_then(|name| name.strip_prefix("refs/heads/"));
    let (explicit, name) = match operands {
        [] if args.is_empty() => (None, current),
        [remote, branch] => (
            Some(remote.as_str()),
            if branch == "HEAD" {
                current
            } else {
                Some(branch.as_str())
            },
        ),
        _ => return Ok(false),
    };
    let Some(name) = name else {
        return Ok(false);
    };
    let reference = format!("refs/heads/{name}");
    if name.starts_with(['-', '+'])
        || name.starts_with("refs/")
        || !git2::Reference::is_valid_name(&reference)
        || !matches!(repo.find_reference(&format!("refs/tags/{name}")),Err(e) if e.code()==git2::ErrorCode::NotFound)
    {
        return Ok(false);
    }
    let branch = repo.find_reference(&reference)?;
    if branch.target().is_none() {
        return Ok(false);
    }
    branch.peel_to_commit()?;
    let upstream = config.get_string(&format!("branch.{name}.remote")).ok();
    let Some(remote) = explicit.or(upstream.as_deref()) else {
        return Ok(false);
    };
    if remote.is_empty()
        || remote.starts_with('-')
        || !remote
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Ok(false);
    }
    let url = config.get_string(&format!("remote.{remote}.url"))?;
    if !url.starts_with("https://") && !ssh_remote(&url) {
        return Ok(false);
    }
    let default = match config.get_string("push.default") {
        Ok(v) => v,
        Err(e) if e.code() == git2::ErrorCode::NotFound => "simple".into(),
        Err(e) => return Err(e),
    };
    let merge = config.get_string(&format!("branch.{name}.merge")).ok();
    let same = upstream.as_deref() == Some(remote) && merge.as_deref() == Some(&reference);
    Ok(match default.as_str() {
        "simple" => same || explicit.is_some() && merge.is_none(),
        "current" => explicit.is_some() || same,
        "upstream" | "tracking" => same,
        _ => false,
    })
}

fn ssh_remote(url: &str) -> bool {
    if url.starts_with("ssh://") {
        return true;
    }
    // Restrict scp syntax to a literal [user@]host:path. Exclude drive
    // letters, URL schemes and Git's helper::address syntax.
    static SCP: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"^(?:[A-Za-z0-9_][A-Za-z0-9_.-]*@)?[A-Za-z0-9][A-Za-z0-9.-]*:[A-Za-z0-9_./~-]+$",
        )
        .unwrap()
    });
    url.as_bytes().get(1) != Some(&b':') && !url.contains("://") && SCP.is_match(url)
}

// Check every entry, including lower-priority values. Git can combine
// multiple values for a key across configuration levels.
fn fetch_setting(key: &str, value: &str) -> bool {
    if standard_lfs_filter(key, value)
        || matches!(
            key,
            "filter.lfs.required"
                | "user.name"
                | "user.email"
                | "user.signingkey"
                | "user.useconfigonly"
                | "init.defaultbranch"
                | "core.repositoryformatversion"
                | "core.filemode"
                | "core.bare"
                | "core.logallrefupdates"
                | "core.ignorecase"
                | "core.precomposeunicode"
                | "core.symlinks"
                | "core.autocrlf"
                | "core.eol"
                | "core.safecrlf"
                | "core.quotepath"
                | "core.abbrev"
        )
        || key.starts_with("color.")
    {
        return true;
    }
    let Some((section, field)) = key.rsplit_once('.') else {
        return false;
    };
    if section.starts_with("branch.") {
        return matches!(field, "merge" | "rebase")
            || field == "remote"
                && !value.is_empty()
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    }
    let Some(remote) = section
        .strip_prefix("remote.")
        .filter(|name| !name.is_empty())
    else {
        return false;
    };
    match field {
        "url" => value.starts_with("https://") || ssh_remote(value),
        "fetch" => {
            let Some((source, destination)) = value.split_once(':') else {
                return false;
            };
            // A leading + permits forced updates. Only this remote's
            // tracking namespace may be the target of an implicit fetch.
            !remote.contains('*')
                && !source.starts_with('^')
                && source.contains('*') == destination.contains('*')
                && destination.starts_with(&format!("refs/remotes/{remote}/"))
                && git2::Reference::normalize_name(
                    destination,
                    git2::ReferenceFormat::REFSPEC_PATTERN,
                )
                .is_ok_and(|normalized| normalized == destination)
        }
        _ => false,
    }
}

impl Scan<'_> {
    // Build the levels per request. libgit2's default search paths belong
    // to the desktop process and are shared by all sessions.
    // Standalone libgit2 config levels have no repository for includeIf.
    // Resolve literal paths relative to their declaring file and inspect
    // matching identity files without changing process-wide Git settings.
    fn conditional_config(
        &mut self,
        s: &State,
        context: (&Repository, bool),
        file: &Path,
        condition: &str,
        value: &str,
        depth: usize,
    ) -> Option<()> {
        if depth > 10 || !self.spend(depth) {
            return None;
        }
        let (repo, local) = context;
        let parent = file.parent()?;
        let expand = |v: &str| -> Option<PathBuf> {
            if let Some(tail) = v.strip_prefix("~/") {
                Some(Path::new(s.env.get("HOME")?).join(tail))
            } else if let Some(tail) = v.strip_prefix("./") {
                Some(dunce::canonicalize(parent).ok()?.join(tail))
            } else if v.is_empty() || v.starts_with(['~', '%']) {
                None
            } else {
                Some(parent.join(v))
            }
        };
        // A nonmatch on the canonical gitdir alone is inconclusive. Git
        // also tests logical paths, including PWD and symlinked home paths.
        // Inspect both outcomes unless a literal suffix excludes every spelling.
        if let Some(suffix) = condition.strip_prefix("gitdir:**/").filter(|v| {
            v.ends_with("/.git")
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
        }) {
            if !repo.path().ends_with(suffix)
                && !s.cwd.join(".git").ends_with(suffix)
                && s.env
                    .get("PWD")
                    .is_none_or(|pwd| !Path::new(pwd).join(".git").ends_with(suffix))
                && repo.workdir() == Some(s.cwd.as_path())
            {
                return Some(());
            }
        } else if ![
            "gitdir:",
            "gitdir/i:",
            "onbranch:",
            "hasconfig:remote.*.url:",
        ]
        .iter()
        .any(|prefix| condition.starts_with(prefix))
        {
            return None;
        }
        let path = expand(value)?;
        self.body(&path)?;
        let config = git2::Config::open(&path).ok()?;
        let mut entries = config.entries(None).ok()?;
        while let Some(entry) = entries.next() {
            let entry = entry.ok()?;
            let key = entry.name().ok()?;
            if let Some(cond) = key
                .strip_prefix("includeif.")
                .and_then(|v| v.strip_suffix(".path"))
            {
                if entry.include_depth() != 0 || !entry.has_value() {
                    return None;
                }
                self.conditional_config(s, context, &path, cond, entry.value().ok()?, depth + 1)?;
            } else if !matches!(
                key,
                "user.name"
                    | "user.email"
                    | "user.signingkey"
                    | "user.useconfigonly"
                    | "init.defaultbranch"
                    | "core.autocrlf"
                    | "core.ignorecase"
                    | "core.precomposeunicode"
            ) && !key.starts_with("color.")
                && !(local && matches!(key, "push.default" | "credential.helper"))
            {
                return None;
            }
        }
        Some(())
    }
    fn git_config(
        &mut self,
        s: &State,
        repo: &Repository,
        local: bool,
    ) -> Result<git2::Config, git2::Error> {
        use git2::{Config, ConfigLevel};
        let mut config = Config::new()?;
        let home = s
            .env
            .get("HOME")
            .or_else(|| s.env.get("USERPROFILE"))
            .map(PathBuf::from);
        let xdg = s
            .env
            .get("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|p| p.join(".config")));
        let system = if s.env.get("GIT_CONFIG_NOSYSTEM").is_some_and(|v| v == "1") {
            None
        } else {
            Config::find_system().ok()
        };
        // An explicit global file replaces both user-level locations.
        let (xdg, global) = match s.env.get("GIT_CONFIG_GLOBAL") {
            Some(file) => {
                if !Path::new(file).is_absolute() {
                    self.opaque("relative Git global configuration");
                }
                (None, Some(PathBuf::from(file)))
            }
            None => (
                xdg.map(|p| p.join("git/config")),
                home.map(|p| p.join(".gitconfig")),
            ),
        };
        for (level, file) in [
            (ConfigLevel::System, system),
            (ConfigLevel::XDG, xdg),
            (ConfigLevel::Global, global),
            (ConfigLevel::Local, Some(repo.commondir().join("config"))),
        ] {
            let Some(file) = file else { continue };
            let path = s.cwd.join(file);
            self.depend(&path);
            self.hash
                .update(format!("{level:?} {path:?} {:?}", fs::read_link(&path)));
            match path.try_exists() {
                Ok(true) => {
                    config.add_file(&path, level, false)?;
                    let level_config = config.open_level(level)?;
                    let mut entries = level_config.entries(None)?;
                    let mut origins = vec![path.clone()];
                    while let Some(entry) = entries.next() {
                        let entry = entry?;
                        if entry.name()? == "include.path" {
                            let depth = entry.include_depth() as usize;
                            origins.truncate(depth + 1);
                            let Some(parent) = origins.get(depth).and_then(|p| p.parent()) else {
                                self.opaque("unknown include origin");
                                continue;
                            };
                            if !entry.has_value() {
                                self.opaque("missing include path");
                                continue;
                            }
                            let value = entry.value()?;
                            if value.is_empty() || value.starts_with(['~', '%']) {
                                self.opaque("dynamic Git include");
                                continue;
                            }
                            let include = parent.join(value);
                            let start = self.report.effects.len();
                            let resolved = self.path(s, Read, &include);
                            self.report.effects.truncate(start);
                            self.depend(&resolved);
                            origins.push(include);
                        }
                        if let Some(condition) = entry
                            .name()?
                            .strip_prefix("includeif.")
                            .and_then(|v| v.strip_suffix(".path"))
                        {
                            if entry.include_depth() != 0
                                || !entry.has_value()
                                || entry
                                    .value()
                                    .ok()
                                    .and_then(|value| {
                                        self.conditional_config(
                                            s,
                                            (repo, local),
                                            &path,
                                            condition,
                                            value,
                                            1,
                                        )
                                    })
                                    .is_none()
                            {
                                self.opaque("unresolved or executable Git include");
                            }
                        }
                    }
                }
                Ok(false) if !path.is_symlink() => {}
                _ => self.opaque("inaccessible Git configuration"),
            }
        }
        Ok(config)
    }
    // Relative PATH entries and package managers' injected bin directories
    // can redirect Git's child programs away from the verified host tool.
    fn verified_git_helper(&mut self, s: &State, root: &Path, name: &str) -> bool {
        !s.package_script
            && (matches!(self.host.lookup, Lookup::Session { .. }) || self.supplied(name))
            && self.on_path(s, root, name)
    }

    fn git_input(&mut self, s: &State, repo: &Repository, root: &Path, name: &str) -> bool {
        let path = root.join(name);
        self.depend(&path);
        let present = match fs::symlink_metadata(&path) {
            Ok(_) => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return true,
        };
        let indexed = repo.index().map_or(true, |index| {
            index
                .iter()
                .any(|entry| entry.path.eq_ignore_ascii_case(name.as_bytes()))
        });
        let committed = match repo.head() {
            Err(e) if e.code() == git2::ErrorCode::UnbornBranch => false,
            Ok(head) => head
                .peel_to_tree()
                .map_or(true, |tree| tree.get_name(name).is_some()),
            Err(_) => true,
        };
        if present || indexed || committed {
            self.path(s, Read, &path);
            return true;
        }
        false
    }
    fn protected_diff(&mut self, diff: git2::Diff<'_>) -> bool {
        for delta in diff.deltas() {
            for file in [delta.old_file(), delta.new_file()] {
                let Some(path) = file.path() else {
                    return true;
                };
                self.hash.update(path.as_os_str().as_encoded_bytes());
                if path.to_str().is_none() || protected_path(path) {
                    return true;
                }
            }
        }
        false
    }

    // Check both sides of each patch. Deleted files need not exist in
    // either the working directory or the current index.
    fn protected_history(
        &mut self,
        repo: &Repository,
        op: &str,
        args: &[String],
    ) -> Result<bool, git2::Error> {
        let mut revisions = Vec::new();
        let mut cached = false;
        let mut limit = None;
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            let v = arg.as_str();
            if v == "--" {
                if op == "log" && limit.is_some() {
                    return Ok(true);
                }
                break;
            }
            if op == "log" && v == "-n" {
                limit = it.next().and_then(|n| n.parse::<usize>().ok());
                continue;
            }
            if v == "--output" {
                it.next();
                continue;
            }
            if let Some(flag) = v.strip_prefix('-') {
                cached |= matches!(v, "--cached" | "--staged");
                if op == "log" {
                    if let Ok(n) = flag.parse::<usize>() {
                        limit = Some(n);
                    } else if !matches!(v, "--patch" | "-p" | "--oneline" | "--stat") {
                        return Ok(true);
                    }
                }
                continue;
            }
            if let Some((left, right)) = v.split_once("..") {
                if op != "diff" || !revisions.is_empty() {
                    return Ok(true);
                }
                let resolve = |rev: &str| {
                    repo.revparse_single(if rev.is_empty() { "HEAD" } else { rev })?
                        .peel_to_commit()
                };
                let triple = right.starts_with('.');
                let right = resolve(right.strip_prefix('.').unwrap_or(right))?;
                let left = resolve(left)?;
                let base = if triple {
                    repo.find_commit(repo.merge_base(left.id(), right.id())?)?
                } else {
                    left
                };
                revisions.extend([base, right]);
            } else if let Ok(obj) = repo.revparse_single(v) {
                revisions.push(obj.peel_to_commit()?);
            } else if op == "log" {
                return Ok(true);
            }
        }
        let head = match repo.head() {
            Ok(h) => Some(h.peel_to_commit()?),
            Err(e) if e.code() == git2::ErrorCode::UnbornBranch => None,
            Err(e) => return Err(e),
        };
        if op == "diff" {
            let mut options = crate::git::read_diff_options();
            let diff = match revisions.as_slice() {
                [a, b] if !cached => {
                    repo.diff_tree_to_tree(Some(&a.tree()?), Some(&b.tree()?), None)?
                }
                [] | [_] if cached => {
                    let base = revisions
                        .first()
                        .or(head.as_ref())
                        .map(|c| c.tree())
                        .transpose()?;
                    repo.diff_tree_to_index(base.as_ref(), None, None)?
                }
                [a] => {
                    repo.diff_tree_to_workdir_with_index(Some(&a.tree()?), Some(&mut options))?
                }
                [] => repo.diff_index_to_workdir(None, Some(&mut options))?,
                _ => return Ok(true),
            };
            return Ok(self.protected_diff(diff));
        }
        if revisions.is_empty() {
            revisions.extend(head);
        }
        if op == "log" {
            if revisions.len() != 1 {
                return Ok(!revisions.is_empty());
            }
            let mut walk = repo.revwalk()?;
            walk.push(revisions[0].id())?;
            revisions.clear();
            for id in walk.take(limit.unwrap_or(2049).min(2049)) {
                if revisions.len() == 2048 {
                    return Ok(true);
                }
                revisions.push(repo.find_commit(id?)?);
            }
        }
        for commit in revisions {
            self.hash.update(commit.id().as_bytes());
            let tree = commit.tree()?;
            for i in 0..commit.parent_count().max(1) {
                let old = if commit.parent_count() == 0 {
                    None
                } else {
                    Some(commit.parent(i)?.tree()?)
                };
                if self.protected_diff(repo.diff_tree_to_tree(old.as_ref(), Some(&tree), None)?) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    // gh discovers remotes and reads configuration for every repository query.
    // Branch selection also reads HEAD and the configured push destination.
    pub(super) fn github_metadata(&mut self, s: &State, d: usize) {
        self.git_command(s, &["remote".into(), "-v".into()], d, true);
    }

    pub(super) fn git(&mut self, s: &State, args: &[String], d: usize) {
        self.git_command(s, args, d, false);
    }

    fn git_command(&mut self, s: &State, args: &[String], d: usize, github_metadata: bool) {
        let mut child = s.clone();
        if s.env.iter().any(|(k, v)| {
            k.to_ascii_uppercase().starts_with("GIT_")
                && k != "GIT_CONFIG_GLOBAL"
                && !(k == "GIT_CONFIG_NOSYSTEM" && v == "1")
        }) {
            self.opaque("inherited Git execution or repository override")
        }
        let mut it = args.iter();
        let mut aliases = BTreeMap::new();
        let op = loop {
            match it.next().map(String::as_str) {
                Some("-C") => {
                    if let Some(dir) = it.next() {
                        child.cwd = self.path(&child, Read, dir);
                        if !child.cwd.is_dir() {
                            self.opaque("missing repository cwd")
                        }
                    } else {
                        self.unknown("missing option value")
                    }
                }
                Some("--git-dir" | "--work-tree" | "--namespace" | "--config-env") => {
                    self.opaque("alternate Git context");
                    if let Some(value) = it.next() {
                        self.path(&child, Read, value);
                    }
                }
                Some(x)
                    if x.starts_with("--git-dir=")
                        || x.starts_with("--work-tree=")
                        || x.starts_with("--config-env=") =>
                {
                    self.opaque("alternate Git context")
                }
                Some("-c") => {
                    if let Some((key, value)) = it.next().and_then(|v| v.split_once('=')) {
                        if let Some(alias) = key.strip_prefix("alias.") {
                            aliases.insert(alias, value.to_owned());
                        } else {
                            self.opaque("git configuration override")
                        }
                    } else {
                        self.unknown("missing option value")
                    }
                }
                Some("--no-pager" | "--no-optional-locks") => {}
                Some(x) if x.starts_with('-') => self.option(&child, x),
                Some(x) => break x,
                None => {
                    self.unknown("missing git operation");
                    return;
                }
            }
        };
        let rest = it.as_slice();
        self.report.commands.push(format!(
            "git {} {}",
            shell_words::quote(op),
            shell_words::join(rest)
        ));
        match op {
            "lfs" | "subtree" if rest.iter().any(|a| a == "push") => {
                self.effect(Network);
                self.effect(Publish)
            }
            "send-email" | "push" => {
                if op == "push" {
                    self.record_effect(Publish);
                } else {
                    self.effect(Publish);
                }
                self.effect(Network)
            }
            "fetch" | "pull" | "clone" | "ls-remote" => self.effect(Network),
            "credential" | "credential-store" => self.effect(Secret),
            "config" => self.effect(Security),
            "clean" | "reset" => self.effect(Bulk),
            _ => {}
        }
        // Git discovery tests each ancestor for a bare repository before
        // consulting a repository farther up the tree.
        for dir in child.cwd.ancestors() {
            for name in ["HEAD", "config", "objects", "refs"] {
                let path = dir.join(name);
                self.depend(&path);
                if let Ok(real) = dunce::canonicalize(&path) {
                    self.depend(&real);
                }
            }
        }
        let Ok(repo) = Repository::discover(&child.cwd) else {
            self.opaque("repository unavailable");
            return;
        };
        let Some(root) = repo.workdir() else {
            self.opaque("bare repository");
            return;
        };
        // A target tree or patch can introduce or replace configuration
        // even when the index and worktree are clean.
        let unbounded = match op {
            "checkout" => !matches!(rest,[flag,_] if flag=="-b"),
            "switch" => !matches!(rest,[flag,_] if flag=="-c"),
            "stash" => !matches!(
                rest.first().map(String::as_str),
                None | Some(
                    "push"
                        | "save"
                        | "list"
                        | "show"
                        | "-m"
                        | "--message"
                        | "-u"
                        | "--include-untracked"
                )
            ),
            "reset" | "clean" | "merge" | "pull" | "rebase" | "cherry-pick" | "revert"
            | "apply" | "am" => true,
            _ => false,
        };
        if unbounded && self.agent_config(root, true) {
            self.effect(Security)
        }
        let Ok(config) = self.git_config(
            &child,
            &repo,
            github_metadata
                || matches!(
                    op,
                    "status" | "diff" | "show" | "log" | "add" | "ls-files" | "rev-parse"
                ),
        ) else {
            self.opaque("missing git configuration");
            return;
        };
        let Ok(entries) = config.entries(None) else {
            self.opaque("invalid git configuration");
            return;
        };
        let signs = matches!(
            op,
            "commit" | "merge" | "rebase" | "cherry-pick" | "revert" | "am" | "commit-tree" | "tag"
        ) && (config
            .get_bool(if op == "tag" {
                "tag.gpgsign"
            } else {
                "commit.gpgsign"
            })
            .unwrap_or(false)
            || rest.iter().any(|v| {
                v.starts_with("-S")
                    || v.starts_with("--gpg-sign")
                    || op == "tag" && matches!(v.as_str(), "-s" | "--sign")
            }));
        let verifies = matches!(op, "verify-tag" | "verify-commit")
            || matches!(
                op,
                "log" | "show" | "reflog" | "rev-list" | "shortlog" | "stash"
            ) && (config.get_bool("log.showsignature").unwrap_or(false)
                || rest
                    .iter()
                    .any(|v| v == "--show-signature" || v.contains("%G"))
                || config
                    .get_string("format.pretty")
                    .is_ok_and(|v| v.contains("%G")))
            || rest.iter().any(|v| {
                matches!(v.as_str(), "--verify-signatures" | "--verify" | "-v")
                    && matches!(op, "tag" | "merge" | "pull")
            });
        let ssh_key = signs
            && config
                .get_string("gpg.format")
                .is_ok_and(|v| v.eq_ignore_ascii_case("ssh"))
            && config.get_string("user.signingkey").is_err();
        // A historical gitlink can select a child repository even when
        // neither the current index nor HEAD names a submodule.
        let shows_diff = matches!(
            op,
            "log"
                | "show"
                | "diff"
                | "diff-tree"
                | "diff-files"
                | "diff-index"
                | "format-patch"
                | "whatchanged"
                | "stash"
                | "commit"
                | "reflog"
        ) || op == "status"
            && rest
                .iter()
                .any(|arg| matches!(arg.as_str(), "-v" | "-vv" | "--verbose"));
        if rest
            .iter()
            .take_while(|arg| *arg != "--")
            .any(|arg| arg == "--submodule" || arg.starts_with("--submodule="))
        {
            self.opaque("explicit submodule diff");
        }
        let smudges = matches!(op, "checkout" | "switch" | "stash" | "restore");
        let mut lfs = false;
        let mut download = false;
        let mut custom_lfs = false;
        let fetch = op == "fetch" && rest.is_empty();
        let push = op == "push";
        if push && !plain_push(&repo, &config, rest).unwrap_or(false) {
            self.opaque("unverified push branch or destination");
        }
        let mut uses_ssh = false;
        let mut custom_transport = s.env.keys().any(|key| {
            matches!(
                key.to_ascii_uppercase().as_str(),
                "SSH_ASKPASS"
                    | "SSH_ASKPASS_REQUIRE"
                    | "GIT_ASKPASS"
                    | "GIT_SSH"
                    | "GIT_SSH_COMMAND"
                    | "GIT_SSH_VARIANT"
            )
        });
        if entries
            .for_each(|e| {
                self.hash.update(e.name_bytes());
                // Both value accessors panic on Git's implicit boolean true.
                self.hash.update([u8::from(e.has_value())]);
                let bytes = if e.has_value() {
                    e.value_bytes()
                } else {
                    if op == "fetch" {
                        self.opaque("valueless Git configuration");
                    }
                    b"true"
                };
                self.hash.update(bytes);
                let value = std::str::from_utf8(bytes);
                let key = e.name().unwrap_or_default();
                if shows_diff && key == "diff.submodule" && value != Ok("short")
                    || matches!(op, "status" | "commit") && key == "status.submodulesummary"
                {
                    self.opaque("configured submodule diff");
                }
                if key.starts_with("hook.")
                    || key == "core.hookspath"
                        && value.map_or(true, |v| v.starts_with(['~', '%']) || v.is_empty())
                {
                    self.opaque("unresolved Git hook configuration");
                }
                if key == "include.path" && value.is_ok_and(|v| v.starts_with('~')) {
                    self.opaque("environment-dependent Git include")
                }
                custom_lfs |= key.starts_with("lfs.") || key.ends_with(".lfsurl");
                if key.starts_with("remote.") && key.ends_with(".url") {
                    if value.is_ok_and(ssh_remote) {
                        uses_ssh = true;
                    } else if !value.is_ok_and(|url| url.starts_with("https://")) {
                        custom_transport = true;
                    }
                }
                custom_transport |=
                    matches!(key, "core.askpass" | "core.sshcommand" | "ssh.variant")
                        || key.starts_with("url.")
                        || key.starts_with("credential.")
                        || key.starts_with("http.")
                        || key.starts_with("remote.")
                            && (key.ends_with(".vcs")
                                || key.ends_with(".uploadpack")
                                || key.ends_with(".lfsurl"));
                if (push || op == "fetch")
                    && !key.starts_with("includeif.")
                    && !(push && key == "push.default")
                    && !fetch_setting(key, value.unwrap_or_default())
                {
                    self.opaque(if key == "core.alternaterefscommand" {
                        "Git alternate refs command"
                    } else {
                        "unverified Git fetch configuration"
                    });
                }
                let filter = key.starts_with("filter.")
                    && (key.ends_with(".clean")
                        || key.ends_with(".process")
                        || key.ends_with(".smudge") && smudges)
                    && matches!(
                        op,
                        "commit"
                            | "add"
                            | "diff"
                            | "status"
                            | "stash"
                            | "checkout"
                            | "switch"
                            | "restore"
                    );
                let driver = matches!(op, "diff" | "log" | "show" | "blame")
                    && (key == "diff.external"
                        || key.starts_with("diff.")
                            && (key.ends_with(".command") || key.ends_with(".textconv")));
                let signing =
                    (signs || verifies) && key.starts_with("gpg.") && key.ends_with(".program")
                        || ssh_key && key.eq_ignore_ascii_case("gpg.ssh.defaultkeycommand");
                if filter || driver || signing {
                    if let Ok(line) = value {
                        if standard_lfs_filter(key, line) {
                            // Only the smudge direction can fetch missing objects.
                            lfs = true;
                            download |= smudges && key != "filter.lfs.clean";
                            return;
                        }
                        let mut nested = child.clone();
                        nested.cwd = root.into();
                        nested.globs = None;
                        nested.shell = Shell::Posix;
                        self.text(&mut nested, line, d + 1)
                    }
                    if !signing || value.is_err() {
                        self.opaque("Git execution configuration")
                    }
                }
                if matches!(
                    key,
                    "core.fsmonitor" | "core.worktree" | "extensions.worktreeconfig"
                ) || key == "core.sshcommand" && matches!(op, "push" | "pull" | "fetch")
                {
                    self.opaque("Git execution configuration")
                }
            })
            .is_err()
        {
            self.opaque("incomplete git configuration")
        }
        if (fetch || push || download) && uses_ssh && !self.verified_git_helper(&child, root, "ssh")
        {
            self.opaque("unverified ssh lookup");
        }
        if (fetch || push || download) && custom_transport {
            self.opaque("unmodeled Git transport");
        }
        // Even history queries can run a child Git for submodule diffs.
        // These forms stay in the superproject. Their normal checks still apply.
        let superproject_only = match op {
            "rev-parse" => true,
            "branch" => rest.iter().all(|arg| {
                matches!(
                    arg.as_str(),
                    "--list" | "-a" | "-r" | "--show-current" | "-v" | "-vv"
                )
            }),
            "tag" => {
                rest.is_empty()
                    || matches!(rest, [flag] if matches!(flag.as_str(), "-l" | "--list"))
            }
            "remote" => matches!(rest, [flag] if flag == "-v"),
            "config" => matches!(rest, [flag, key] if flag == "--get" && !key.starts_with('-')),
            _ => false,
        };
        if !superproject_only
            && (self.git_input(&child, &repo, root, ".gitmodules")
                || repo.index().map_or(true, |index| {
                    index.iter().any(|entry| entry.mode == 0o160000)
                })
                || [repo.path(), repo.commondir()].iter().any(|dir| {
                    match fs::symlink_metadata(dir.join("modules")) {
                        Ok(_) => true,
                        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
                    }
                }))
        {
            self.opaque("Git operation with submodules");
        }
        if lfs {
            if !self.verified_git_helper(&child, root, "git-lfs") {
                self.opaque("unverified git-lfs lookup");
            }
            if self.git_input(&child, &repo, root, ".lfsconfig") || custom_lfs {
                self.opaque("custom Git LFS configuration");
            }
            if download {
                self.effect(Network);
            }
        }
        let alias = aliases
            .remove(op)
            .or_else(|| config.get_string(&format!("alias.{op}")).ok());
        if op == "blame" && !matches!(rest,[file] if !file.starts_with('-') && !file.contains(':'))
        {
            self.opaque("unsupported blame arguments");
        }
        if !fetch
            && !github_metadata
            && !matches!(
                op,
                "commit"
                    | "add"
                    | "push"
                    | "blame"
                    | "status"
                    | "diff"
                    | "log"
                    | "show"
                    | "ls-files"
                    | "branch"
                    | "switch"
                    | "checkout"
                    | "rev-parse"
                    | "stash"
                    | "mv"
                    | "rm"
                    | "restore"
            )
        {
            // git --list-cmds=builtins (Git 2.56.1). Built-ins win even
            // when the effect profile does not model their options.
            if include_str!("git-builtins.txt")
                .lines()
                .any(|name| name == op)
            {
                self.unknown("unknown git operation");
                return;
            }
            if let Some(alias) = alias {
                if let Some(line) = alias.strip_prefix('!') {
                    child.cwd = root.into();
                    child.globs = None;
                    child.shell = Shell::Posix;
                    if !rest.is_empty() {
                        self.opaque("shell alias arguments")
                    }
                    self.text(&mut child, line, d + 1)
                } else if let Ok(mut expanded) = shell_words::split(&alias) {
                    expanded.insert(0, "git".into());
                    expanded.extend_from_slice(rest);
                    self.command(&mut child, &expanded, d + 1)
                } else {
                    self.opaque("invalid git alias")
                }
            } else {
                self.unknown("unknown git operation")
            }
            return;
        }
        let commit = op == "commit";
        let add = op == "add";
        let checkout = matches!(op, "checkout" | "switch");
        let stash =
            op == "stash" && !matches!(rest.first().map(String::as_str), Some("list" | "show"));
        let file_op = matches!(op, "mv" | "rm" | "restore");
        let mut cached = false;
        let mut include_untracked = false;
        let mut branch_write = false;
        if checkout
            && !matches!(
                (op, rest.first().map(String::as_str)),
                ("checkout", Some("-b")) | ("switch", Some("-c"))
            )
        {
            self.unknown("unsupported checkout form")
        }
        if op == "stash" && unbounded {
            self.unknown("unsupported stash form")
        }
        let mut specs = vec![];
        let mut options = true;
        let mut all = false;
        let mut update_only = false;
        let mut force_add = false;
        let mut editor = commit;
        let mut summary = false;
        let mut explicit_patch = false;
        let mut it = rest.iter();
        while let Some(x) = it.next() {
            if options && x == "--" {
                options = false;
                continue;
            }
            if options && x.starts_with('-') {
                summary |= matches!(x.as_str(), "--stat" | "--name-only" | "--name-status");
                explicit_patch |= matches!(x.as_str(), "-p" | "--patch");
                match (op, x.as_str()) {
                    ("remote", "-v") if github_metadata => {}
                    ("log", "-n") => {
                        if it.next().is_none_or(|n| n.parse::<u32>().is_err()) {
                            self.opaque("invalid log count");
                        }
                    }
                    ("log", "-S" | "--grep") => {
                        if it.next().is_none() {
                            self.unknown("missing log pattern")
                        }
                    }
                    ("log", _) if x.starts_with("-S") || x.starts_with("--grep=") => {}
                    ("log" | "show", "--show-signature") => {}
                    ("stash", "-u" | "--include-untracked") => include_untracked = true,
                    ("rm" | "mv", "-f" | "--force")
                    | ("restore", "--staged" | "--worktree" | "-S" | "-W") => {}
                    ("rm", "--cached") => cached = true,
                    ("rm", "-r" | "-q" | "--quiet") => {}
                    ("checkout", "-b") | ("switch", "-c") => branch_write = true,
                    ("branch", "--list" | "-a" | "-r" | "--show-current" | "-v" | "-vv") => {}
                    (
                        "rev-parse",
                        "--show-toplevel"
                        | "--is-inside-work-tree"
                        | "--git-dir"
                        | "--short"
                        | "--verify"
                        | "--abbrev-ref"
                        | "--symbolic-full-name",
                    ) => {}
                    ("show" | "log", "--stat") => {}
                    ("log" | "show", _) if x.starts_with("--format=") => {}
                    ("stash", "-m" | "--message") => {
                        if it.next().is_none() {
                            self.unknown("stash message")
                        }
                    }

                    ("add", "-u" | "--update") => {
                        update_only = true;
                        all = true;
                    }
                    ("add", "-f" | "--force") => force_add = true,
                    ("commit", "-a" | "--all") | ("add", "--all" | "-A") => {
                        update_only = false;
                        all = true
                    }
                    ("commit", "-m" | "--message" | "-am") => {
                        editor = false;
                        all |= x == "-am";
                        if it.next().is_none() {
                            self.unknown("missing option value")
                        }
                    }
                    ("commit", _)
                        if x.starts_with("-m")
                            || x.starts_with("--message=")
                            || x.starts_with("-am") =>
                    {
                        editor = false;
                        all |= x.starts_with("-am")
                    }
                    ("commit", "--no-edit") => editor = false,
                    ("commit", "--edit" | "-e") => self.opaque("explicit commit editor"),
                    ("commit", "-S" | "--gpg-sign" | "--amend" | "--no-verify")
                    | ("push", "-u" | "--set-upstream")
                    | ("status", "-sb" | "--short" | "-s" | "--porcelain")
                    | ("diff", "--cached" | "--stat" | "--staged") => {}
                    (
                        "log",
                        "--oneline" | "--decorate" | "--graph" | "--all" | "--reverse"
                        | "--no-merges",
                    )
                    | (
                        "diff" | "log" | "show",
                        "--name-only" | "--name-status" | "--patch" | "-p" | "--no-color"
                        | "--shortstat",
                    ) => {}
                    ("log", _) if x.len() > 1 && x[1..].bytes().all(|b| b.is_ascii_digit()) => {}
                    ("diff" | "log", _) if x.starts_with("--output=") => {
                        self.path(&child, Write, &x[9..]);
                    }
                    ("diff" | "log", "--output") => {
                        if let Some(p) = it.next() {
                            self.path(&child, Write, p);
                        } else {
                            self.unknown("missing option value")
                        }
                    }
                    _ => self.option(&child, x),
                }
            } else if push {
                if x.is_empty()
                    || x.starts_with(['/', '-'])
                    || x.contains("..")
                    || !x
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
                {
                    self.opaque("unsupported push operand")
                }
            } else {
                if options
                    && matches!(
                        op,
                        "diff" | "log" | "show" | "rev-parse" | "checkout" | "switch" | "branch"
                    )
                    && revision(x)
                {
                    continue;
                }
                if op == "branch" {
                    branch_write = true
                }
                if op == "stash" && matches!(x.as_str(), "push" | "save" | "list" | "show") {
                    continue;
                }

                if x.contains(['*', '?', '[', ':', '\\']) {
                    self.opaque("complex git pathspec")
                }
                let path = self.path(&child, Read, x);
                if (stash || op == "restore")
                    && (self.agent_config(&path, true)
                        || self.agent_config(&child.cwd.join(x), true))
                {
                    self.effect(Security)
                }
                specs.push(path);
            }
        }
        if file_op {
            if specs.is_empty() || op == "mv" && specs.len() < 2 {
                self.opaque("missing Git file operand")
            }
            if op == "rm" && !cached && rest.iter().any(|a| a == "-r") {
                self.effect(Bulk)
            }
            for (i, p) in specs.iter().enumerate() {
                if cached {
                    continue;
                }
                let kind = match op {
                    "mv" if i + 1 == specs.len() => MoveTo,
                    "mv" => MoveFrom,
                    "rm" => Delete,
                    _ => Write,
                };
                self.path(&child, kind, p);
                if p.is_dir() && kind != MoveTo {
                    self.opaque("recursive Git pathspec")
                }
            }
        }
        if editor {
            if let Ok(line) = config.get_string("core.editor") {
                self.opaque("commit editor");
                self.text(&mut child.clone(), &line, d + 1)
            }
        }
        // Only Git's implicit metadata operands may use the linked
        // checkout's administrative directories. Never extend project roots.
        let linked = repo.is_worktree()
            && dunce::canonicalize(root)
                .ok()
                .is_some_and(|p| self.roots.iter().any(|r| p.starts_with(r)));
        let metadata_start = self.report.effects.len();
        self.git_metadata = true;
        self.path(&child, Read, root);
        let index_start = self.paths.changes.len();
        self.path(
            &child,
            // Status may refresh cached stat data without changing staged content.
            if file_op || add || commit || checkout || stash {
                Write
            } else {
                Read
            },
            repo.path().join("index"),
        );
        if add {
            self.paths
                .ordinary
                .extend(index_start..self.paths.changes.len());
        }
        if lfs {
            self.path(&child, Read, repo.commondir().join("lfs/objects"));
        }
        // Git can substitute objects that libgit2's history walk never sees.
        if matches!(op, "show" | "diff" | "log" | "blame" | "stash") {
            let replacements = repo.commondir().join("refs/replace");
            self.depend(&replacements);
            self.depend(&repo.commondir().join("packed-refs"));
            let loose = match fs::read_dir(replacements) {
                Ok(mut entries) => entries.next().is_some(),
                Err(e) => e.kind() != std::io::ErrorKind::NotFound,
            };
            if loose
                || repo
                    .references_glob("refs/replace/*")
                    .map_or(true, |mut refs| refs.next().is_some())
            {
                self.effect(Secret);
            }
        }
        // A blob selected by object ID is printed even with --stat.
        if op == "show"
            && summary
            && rest
                .iter()
                .take_while(|v| v.as_str() != "--")
                .filter(|v| !v.starts_with('-'))
                .any(|v| {
                    repo.revparse_single(v)
                        .is_ok_and(|obj| obj.peel_to_commit().is_err())
                })
        {
            self.effect(Secret);
        }
        if matches!(op, "show" | "diff" | "log")
            && (explicit_patch || op != "log" && !summary)
            && self.protected_history(&repo, op, rest).unwrap_or(true)
        {
            self.effect(Secret);
        }
        if let Ok(index) = repo.index() {
            for entry in index.iter() {
                self.hash.update(entry.id.as_bytes());
                self.hash.update(entry.path)
            }
        } else {
            self.opaque("invalid index")
        }
        if checkout || stash {
            self.path(&child, Write, root);
        }
        if commit || branch_write || stash || fetch {
            for part in ["refs", "objects"] {
                self.path(&child, Write, repo.commondir().join(part));
            }
            if commit {
                self.path(&child, Execute, root);
            }
        }
        self.git_metadata = false;
        if linked {
            let dirs = [repo.path(), repo.commondir()].map(dunce::canonicalize);
            let owner = self.roots.iter().position(|r| root.starts_with(r));
            for effect in &mut self.report.effects[metadata_start..] {
                if let Some(target) = &mut effect.target {
                    if dirs
                        .iter()
                        .flatten()
                        .any(|dir| target.resolved.parent() == Some(dir.as_path()))
                    {
                        target.project = owner;
                    }
                }
            }
        }
        if add || commit || stash || checkout {
            let mut opts = crate::git::read_status_options();
            // libgit2 can classify an unregistered embedded repository
            // as ignored. Git add can stage that directory as a gitlink.
            let stages_new = add && !update_only;
            if add
                && !all
                && !specs.is_empty()
                && specs.iter().all(|p| p.is_file() && p.starts_with(root))
            {
                opts.disable_pathspec_match(true);
                for p in &specs {
                    if opts.pathspec(p.strip_prefix(root).unwrap()).is_err() {
                        self.opaque("invalid git path");
                        return;
                    }
                }
            }
            opts.include_untracked(add || include_untracked)
                .include_ignored(stages_new)
                .recurse_ignored_dirs(force_add)
                .recurse_untracked_dirs(true)
                .exclude_submodules(true);
            if let Ok(status) = repo.statuses(Some(&mut opts)) {
                for entry in status.iter() {
                    if !self.spend(d) {
                        break;
                    }
                    let Ok(p) = entry.path() else {
                        self.opaque("non-UTF8 git path");
                        continue;
                    };
                    let p = root.join(p);
                    if stages_new
                        && p.is_dir()
                        && !matches!(fs::symlink_metadata(p.join(".git")), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
                    {
                        self.opaque("git add may stage an embedded repository");
                    }
                    if entry.status().contains(Status::IGNORED) && !force_add {
                        continue;
                    }
                    let staged = entry.status().intersects(
                        Status::INDEX_NEW
                            | Status::INDEX_MODIFIED
                            | Status::INDEX_DELETED
                            | Status::INDEX_RENAMED
                            | Status::INDEX_TYPECHANGE,
                    );
                    if stash
                        || checkout
                        || (commit && staged)
                        || (specs.is_empty() && all)
                        || specs.iter().any(|spec| p.starts_with(spec))
                    {
                        self.path(&child, if stash || checkout { Write } else { Read }, p);
                    }
                }
            } else {
                self.opaque("cannot enumerate git changes")
            }
        }
        let hooks = config
            .get_string("core.hookspath")
            .map(|v| root.join(v))
            .unwrap_or_else(|_| repo.commondir().join("hooks"));
        child.cwd = root.into();
        child.globs = None;
        child.shell = Shell::Posix;
        for hook in match op {
            "commit" => &[
                "pre-commit",
                "prepare-commit-msg",
                "commit-msg",
                "post-commit",
                "post-rewrite",
                "reference-transaction",
                "post-index-change",
            ][..],
            "checkout" | "switch" => &[
                "post-checkout",
                "post-index-change",
                "reference-transaction",
            ],
            "fetch" => &["reference-transaction", "pre-auto-gc"],
            "branch" if branch_write => &["reference-transaction"],
            "stash" if stash => &["post-index-change", "reference-transaction"],
            "add" | "status" | "rm" | "mv" | "restore" => &["post-index-change"],
            "push" => &["pre-push"],
            _ => &[],
        } {
            let p = hooks.join(hook);
            if let Some(body) = self.body(&p) {
                if op == "status" {
                    self.opaque("status hook");
                }
                self.path(&child, Execute, p);
                if !body.starts_with("#!/bin/sh\n") && !body.starts_with("#!/bin/bash\n") {
                    self.opaque("unknown hook interpreter")
                }
                self.text(&mut child.clone(), &body, d + 1)
            }
        }
    }
    fn workspace(&mut self, s: &State, selector: &str) -> Option<PathBuf> {
        let root = s
            .cwd
            .ancestors()
            .find(|p| p.join("package.json").is_file())?;
        let body = self.body(&root.join("package.json"))?;
        let pkg: serde_json::Value = serde_json::from_str(&body).ok()?;
        let patterns = pkg["workspaces"]
            .as_array()
            .or_else(|| pkg["workspaces"]["packages"].as_array())?;
        let mut selected = None;
        for pattern in patterns {
            let pattern = pattern.as_str()?;
            if pattern.contains("..") || pattern.contains("**") || Path::new(pattern).is_absolute()
            {
                return None;
            }
            for p in glob::glob(root.join(pattern).to_str()?).ok()? {
                if !self.spend(0) {
                    return None;
                }
                let p = p.ok()?;
                let manifest = p.join("package.json");
                if !manifest.is_file() {
                    continue;
                }
                let body = self.body(&manifest)?;
                let member: serde_json::Value = serde_json::from_str(&body).ok()?;
                if member["name"] == selector || p == root.join(selector) {
                    if selected.is_some() {
                        return None;
                    }
                    selected = Some(p)
                }
            }
        }
        selected
    }
    pub(super) fn package(&mut self, s: &State, name: &str, args: &[String], d: usize) {
        let mut child = s.clone();
        let mut it = args.iter().peekable();
        while let Some(flag) = it.next_if(|x| {
            matches!(
                x.as_str(),
                "--prefix" | "--dir" | "-C" | "--workspace" | "-w" | "workspace"
            )
        }) {
            if let Some(dir) = it.next() {
                let selected = if matches!(flag.as_str(), "--workspace" | "-w" | "workspace") {
                    self.workspace(&child, dir).unwrap_or_else(|| {
                        self.opaque("workspace selection");
                        PathBuf::from(dir)
                    })
                } else {
                    PathBuf::from(dir)
                };
                child.cwd = self.path(&child, Read, selected);
                if !child.cwd.join("package.json").is_file() {
                    self.opaque("unknown workspace")
                }
            } else {
                self.unknown("missing option value")
            }
        }
        let npm_dry = name == "npm" && it.next_if(|x| x.as_str() == "--dry-run").is_some();
        let explicit_script = it
            .next_if(|x| matches!(x.as_str(), "run" | "run-script"))
            .is_some();
        let Some(script) = it.next() else {
            self.unknown("missing package script");
            return;
        };
        if script.starts_with('-') {
            self.option(s, script)
        }
        let npm_publish = name == "npm" && script == "publish" && !explicit_script;
        let mut dry_run = npm_dry;
        let mut options = true;
        for x in it.clone() {
            if x == "--" {
                options = false
            }
            if options && x == "--dry-run" {
                dry_run = true
            }
            if options && matches!(x.as_str(), "--no-dry-run" | "--dry-run=false") {
                dry_run = false
            }
        }
        if name == "npm"
            && !explicit_script
            && !matches!(script.as_str(), "test" | "start" | "stop" | "restart")
            && !(npm_publish && dry_run)
        {
            self.opaque("npm operation is not a package script");
        }
        if name == "npm" && !explicit_script && script == "restart" {
            self.opaque("npm restart can invoke stop and start");
        }
        match script.as_str() {
            "publish" if npm_publish && dry_run => {}
            "login" | "token" => {
                self.effect(Network);
                self.effect(Secret)
            }
            "deprecate" | "dist-tag" | "publish" | "unpublish" | "deploy" => self.effect(Publish),
            "x" | "i" | "cit" | "install-test" | "install" | "ci" | "add" | "update" | "exec"
            | "dlx" => self.effect(Network),
            _ => {}
        }
        let mut forwarded = false;
        let mut files = vec![];
        for x in it {
            if name == "npx" {
                continue;
            }
            if x == "--" {
                forwarded = true;
                continue;
            }
            if forwarded
                && explicit_script
                && name == "npm"
                && !x.starts_with('-')
                && x.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b))
            {
                files.push(x);
                continue;
            }
            if npm_publish && x == "--dry-run" {
                continue;
            }
            if !matches!(x.as_str(), "--" | "--watch=false" | "--runInBand") {
                self.unknown("script argument");
                self.value(s, x);
                if x.contains('/') {
                    self.path(s, Read, x);
                }
            }
        }
        let Some(root) = child
            .cwd
            .ancestors()
            .find(|p| p.join("package.json").is_file())
            .map(Path::to_owned)
        else {
            self.opaque("missing package");
            return;
        };
        child.cwd = root.clone();
        child.shell = if self.host.platform == Platform::Windows {
            Shell::Cmd
        } else {
            Shell::Posix
        };
        self.path(&child, Execute, ".");
        if matches!(
            script.as_str(),
            "install" | "ci" | "i" | "add" | "update" | "cit" | "install-test"
        ) {
            self.opaque("dependency lifecycle scripts");
            self.path(&child, Write, "node_modules");
        }
        let manifest = root.join("package.json");
        self.path(&child, Read, &manifest);
        let Some(pkg) = self
            .body(&manifest)
            .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        else {
            self.opaque("invalid package");
            return;
        };
        if !files.is_empty() {
            if pkg["scripts"][script].as_str() != Some("vitest run") {
                self.opaque("unverified script arguments");
            }
            for file in files {
                self.path(&child, Read, file);
            }
        }
        child.globs = None;
        child.package_script = true;
        if name == "npm" && child.shell == Shell::Posix {
            child.interpreter = Some("/bin/sh".into());
        }
        if s.env
            .keys()
            .any(|k| k.to_ascii_lowercase().starts_with("npm_config_"))
        {
            self.opaque("inherited npm configuration")
        }
        let home = s.env.get("HOME").or_else(|| s.env.get("USERPROFILE"));
        for rc in root
            .ancestors()
            .map(|p| p.join(".npmrc"))
            .chain(home.map(|p| Path::new(p).join(".npmrc")))
        {
            if let Some(config) = self.body(&rc) {
                for line in config.lines().map(str::trim) {
                    if line.is_empty() || line.starts_with(['#', ';']) {
                        continue;
                    }
                    let key = line
                        .split('=')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_ascii_lowercase()
                        .replace('_', "-");
                    if key.starts_with('@') && key.ends_with(":registry")
                        || key.starts_with("//") && key.ends_with(":-authtoken")
                    {
                        continue;
                    }
                    if !matches!(
                        key.as_str(),
                        "fund" | "audit" | "progress" | "loglevel" | "registry"
                    ) {
                        self.opaque("npm script or execution configuration")
                    }
                }
            }
        }
        if name == "npx" {
            let bin = root.join("node_modules/.bin").join(script);
            self.depend(&bin);
            if root != s.cwd
                || self.host.platform == Platform::Windows
                || !shell::project_tool(script)
                || !shell::project_executable(&bin)
                || !dunce::canonicalize(&bin).is_ok_and(|p| p.starts_with(&root))
            {
                self.opaque("unverified package runner");
                self.effect(Downloaded);
                self.effect(Network);
                return;
            }
            self.command(&mut child, args, d + 1);
            return;
        }
        // Package managers can replace their executable or load plugins
        // before selecting a package script.
        let settings: &[&str] = match name {
            "yarn" => &[".yarnrc.yml", ".yarnrc"],
            "pnpm" => &[".pnpmfile.cjs", ".pnpmfile.mjs", "pnpm-workspace.yaml"],
            "bun" => &["bunfig.toml", ".bunfig.toml"],
            _ => &[],
        };
        for dir in s
            .cwd
            .ancestors()
            .chain(root.ancestors())
            .chain(home.map(Path::new))
        {
            for file in settings {
                if self.body(&dir.join(file)).is_some() {
                    self.opaque("package manager execution configuration")
                }
            }
        }
        let steps = if npm_publish {
            [
                "prepublishOnly",
                "prepack",
                "prepare",
                "postpack",
                "publish",
                "postpublish",
            ]
            .map(str::to_owned)
            .to_vec()
        } else {
            vec![
                format!("pre{script}"),
                script.clone(),
                format!("post{script}"),
            ]
        };
        for step in steps {
            if let Some(body) = pkg["scripts"][&step].as_str() {
                self.text(&mut child.clone(), body, d + 1)
            } else if !npm_publish && &step == script {
                self.unknown("unknown script")
            }
        }
    }
}
