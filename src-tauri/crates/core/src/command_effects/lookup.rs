//! Executable identity is scoped to one analysis, including nested commands.
use super::*;

impl Scan<'_> {
    pub(super) fn supplied(&self, name: &str) -> bool {
        self.host
            .identities
            .get(name)
            .is_some_and(|v| !v.is_empty())
    }

    pub(super) fn verified(&mut self, s: &State, name: &str) -> bool {
        if matches!(self.host.lookup, Lookup::Supplied) {
            return self.supplied(name);
        }
        if s.shell == Shell::Posix
            && matches!(
                name,
                "cd" | "echo"
                    | "printf"
                    | "pwd"
                    | "test"
                    | "["
                    | "true"
                    | "false"
                    | "shopt"
                    | "setopt"
                    | "unsetopt"
                    | "command"
                    | "builtin"
                    | "time"
                    | "exec"
                    | "set"
                    | "export"
                    | "declare"
            )
        {
            let Some(shell) = s.interpreter.as_deref().filter(|_| {
                !s.package_script
                    || name == "echo" && s.interpreter.as_deref() == Some(Path::new("/bin/sh"))
            }) else {
                return false;
            };
            let Some(base) = shell.file_name().and_then(|v| v.to_str()) else {
                return false;
            };
            let supported = match name {
                "shopt" | "declare" => base == "bash",
                "setopt" | "unsetopt" => base == "zsh",
                "builtin" | "time" => matches!(base, "bash" | "zsh"),
                _ => matches!(base, "bash" | "sh" | "zsh" | "dash"),
            };
            if !supported {
                return false;
            }
            if shell.is_absolute() {
                let key = (s.cwd.clone(), shell.display().to_string());
                if let Some(ok) = self.programs.get(&key) {
                    return *ok;
                }
                let ok = fs::metadata(shell).is_ok_and(|m| self.executable(&s.cwd, shell, &m));
                self.programs.insert(key, ok);
                return ok;
            }
            return self.on_path(s, &s.cwd, base);
        }
        self.on_path(s, &s.cwd, name)
    }

    fn local(&mut self, root: &Path, path: &Path) -> bool {
        let repo = self.repositories.entry(root.into()).or_insert_with(|| {
            crate::git::workdir(root)
                .ok()
                .and_then(|dir| dunce::canonicalize(dir).ok())
        });
        path.starts_with(root)
            || repo.as_ref().is_some_and(|r| path.starts_with(r))
            || self.roots.iter().any(|r| path.starts_with(r))
    }

    pub(super) fn on_path(&mut self, s: &State, root: &Path, name: &str) -> bool {
        if name.is_empty()
            || name.contains(['/', '\\', ':', '\0'])
            || s.env.get("PATH") != self.host.environment.get("PATH")
        {
            return false;
        }
        let Some(path) = s.env.get("PATH") else {
            return false;
        };
        let key = (root.to_owned(), name.to_string());
        if let Some(ok) = self.programs.get(&key) {
            return *ok;
        }
        let ok = self.search_path(path, root, name);
        self.programs.insert(key, ok);
        ok
    }

    fn search_path(&mut self, path: &str, root: &Path, name: &str) -> bool {
        let windows = self.host.platform == Platform::Windows;
        // Git's sh and Windows command lookup can choose different
        // helpers in the same directory. Only an unambiguous exe is verified.
        let missing = |path: PathBuf| matches!(fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        let competing_helper = |dir: &Path| {
            ["", ".cmd", ".bat", ".com"]
                .iter()
                .any(|ext| !missing(dir.join(format!("{name}{ext}"))))
        };
        let executable = if windows {
            format!("{name}.exe")
        } else {
            name.to_owned()
        };
        if windows && (competing_helper(root) || !missing(root.join(&executable))) {
            return false;
        }
        for entry in path.split(if windows || cfg!(windows) { ';' } else { ':' }) {
            let dir = Path::new(entry);
            if !self.spend(0) || !dir.is_absolute() || windows && competing_helper(dir) {
                return false;
            }
            // An earlier command can populate an empty PATH directory.
            // Resolve missing entries through their closest existing parent.
            let mut existing = dir;
            let parent = loop {
                match dunce::canonicalize(existing) {
                    Ok(path) => break path,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::NotFound
                            && missing(existing.to_path_buf())
                            && existing.file_name().is_some() =>
                    {
                        let Some(next) = existing.parent() else {
                            return false;
                        };
                        existing = next;
                    }
                    Err(_) => return false,
                }
            };
            if self.local(root, dir) || self.local(root, &parent) {
                return false;
            }
            self.hash.update(format!("{parent:?}"));
            let candidate = dir.join(&executable);
            self.depend(&candidate);
            let meta = fs::metadata(&candidate);
            self.hash.update(format!(
                "{candidate:?} {:?}",
                meta.as_ref().map(|m| m.modified())
            ));
            let meta = match meta {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && !candidate.is_symlink() => {
                    continue
                }
                Ok(m) if m.is_file() => m,
                _ => return false,
            };
            return self.executable(root, &candidate, &meta);
        }
        false
    }

    fn executable(&mut self, root: &Path, path: &Path, meta: &fs::Metadata) -> bool {
        if !meta.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            if meta.permissions().mode() & 0o111 == 0 {
                return false;
            }
            self.hash.update(meta.ino().to_le_bytes());
        }
        let (Ok(resolved), Ok(modified)) = (dunce::canonicalize(path), meta.modified()) else {
            return false;
        };
        self.hash
            .update(format!("{resolved:?} {modified:?} {}", meta.len()));
        !self.local(root, path) && !self.local(root, &resolved)
    }
}
