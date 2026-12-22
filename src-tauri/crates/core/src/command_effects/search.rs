use super::*;
use glob::Pattern;
use ignore::WalkBuilder;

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
                        self.unknown(arg);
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
            self.search_root(s, path, &rules)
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
        let mut walk = WalkBuilder::new(&root);
        // Ignore files never suppress an explicit operand. Avoid consulting
        // the desktop process's global Git excludes for a session search.
        walk.standard_filters(rules.ignore)
            .git_global(false)
            .git_exclude(false)
            .hidden(!rules.hidden)
            .follow_links(rules.follow)
            .sort_by_file_name(|a, b| a.cmp(b));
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
        for (i, item) in walk.build().enumerate() {
            if i >= 250_000
                || self
                    .report
                    .effects
                    .len()
                    .saturating_mul(self.source.len() + 128)
                    > 64 * 1024 * 1024
            {
                self.opaque("recursive search limit");
                break;
            }
            let Ok(entry) = item else {
                self.opaque("incomplete search walk");
                break;
            };
            if entry.path_is_symlink()
                && rules.follow
                && entry.file_type().is_some_and(|t| t.is_dir())
            {
                self.path(s, kind, entry.path());
                self.opaque("recursive directory link");
                break;
            }
            if entry.depth() == 0 || entry.file_type().is_some_and(|t| t.is_dir()) {
                continue;
            }
            if entry.path_is_symlink() && !rules.follow {
                continue;
            }
            if entry
                .file_name()
                .to_str()
                .is_some_and(|v| !rules.selected(v))
            {
                continue;
            }
            self.budget += 1;
            self.path(s, kind, entry.path());
        }
    }
}
