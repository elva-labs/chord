//! Chord's hooks for a harness a manifest describes, written as Claude
//! Code writes them: a JSON file in the project whose `hooks` maps the
//! harness's name for an event to entries of commands. Each command reads
//! the event as JSON on its stdin, with `session_id` and `hook_event_name`
//! in it, and adds it to the session log, which is how Chord hears a turn
//! begin, end, fail and ask. Where Chord's daemon is on the machine the
//! prompt event also runs its reports command, whose output the agent
//! reads with the prompt.
//!
//! Nothing else is installed: no tool server is pointed at, no trust is
//! given, and no file outside the one the manifest names is touched.

use std::path::{Path, PathBuf};

use crate::hook::{
    activity_command, add_entry, daemon_path, has_command, read_for_writing, remove_entries,
    reports_entry, session_entry, write_settings, PROMPT_EVENT,
};
use crate::installer::{InstallCtx, Installer, LogKind, Part};
use crate::manifest::Hooks;

pub(crate) struct ManifestHooks {
    hooks: Hooks,
    /// The one file the hooks go in, as the installer names its files.
    files: &'static [&'static str],
}

impl ManifestHooks {
    pub(crate) fn new(hooks: Hooks) -> Self {
        let file: &'static str = Box::leak(hooks.file.clone().into_boxed_str());
        Self {
            files: Box::leak(vec![file].into_boxed_slice()),
            hooks,
        }
    }

    /// The events whose entries add to the session log, the ones every
    /// manifest names first.
    fn events(&self) -> Vec<&str> {
        [Some(&self.hooks.prompt), Some(&self.hooks.stop)]
            .into_iter()
            .chain([self.hooks.failed.as_ref(), self.hooks.asks.as_ref()])
            .flatten()
            .map(String::as_str)
            .collect()
    }
}

impl Installer for ManifestHooks {
    fn files(&self) -> &'static [&'static str] {
        self.files
    }

    fn settings(&self, folder: &Path) -> PathBuf {
        folder.join(&self.hooks.file)
    }

    fn add_hooks(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
        if leave.contains(&self.hooks.file.as_str()) {
            return Ok(());
        }
        let path = self.settings(folder);
        let (_guard, mut settings) = read_for_writing(&path)?;
        let mut changed = false;
        for event in self.events() {
            changed |= add_entry(&mut settings, event, session_entry(ctx.home))?;
        }
        // The reports command answers on the prompt event of Claude Code's
        // own name, which a harness of this shape gives the same name.
        if self.hooks.prompt == PROMPT_EVENT && daemon_path(ctx.home).is_file() {
            changed |= add_entry(&mut settings, PROMPT_EVENT, reports_entry(ctx.home))?;
        }
        if changed {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
            }
            write_settings(&path, &settings)?;
        }
        Ok(())
    }

    fn has_hooks(&self, home: &Path, folder: &Path) -> bool {
        let settings = crate::hook::read_settings(&self.settings(folder));
        let command = activity_command(home);
        self.events()
            .iter()
            .all(|event| has_command(&settings, event, &command))
    }

    fn status(&self, ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part> {
        projects
            .iter()
            .map(|project| Part {
                installed: self.has_hooks(ctx.home, project),
                outdated: false,
                untrusted: false,
            })
            .collect()
    }

    fn hears_turns(&self, home: &Path, folder: &Path) -> bool {
        self.has_hooks(home, folder)
    }

    /// Never: the harness is given no tool server of Chord's.
    fn points_at(
        &self,
        _home: &Path,
        _env: &std::collections::HashMap<String, String>,
        _dir: &Path,
        _config_dir: Option<&str>,
        _command: &str,
    ) -> bool {
        false
    }

    fn remove_hooks(&self, home: &Path, folder: &Path, leave: &[&str]) -> Result<(), String> {
        let path = self.settings(folder);
        if !path.exists() || leave.contains(&self.hooks.file.as_str()) {
            return Ok(());
        }
        let (_guard, mut settings) = read_for_writing(&path)?;
        for event in self.events() {
            remove_entries(&mut settings, event, home);
        }
        write_settings(&path, &settings)
    }

    /// A prompt, a stop, a failed turn and a permission asked, by the names
    /// the manifest gives them.
    fn log_kind(&self, event: &str, _line: &serde_json::Value) -> Option<LogKind> {
        let hooks = &self.hooks;
        if event == hooks.prompt {
            Some(LogKind::Prompt)
        } else if event == hooks.stop {
            Some(LogKind::Stop)
        } else if hooks.failed.as_deref() == Some(event) {
            Some(LogKind::Failed)
        } else if hooks.asks.as_deref() == Some(event) {
            Some(LogKind::Permission)
        } else {
            None
        }
    }
}
