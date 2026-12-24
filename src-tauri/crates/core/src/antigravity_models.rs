//! The models Antigravity CLI offers its login, read by asking `agy`
//! itself where no conversation of it has said them.
//!
//! An Antigravity conversation lists its models when it is ready, each a
//! family such as `gemini-4-neon`, and the efforts of the one it is on. A
//! window that has run no conversation of it, such as the settings choosing
//! an agent's model, asks for the list here. `agy models` prints it with no
//! turn, so no model is reached and no quota is spent: on its output one
//! line for each model as its command line takes it, the slug, a tab and
//! the name, such as `gemini-4-neon-high` and `Gemini 4 Neon (High)`. It
//! writes a line of its own on its errors first. A slug that is a family
//! and an effort, whose name says that effort in brackets, is read as that
//! effort of the family, which is the model a conversation offers; every
//! other slug is a model of its own that takes no effort. The families are
//! in the order the CLI first lists each, their efforts from the least to
//! the most.
//!
//! Without its login, `agy models` says so on one line and ends; the read
//! ends then too, as soon as the line comes. The read runs on the machine
//! the project is on, in the project's folder, under the home a session of
//! the project's account runs under: the account's own where it is a home
//! of its own, as [`crate::account`] says, and the user's otherwise.

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use crate::adapter::{prepare_process, process};
use crate::antigravity::ANTIGRAVITY_HARNESS;
use crate::env::find_on_path;
use crate::integrated::ModelInfo;
use crate::models::ModelCatalog;
use crate::short_lived::{Gone, Line, ShortLived};

/// What `agy` is asked.
const ARGS: &[&str] = &["models"];
/// The efforts a slug may end with, from the least to the most.
const EFFORTS: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "max"];
/// What `agy` writes when it has no login, in either case.
const SIGN_IN_ASKED: [&str; 3] = ["authentication required", "please sign in", "please log in"];

/// The family and effort a slug names, where it ends with an effort, as
/// `gemini-4-neon-high` is `gemini-4-neon` at `high`.
pub(crate) fn effort_of(slug: &str) -> Option<(&str, &str)> {
    let (family, effort) = slug.rsplit_once('-')?;
    (!family.is_empty() && EFFORTS.contains(&effort)).then_some((family, effort))
}

/// The family and effort a listed model is, where its slug ends with an
/// effort and its name says the same effort in brackets: the family's
/// slug, its name, and the effort.
fn family_of<'a>(slug: &'a str, name: &'a str) -> Option<(&'a str, &'a str, &'a str)> {
    let (family, effort) = effort_of(slug)?;
    let (bare, said) = name.trim_end().strip_suffix(')')?.rsplit_once('(')?;
    let said: String = said.chars().filter(|c| !c.is_whitespace()).collect();
    let bare = bare.trim_end();
    (said.eq_ignore_ascii_case(effort) && !bare.is_empty()).then_some((family, bare, effort))
}

/// Whether a word is a slug as `agy` writes one: lowercase letters,
/// digits, dots, dashes and underscores.
fn is_slug(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
}

fn offers(lines: &[String]) -> impl Iterator<Item = (&str, &str)> {
    lines
        .iter()
        .filter_map(|line| line.split_once('\t'))
        .map(|(slug, name)| (slug.trim(), name.trim()))
        .filter(|(slug, name)| is_slug(slug) && !name.is_empty() && !name.contains('\t'))
}

/// The models the lines of `agy models` list, as a conversation offers
/// them. A line that is not two columns, a slug and a name, is passed
/// over.
pub(crate) fn listed(lines: &[String]) -> Vec<ModelInfo> {
    let mut models: Vec<ModelInfo> = Vec::new();
    for (slug, name) in offers(lines) {
        let (value, name, effort) = match family_of(slug, name) {
            Some((family, bare, effort)) => (family, bare, Some(effort)),
            None => (slug, name, None),
        };
        let at = match models.iter().position(|held| held.value == value) {
            Some(at) => at,
            None => {
                models.push(ModelInfo {
                    value: value.to_string(),
                    name: (!name.is_empty()).then(|| name.to_string()),
                    description: None,
                    efforts: Vec::new(),
                    effort_descriptions: Default::default(),
                    resolved: None,
                    is_default: false,
                });
                models.len() - 1
            }
        };
        if let Some(effort) = effort {
            let efforts = &mut models[at].efforts;
            if !efforts.iter().any(|held| held == effort) {
                efforts.push(effort.to_string());
                efforts.sort_by_key(|held| EFFORTS.iter().position(|known| known == held));
            }
        }
    }
    models
}

/// Antigravity CLI's models, asked of the `agy` on the PATH of `env`,
/// started in `project`, under the home `account` where one is given. An
/// error where `agy` is not there, has no login, or lists none by
/// `deadline`.
pub fn read(
    env: &HashMap<String, String>,
    account: Option<&Path>,
    project: &Path,
    deadline: Instant,
) -> Result<ModelCatalog, String> {
    let lines = output(env, account, project, deadline, None)?;
    let models = listed(&lines);
    if models.is_empty() {
        return Err(format!("{} listed no models", ANTIGRAVITY_HARNESS.product));
    }
    Ok(ModelCatalog { models })
}

fn output(
    env: &HashMap<String, String>,
    account: Option<&Path>,
    project: &Path,
    deadline: Instant,
    cancel: Option<crate::short_lived::Cancel>,
) -> Result<Vec<String>, String> {
    let product = ANTIGRAVITY_HARNESS.product;
    let binary = find_on_path(env, &ANTIGRAVITY_HARNESS.binary)
        .ok_or_else(|| format!("{product} is not on the PATH"))?;
    let mut command = process(&binary, env);
    command.args(ARGS);
    prepare_process(&mut command, project, env);
    if let Some(account) = account {
        command.env(crate::adapter::HOME_VAR, account);
    }
    if cancel
        .as_ref()
        .is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst))
    {
        return Err("Discovery cancelled.".into());
    }
    let mut agy = ShortLived::start_with_errors(command, deadline)?.cancelled_by(cancel);
    agy.close_input();
    let mut lines = Vec::new();
    loop {
        match agy.next() {
            Ok(Line::Whole(line)) => {
                let lower = line.to_lowercase();
                if SIGN_IN_ASKED.iter().any(|asked| lower.contains(asked)) {
                    return Err(format!("{product} is not signed in"));
                }
                lines.push(line);
            }
            Ok(Line::Long(_)) => {}
            Err(Gone::Late) => return Err(format!("{product} did not list its models in time")),
            Err(Gone::Ended) => break,
        }
    }
    Ok(lines)
}

#[cfg(test)]
#[path = "antigravity_models_tests.rs"]
mod tests;

pub struct AntigravityModels;

impl crate::models::Models for AntigravityModels {
    fn read(&self, ctx: &crate::models::ModelsCtx<'_>) -> Result<ModelCatalog, String> {
        read(
            ctx.env,
            account_home(ctx).as_deref(),
            ctx.project,
            Instant::now() + crate::limits::READ_WAIT,
        )
    }
}

/// A reviewer pins the full slug, including the effort suffix.
pub(crate) fn reviewer_models(
    ctx: &crate::models::ModelsCtx,
    cancel: &crate::short_lived::Cancel,
) -> Result<Vec<String>, String> {
    let lines = output(
        ctx.env,
        account_home(ctx).as_deref(),
        ctx.project,
        Instant::now() + crate::limits::READ_WAIT,
        Some(cancel.clone()),
    )?;
    Ok(offers(&lines).map(|(slug, _)| slug.to_owned()).collect())
}

fn account_home(ctx: &crate::models::ModelsCtx) -> Option<std::path::PathBuf> {
    ctx.home
        .zip(ctx.config_dir)
        .filter(|_| ANTIGRAVITY_HARNESS.moves_home())
        .map(|(home, dir)| crate::account::run_home(&ANTIGRAVITY_HARNESS, home, Some(dir)))
        .filter(|account| Some(account.as_path()) != ctx.home)
}
