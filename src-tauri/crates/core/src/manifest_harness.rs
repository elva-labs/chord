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
    /// What the program's version must match, compiled once.
    identity: Option<&'static crate::manifest::Identity>,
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
                start_args: None,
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
                    // Its description offers no fork.
                    fork: false,
                },
                meta: Meta {
                    system_prompt_append: None,
                    tier: None,
                },
                modes: Box::leak(modes.into_boxed_slice()),
                modeless: !conversation.modes,
                settings_mode: None,
                reads_only: match &conversation.reads_only_mode {
                    Some(mode) => ReadsOnly::Mode(kept(mode)),
                    None => ReadsOnly::RefusingEdits,
                },
                // No mode is known to ask before a command, so a push a
                // team's gate holds is never taken to be asked about.
                asks_commands: &[],
                path_keys: &[],
                config_paths: Box::leak(
                    conversation
                        .config_paths
                        .iter()
                        .map(|p| kept(p))
                        .collect::<Vec<_>>()
                        .into_boxed_slice(),
                ),
                failed_text: None,
                own_tools: None,
                trust: None,
                compact: conversation.compact.as_deref().map(kept),
                account_home: None,
            }));
            profile
        });
        let identity: Option<&'static crate::manifest::Identity> = manifest
            .identity()
            .map(|identity| &*Box::leak(Box::new(identity)));
        Self {
            file: file.to_string(),
            hooks: manifest.hooks.clone().map(ManifestHooks::new),
            records: profile
                .filter(|_| manifest.acp_records)
                .map(|profile| AcpRecords::new(profile, identity)),
            conversation: profile.map(|profile| {
                Acp::new(profile)
                    .identified(identity)
                    .replay_records(manifest.acp_records)
            }),
            description,
            identity,
            manifest,
        }
    }

    /// The command for a start or a resume whose own arguments are `own`,
    /// with the session's id given for `{session}`: the mode, the model,
    /// the effort and the first prompt follow them, each by its template.
    fn command(&self, ctx: &LaunchCtx, own: &[String], session: &str) -> Result<Surface, String> {
        let manifest = &self.manifest;
        let binary = crate::manifest::locate(ctx.env, &manifest.binary, self.identity)
            .program(&manifest.binary, &manifest.product)?;
        let terminal = &manifest.terminal;
        if own.iter().any(|arg| arg.contains("{session}")) && !is_session_id(session) {
            return Err(format!(
                "{session:?} is not a session id {} can be given: an id is letters, digits and `._:-`, not starting with `-`",
                manifest.product
            ));
        }
        let as_flag = |what: &str| {
            format!(
                "The {what} starts with `-`, which {} would read as one of its own options",
                manifest.product
            )
        };
        let mut args = filled(own, "{session}", session).ok_or_else(|| as_flag("session id"))?;
        match ctx.mode {
            None => {}
            Some(mode) if self.description.starts_in(mode) => {
                if let Some(template) = &terminal.mode {
                    args.extend(filled(template, "{mode}", mode).ok_or_else(|| as_flag("mode"))?);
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
            if manifest.models.iter().any(|(known, _)| known == model) {
                args.extend(filled(template, "{model}", model).ok_or_else(|| as_flag("model"))?);
            }
        }
        if let (Some(effort), Some(template)) = (ctx.effort, &terminal.effort) {
            if manifest.efforts.iter().any(|known| known == effort) {
                args.extend(filled(template, "{effort}", effort).ok_or_else(|| as_flag("effort"))?);
            }
        }
        if let Some(prompt) = ctx.prompt {
            let Some(template) = &terminal.prompt else {
                return Err(format!(
                    "{} takes no first prompt on its command line: its manifest gives no terminal.prompt",
                    manifest.product
                ));
            };
            args.extend(filled(template, "{prompt}", prompt).ok_or_else(|| {
                format!(
                    "The first prompt starts with `-`, so {} would take it as one of its own options rather than as the prompt. Start the prompt with another character.",
                    manifest.product
                )
            })?);
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut command = program(binary, &args, ctx.env)?;
        prepare(&mut command, ctx.project, ctx.env);
        name_session(&mut command, ctx);
        Ok(Surface::Pty(command))
    }
}

/// A template's arguments with `value` in place of `placeholder`, or None
/// where `value` would make an argument an option: one that starts with
/// `-` only because `value` does. A `--` before it in the template ends
/// the options, as the built-in harnesses pass a prompt, so there any
/// value is the program's text.
fn filled(template: &[String], placeholder: &str, value: &str) -> Option<Vec<String>> {
    let mut ended = false;
    template
        .iter()
        .map(|arg| {
            let filled = arg.replace(placeholder, value);
            let made_a_flag = filled.starts_with('-') && !arg.starts_with('-');
            if made_a_flag && !ended {
                return None;
            }
            ended |= arg == "--";
            Some(filled)
        })
        .collect()
}

/// Whether `id` is a session id a command line can take as it is: letters,
/// digits and `._:-`, not starting with `-`, as every id Chord mints or an
/// agent gives back is.
fn is_session_id(id: &str) -> bool {
    id.len() <= 200
        && id
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c))
}

impl Harness for ManifestHarness {
    fn describe(&self) -> &Description {
        &self.description
    }

    fn source(&self) -> Option<&str> {
        Some(&self.file)
    }

    fn reviewer_manifest(&self) -> Option<&crate::manifest::Manifest> {
        Some(&self.manifest)
    }

    fn detect(&self, vars: &HashMap<String, String>) -> Option<PathBuf> {
        match crate::manifest::locate(vars, &self.manifest.binary, self.identity) {
            crate::manifest::Located::Is(path) => Some(path),
            _ => None,
        }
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
