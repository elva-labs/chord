use super::*;
use glob::Pattern;
use ignore::WalkBuilder;
use std::time::{Duration, Instant};

const LIMIT: &str = "recursive search limit";
pub(super) struct WalkBudget {
    remaining: usize,
    deadline: Instant,
}

impl WalkBudget {
    pub(super) fn new() -> Self {
        Self {
            remaining: 100_000,
            deadline: Instant::now() + Duration::from_millis(500),
        }
    }
    pub(super) fn roots_only() -> Self {
        Self {
            remaining: 0,
            deadline: Instant::now(),
        }
    }

    fn exhausted(&self) -> bool {
        self.remaining == 0 || Instant::now() >= self.deadline
    }

    fn take(&mut self) -> bool {
        if self.exhausted() {
            return false;
        }
        self.remaining -= 1;
        true
    }
}

impl Analysis {
    pub(crate) fn search_limited(&self) -> bool {
        self.ambiguous.iter().any(|why| why == LIMIT)
    }
}

#[derive(Default)]
struct Search {
    names_only: bool,
    recursive: bool,
    follow: bool,
    hidden: bool,
    ignore: bool,
    files: Vec<(bool, Pattern)>,
    dirs: Vec<Pattern>,
    globs: Vec<String>,
}

impl Search {
    fn selected(&self, name: &str) -> bool {
        self.files
            .iter()
            .rev()
            .find(|(_, p)| p.matches(name))
            .map(|(include, _)| *include)
            .unwrap_or_else(|| self.files.first().is_none_or(|(include, _)| !*include))
    }
}

impl Scan<'_> {
    pub(super) fn search(&mut self, s: &State, name: &str, args: &[String]) {
        let grep = name == "grep";
        let rg = name == "rg";
        let mut rules = Search {
            recursive: !grep,
            hidden: grep,
            ignore: rg,
            ..Search::default()
        };
        let mut operands = Vec::new();
        let mut pattern = false;
        let mut unrestricted = 0;
        let mut uncertain = rg && s.env.contains_key("RIPGREP_CONFIG_PATH");
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            if grep && !operands.is_empty() && self.trailing_operand(s, name, arg) {
                operands.push(arg);
                operands.extend(it);
                break;
            }
            let (flag, value) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(a, b)| (a, Some(b)));
            match flag {
                "--" if value.is_none() => {
                    operands.extend(it);
                    break;
                }
                "--include" | "--exclude" | "--exclude-dir" if grep => {
                    let Some(v) = value.or_else(|| it.next().map(String::as_str)) else {
                        uncertain = true;
                        break;
                    };
                    if v.contains(['[', '\\', '/'])
                        || v.contains("**")
                        || self.host.platform != Platform::Gnu
                            && !(self.host.platform == Platform::Bsd
                                && flag == "--include"
                                && rules.files.iter().all(|(include, _)| *include))
                    {
                        uncertain = true;
                        continue;
                    }
                    if let Ok(p) = Pattern::new(v) {
                        if flag == "--exclude-dir" {
                            rules.dirs.push(p)
                        } else {
                            rules.files.push((flag == "--include", p))
                        }
                    } else {
                        uncertain = true
                    }
                }
                "-g" | "--glob" if rg => {
                    let Some(v) = value.or_else(|| it.next().map(String::as_str)) else {
                        uncertain = true;
                        break;
                    };
                    // Relative patterns require the original search root spelling.
                    if v.is_empty() || v.contains(['/', '\\']) || flag == "-g" && value.is_some() {
                        uncertain = true;
                    } else {
                        rules.globs.push(v.into())
                    }
                }
                "-e" | "--regexp" if grep || rg => {
                    pattern = true;
                    if value.is_none() && it.next().is_none() {
                        uncertain = true
                    }
                }
                "--recursive" if grep => rules.recursive = true,
                "--dereference-recursive" if grep => {
                    rules.recursive = true;
                    rules.follow = true
                }
                "--hidden" if !grep => rules.hidden = true,
                "--follow" if !grep => rules.follow = true,
                "--no-ignore" if rg => rules.ignore = false,
                "--files" if rg => {
                    pattern = true;
                    rules.names_only = true
                }
                _ if arg.starts_with('-') && arg != "-" => {
                    let flags = if grep {
                        "rRlinHvFwExq"
                    } else if rg {
                        "ulinHvFwSL"
                    } else {
                        "ulinHvFwS"
                    };
                    if !arg[1..].chars().all(|c| flags.contains(c)) {
                        self.option(s, arg);
                        uncertain = true;
                    }
                    if grep {
                        rules.recursive |= arg.contains(['r', 'R']);
                        rules.follow |= arg.contains('R');
                    } else {
                        rules.follow |= arg.contains('L');
                        unrestricted += arg.matches('u').count();
                        if unrestricted > 0 {
                            rules.ignore = false;
                            rules.hidden |= !rg || unrestricted >= 2
                        }
                    }
                }
                _ => operands.push(arg),
            }
        }
        if uncertain {
            self.opaque("uncertain search filters or arguments");
            rules.files.clear();
            rules.globs.clear();
            rules.dirs.clear();
            rules.hidden = true;
            rules.ignore = false;
        }
        if !pattern && !operands.is_empty() {
            operands.remove(0);
        }
        if operands.is_empty() && rules.recursive {
            self.search_root(s, ".", &rules)
        }
        for path in operands {
            self.search_root(s, path, &rules);
        }
    }

    pub(super) fn list_tree(&mut self, s: &State, path: &str, hidden: bool) {
        self.search_root(
            s,
            path,
            &Search {
                recursive: true,
                names_only: true,
                hidden,
                ..Search::default()
            },
        )
    }

    fn search_root(&mut self, s: &State, path: &str, rules: &Search) {
        let kind = if rules.names_only { List } else { Read };
        let root = self.path(s, kind, path);
        if !rules.recursive || !root.is_dir() || !self.roots.iter().any(|r| root.starts_with(r)) {
            return;
        }
        if self.walk.exhausted() {
            self.report.ambiguous.push(LIMIT.into());
            return;
        }
        let mut walk = WalkBuilder::new(&root);
        // Ignore files never suppress an explicit operand. Avoid consulting
        // the desktop process's global Git excludes for a session search.
        walk.standard_filters(rules.ignore)
            .git_global(false)
            .git_exclude(rules.ignore)
            .hidden(!rules.hidden)
            .follow_links(rules.follow);
        if rules.ignore {
            walk.add_custom_ignore_filename(".rgignore");
        }
        if !rules.globs.is_empty() {
            // Ripgrep overrides can select otherwise hidden or ignored files.
            let mut builder = ignore::overrides::OverrideBuilder::new(&root);
            for glob in &rules.globs {
                if builder.add(glob).is_err() {
                    self.opaque("invalid ripgrep glob");
                    return;
                }
            }
            let Ok(overrides) = builder.build() else {
                self.opaque("invalid ripgrep overrides");
                return;
            };
            walk.overrides(overrides);
        }
        let dirs = rules.dirs.clone();

        walk.filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_type().is_some_and(|t| t.is_dir())
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|v| dirs.iter().any(|p| p.matches(v)))
            {
                return false;
            }
            true
        });
        // A recursive read covers ordinary files under its root. Only exceptions
        // need individual targets in the approval fingerprint. The depth-first
        // walk lets us check each directory name once for all its descendants.
        let mut protected_depth = root
            .iter()
            .any(|part| protected_name(part, false))
            .then_some(0);
        let mut paths = Vec::new();
        for item in walk.build() {
            if !self.walk.take() {
                self.report.ambiguous.push(LIMIT.into());
                return;
            }
            let Ok(entry) = item else {
                self.opaque("incomplete search walk");
                break;
            };
            let depth = entry.depth();
            if depth == 0 || entry.path_is_symlink() && !rules.follow {
                continue;
            }
            if protected_depth.is_some_and(|parent| depth <= parent) {
                protected_depth = None;
            }
            let name = entry.file_name();
            let ambiguous = name.to_str().is_none_or(|n| {
                self.host.platform == Platform::Windows
                    && (n.contains(':') || n.ends_with([' ', '.']))
            });
            let directory = entry.file_type().is_some_and(|t| t.is_dir());
            if directory {
                if entry.path_is_symlink() || ambiguous {
                    self.path(s, kind, entry.path());
                    self.opaque("ambiguous recursive directory or link");
                    break;
                }
                if !rules.names_only && protected_depth.is_none() && protected_name(name, false) {
                    protected_depth = Some(depth);
                }
                continue;
            }
            if name.to_str().is_some_and(|v| !rules.selected(v)) {
                continue;
            }
            if entry.path_is_symlink()
                || ambiguous
                || entry.file_type().is_none()
                || !rules.names_only
                    && (protected_depth.is_some() || protected_name(name, false))
                    && protected_path(entry.path())
            {
                if paths
                    .len()
                    .saturating_add(self.report.effects.len())
                    .saturating_mul(self.source.len() + 128)
                    > 64 * 1024 * 1024
                {
                    self.report.ambiguous.push(LIMIT.into());
                    return;
                }
                paths.push(entry.into_path());
            }
        }
        paths.sort_unstable();
        for path in paths {
            if Instant::now() >= self.walk.deadline {
                self.report.ambiguous.push(LIMIT.into());
                return;
            }
            self.budget += 1;
            self.path(s, kind, path);
        }
        if Instant::now() >= self.walk.deadline {
            self.report.ambiguous.push(LIMIT.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn searches_share_the_command_budget_and_keep_all_roots() {
        let (_dir, h) = super::super::tests::fixture();
        for folder in ["a", "b", "c"] {
            fs::create_dir(h.cwd.join(folder)).unwrap();
            fs::write(h.cwd.join(folder).join("prod.env"), "").unwrap();
        }
        let line = "grep -r foo a; grep -r bar b; grep -r baz c; touch out";
        let input = Input::Text(Shell::Posix, line);
        let full = analyze(&h, input.clone());
        assert!(!full.search_limited());
        assert!(full.effects.iter().any(|e| e.kind == Secret));
        let roots = analyze_search_roots(&h, input.clone());
        assert!(roots.search_limited());
        assert!(roots.effects.iter().any(|e| e.kind == Write));
        for dir in ["a", "b", "c"] {
            assert!(roots.effects.iter().any(|e| e
                .target
                .as_ref()
                .is_some_and(|t| t.resolved == h.cwd.join(dir))));
        }
        for remaining in [2, 3, 4, 5] {
            let walk = WalkBudget {
                remaining,
                ..WalkBudget::new()
            };
            let a = analyze_with_budget(&h, input.clone(), walk);
            assert!(a.search_limited());
            assert_eq!(a.fingerprint, roots.fingerprint);
        }
    }

    #[test]
    fn search_stops_on_either_limit() {
        let mut budget = WalkBudget::new();
        budget.remaining = 0;
        assert!(!budget.take());
        budget.remaining = 10;
        budget.deadline = Instant::now();
        assert!(!budget.take());
    }
}
