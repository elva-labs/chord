//! POSIX pathname expansion. Keep the spelling used by the shell, including
//! leading ./ and optional . and .. entries, until operand resolution.
use super::*;
use regex::Regex;

/// Effective options supplied by the session shell. Modern Bash with
/// globskipdots and ordinary literal fallback uses the default values.
/// Older Bash and some sh implementations also enumerate dot directories.
/// Zsh normally omits both and rejects unmatched patterns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlobOptions {
    pub include_dot_dirs: bool,
    pub dotglob: bool,
    pub nullglob: bool,
    pub failglob: bool,
    pub extglob: bool,
    pub globstar: bool,
}

fn matcher(segment: &str, opts: GlobOptions) -> Option<Regex> {
    let mut chars = segment.chars().peekable();
    let mut re = String::from("(?s)\\A");
    while let Some(c) = chars.next() {
        match c {
            '@' | '+' | '?' | '*' if opts.extglob && chars.peek() == Some(&'(') => {
                chars.next();
                let mut body = String::new();
                loop {
                    match chars.next()? {
                        ')' => break,
                        x if x.is_ascii_alphanumeric() || "._-|".contains(x) => body.push(x),
                        _ => return None,
                    }
                }
                let choices = body
                    .split('|')
                    .map(regex::escape)
                    .collect::<Vec<_>>()
                    .join("|");
                re.push_str(&format!("(?:{choices})"));
                if c != '@' {
                    re.push(c)
                }
            }
            '*' => re.push_str(".*"),
            '?' => re.push('.'),
            '[' => {
                re.push('[');
                if matches!(chars.peek(), Some('!' | '^')) {
                    chars.next();
                    re.push('^')
                }
                loop {
                    match chars.next()? {
                        ']' => break,
                        x if x.is_ascii_alphanumeric() || "._".contains(x) => re.push(x),
                        _ => return None,
                    }
                }
                re.push(']');
            }
            '(' | ')' | '\\' => return None,
            x => re.push_str(&regex::escape(&x.to_string())),
        }
    }
    re.push_str("\\z");
    Regex::new(&re).ok()
}

impl Scan<'_> {
    pub(super) fn glob_setting(&mut self, s: &mut State, name: &str, args: &[String]) {
        let (enable, keys) = match (name, args.split_first()) {
            ("shopt", Some((flag, rest))) if matches!(flag.as_str(), "-s" | "-u") => {
                (flag == "-s", rest)
            }
            ("setopt" | "unsetopt", _) => (name == "setopt", args),
            _ => {
                self.opaque("unsupported shell option change");
                s.globs = None;
                return;
            }
        };
        let Some(mut opts) = s.globs else {
            self.opaque("unknown initial shell options");
            return;
        };
        for key in keys {
            match (name, key.as_str()) {
                ("shopt", "dotglob") => opts.dotglob = enable,
                ("shopt", "globskipdots") => opts.include_dot_dirs = !enable,
                ("shopt", "globstar") => opts.globstar = enable,
                ("shopt", "extglob") => opts.extglob = enable,
                ("shopt", "failglob") => opts.failglob = enable,
                ("shopt", "nullglob") => opts.nullglob = enable,
                ("setopt" | "unsetopt", key) => {
                    match key.to_ascii_lowercase().replace('_', "").as_str() {
                        "globdots" => opts.dotglob = enable,
                        "nullglob" => opts.nullglob = enable,
                        "nomatch" => opts.failglob = enable,
                        _ => {
                            self.opaque("unsupported zsh option");
                            s.globs = None;
                            return;
                        }
                    }
                }
                _ => {
                    self.opaque("unsupported Bash option");
                    s.globs = None;
                    return;
                }
            }
        }
        s.globs = Some(opts)
    }
    pub(super) fn expand(&mut self, s: &State, value: &str) -> Vec<String> {
        self.expand_pattern(s, value, false)
    }
    pub(super) fn expand_read(&mut self, s: &State, value: &str) -> Vec<String> {
        self.expand_pattern(s, value, true)
    }
    fn expand_pattern(&mut self, s: &State, value: &str, fold: bool) -> Vec<String> {
        let opts = s.globs.unwrap_or_else(|| {
            self.opaque("unknown shell glob options");
            GlobOptions {
                dotglob: true,
                include_dot_dirs: true,
                globstar: true,
                ..Default::default()
            }
        });
        if s.env.contains_key("GLOBIGNORE")
            || !value.is_ascii()
            || value.contains("//")
            || value.ends_with('/')
        {
            self.opaque("unsupported pathname expansion");
        }
        let mut paths = vec![if value.starts_with('/') {
            "/".to_owned()
        } else {
            String::new()
        }];
        let parts: Vec<_> = value.trim_start_matches('/').split('/').collect();
        if parts.len() > 128 || value.len() > 4096 {
            self.opaque("glob size limit");
            return vec![];
        }
        for (index, part) in parts.iter().copied().enumerate() {
            let last = index + 1 == parts.len();
            if !part.contains(['*', '?', '[', '(']) {
                paths.retain_mut(|prefix| {
                    prefix.push_str(part);
                    let path = s.cwd.join(&*prefix);
                    if !last {
                        prefix.push('/')
                    }
                    match fs::symlink_metadata(path) {
                        Ok(m) => last || m.is_dir() || m.is_symlink(),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                        Err(_) => {
                            self.opaque("inaccessible glob operand");
                            false
                        }
                    }
                });
                continue;
            }
            if part.contains('(') && !part.starts_with('.') && part.contains('.') && !opts.dotglob {
                self.opaque("extended pattern with ambiguous leading dot")
            }
            let star = opts.globstar && part == "**";
            if opts.globstar && part.contains("**") && !star {
                self.opaque("unsupported globstar placement")
            }
            let Some(re) = matcher(part, opts) else {
                self.opaque("unsupported pattern segment");
                return vec![];
            };
            let mut next = Vec::new();
            while let Some(prefix) = paths.pop() {
                if !self.spend(0) {
                    return vec![];
                }
                let base = s.cwd.join(&prefix);
                self.depend(&base);
                let Ok(real) = dunce::canonicalize(&base) else {
                    self.opaque("unresolved glob directory");
                    continue;
                };
                self.depend(&real);
                if !self.roots.iter().any(|r| real.starts_with(r)) {
                    self.opaque("external glob directory");
                    continue;
                }
                if star && !last {
                    next.push(prefix.clone())
                }
                let Ok(entries) = fs::read_dir(&base) else {
                    self.opaque("unreadable glob directory");
                    continue;
                };
                let dots = [".", ".."]
                    .into_iter()
                    .filter(|_| opts.include_dot_dirs && part.starts_with('.'))
                    .map(|x| Ok(x.to_string()));
                for entry in dots.chain(entries.map(|item| {
                    item.map_err(|_| ())
                        .and_then(|e| e.file_name().into_string().map_err(|_| ()))
                })) {
                    if !self.spend(0) {
                        return vec![];
                    }
                    let Ok(name) = entry else {
                        self.opaque("non-UTF8 glob entry");
                        continue;
                    };
                    if name.starts_with('.') && !part.starts_with('.') && !opts.dotglob {
                        continue;
                    }
                    if !name.is_ascii() && part.contains(['?', '[']) {
                        self.opaque("locale-dependent glob")
                    }
                    if !re.is_match(&name)
                        && !(fold
                            && name
                                .to_ascii_lowercase()
                                .ends_with(&part[1..].to_ascii_lowercase()))
                    {
                        continue;
                    }
                    let matched = format!("{prefix}{name}");
                    let path = s.cwd.join(&matched);
                    if path.is_dir() {
                        if star && !path.is_symlink() {
                            paths.push(format!("{matched}/"))
                        }
                        if !last && !star {
                            next.push(format!("{matched}/"))
                        }
                    }
                    if last {
                        next.push(matched)
                    }
                }
            }
            paths = next;
        }
        paths.sort();
        self.hash.update(format!("{value:?} {paths:?}"));
        if paths.is_empty() {
            if opts.failglob {
                self.opaque("shell rejects unmatched glob")
            } else if !opts.nullglob {
                paths.push(value.into())
            }
        }
        paths
    }
}
