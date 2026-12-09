//! A harness that a manifest describes, on the contract like any other.
//!
//! Its terminal runs the manifest's program with the arguments its
//! templates give, through the same pty launch as every harness. Its
//! conversation is the generic ACP client, with a profile built from the
//! manifest as the harness is made; the profile's parts that only code can
//! give are left out: it reads no mode from the user's settings, approves
//! none of Chord's tools by itself, names no calls, keeps no trust, and
//! reaches no tool server of Chord's. Its hooks are written as Claude Code
//! writes them, into the file the manifest names, and its records are read
//! through ACP. It has no limits, profiles, installed agents or carry.
//!
//! A harness is made once, as its core starts, and its profile lives as
//! long as the process does.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::acp::{Acp, Busy, Meta, Profile, ReadsOnly, Uses};
use crate::adapter::{name_session, prepare, program, Description, Harness, LaunchCtx, Surface};
use crate::manifest::Manifest;
use crate::manifest_hooks::ManifestHooks;
use crate::manifest_records::AcpRecords;

pub struct ManifestHarness {
    manifest: Manifest,
    /// The file it was read from, in the manifests' folder.
    file: String,
    description: Description,
    conversation: Option<Acp>,
    hooks: Option<ManifestHooks>,
    records: Option<AcpRecords>,
}

/// Keeps `text` for as long as the process runs.
fn kept(text: &str) -> &'static str {
    Box::leak(text.to_string().into_boxed_str())
}

impl ManifestHarness {
    /// The harness `manifest` describes, read from `file`.
    pub fn new(file: &str, manifest: Manifest) -> Self {
        let description = manifest.describe().with_sign_in_defaults();
        let profile = manifest.conversation.as_ref().map(|conversation| {
            let args: Vec<&'static str> = conversation.args.iter().map(|arg| kept(arg)).collect();
            let env: Vec<(&'static str, &'static str)> = conversation
                .env
                .iter()
                .map(|(key, value)| (kept(key), kept(value)))
                .collect();
            let modes = description.modes.to_vec();
            let profile: &'static Profile = Box::leak(Box::new(Profile {
                name: kept(&manifest.id),
                label: kept(&manifest.product),
                binary: kept(&manifest.binary),
                args: Box::leak(args.into_boxed_slice()),
                env: Box::leak(env.into_boxed_slice()),
                busy: if conversation.steers {
                    Busy::Steers
                } else {
                    Busy::Aborts
                },
                uses: Uses {
                    resume: true,
                    load: true,
                    close: true,
                },
                meta: Meta {
                    system_prompt_append: None,
                    tier: None,
                },
                modes: Box::leak(modes.into_boxed_slice()),
                settings_mode: None,
                reads_only: match &conversation.reads_only_mode {
                    Some(mode) => ReadsOnly::Mode(kept(mode)),
                    None => ReadsOnly::RefusingEdits,
                },
                // No mode is known to ask before a command, so a push a
                // team's gate holds is never taken to be asked about.
                asks_commands: &[],
                path_keys: &[],
                failed_text: None,
                own_tools: None,
                trust: None,
                compact: conversation.compact.as_deref().map(kept),
                account_home: None,
            }));
            profile
        });
        Self {
            file: file.to_string(),
            hooks: manifest.hooks.clone().map(ManifestHooks::new),
            records: profile
                .filter(|_| manifest.acp_records)
                .map(AcpRecords::new),
            conversation: profile.map(Acp::new),
            description,
            manifest,
        }
    }

    /// The command for a start or a resume whose own arguments are `own`,
    /// with the session's id given for `{session}`: the mode, the model,
    /// the effort and the first prompt follow them, each by its template.
    fn command(&self, ctx: &LaunchCtx, own: &[String], session: &str) -> Result<Surface, String> {
        let manifest = &self.manifest;
        let binary = self.detect(ctx.env).ok_or_else(|| {
            format!(
                "{} was not found on your PATH. Install {}, or check that it is on the PATH \
                 your login shell sets up.",
                manifest.binary, manifest.product
            )
        })?;
        let terminal = &manifest.terminal;
        let mut args = filled(own, "{session}", session);
        match ctx.mode {
            None => {}
            Some(mode) if self.description.starts_in(mode) => {
                if let Some(template) = &terminal.mode {
                    args.extend(filled(template, "{mode}", mode));
                }
            }
            Some(mode) => {
                return Err(format!(
                    "{mode:?} is not a mode {} starts in",
                    manifest.product
                ))
            }
        }
        if let (Some(model), Some(template)) = (ctx.model, &terminal.model) {
            args.extend(filled(template, "{model}", model));
        }
        if let (Some(effort), Some(template)) = (ctx.effort, &terminal.effort) {
            if manifest.efforts.iter().any(|known| known == effort) {
                args.extend(filled(template, "{effort}", effort));
            }
        }
        if let Some(prompt) = ctx.prompt {
            let Some(template) = &terminal.prompt else {
                return Err(format!(
                    "{} takes no first prompt on its command line: its manifest gives no terminal.prompt",
                    manifest.product
                ));
            };
            args.extend(filled(template, "{prompt}", prompt));
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut command = program(binary, &args, ctx.env);
        prepare(&mut command, ctx.project, ctx.env);
        name_session(&mut command, ctx);
        Ok(Surface::Pty(command))
    }
}

/// A template's arguments with `value` in place of `placeholder`.
fn filled(template: &[String], placeholder: &str, value: &str) -> Vec<String> {
    template
        .iter()
        .map(|arg| arg.replace(placeholder, value))
        .collect()
}

impl Harness for ManifestHarness {
    fn describe(&self) -> &Description {
        &self.description
    }

    fn source(&self) -> Option<&str> {
        Some(&self.file)
    }

    fn detect(&self, vars: &HashMap<String, String>) -> Option<PathBuf> {
        crate::env::find_on_path(vars, &self.manifest.binary)
    }

    fn version(
        &self,
        binary: &Path,
        home: &Path,
        vars: &HashMap<String, String>,
    ) -> Option<String> {
        let args: Vec<&str> = self.manifest.version.iter().map(String::as_str).collect();
        crate::setup::version_with(binary, &args, home, vars)
    }

    fn launch(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
        self.command(ctx, &self.manifest.terminal.new, session)
    }

    fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
        let Some(resume) = &self.manifest.terminal.resume else {
            return Err(format!(
                "{} cannot resume a session: its manifest gives no terminal.resume",
                self.manifest.product
            ));
        };
        self.command(ctx, resume, session)
    }

    fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
        self.conversation
            .as_ref()
            .map(|acp| acp as &dyn crate::integrated::Protocol)
    }

    fn installer(&self) -> Option<&dyn crate::installer::Installer> {
        self.hooks
            .as_ref()
            .map(|hooks| hooks as &dyn crate::installer::Installer)
    }

    fn records(&self) -> Option<&dyn crate::records::Records> {
        self.records
            .as_ref()
            .map(|records| records as &dyn crate::records::Records)
    }
}

#[cfg(test)]
#[path = "manifest_harness_tests.rs"]
mod tests;
