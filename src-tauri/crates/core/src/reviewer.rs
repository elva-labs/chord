//! Reviewer identities are relative to the machine serving the request.
//! A missing account means the harness's own login, never a project default.
use crate::{
    adapter::{AccountCtx, Harness, Registry},
    judge::{self, RunCtx},
    settings::Accounts,
};
use std::{
    borrow::Cow,
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[path = "reviewer_automatic.rs"]
pub mod automatic;
#[path = "reviewer_bridge.rs"]
mod bridge;
#[path = "reviewer_http.rs"]
mod http;
#[path = "reviewer_opencode.rs"]
pub(crate) mod opencode;
#[path = "reviewer_services.rs"]
pub mod services;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub route: String,
    pub account: Option<String>,
    pub model: String,
    /// What an endpoint or a bridge was when it was chosen, as its route
    /// told it. It reviews only while it is still that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<String>,
}

impl Pin {
    pub(crate) fn check(&self) -> Result<(), String> {
        for id in [Some(&self.route), Some(&self.model)]
            .into_iter()
            .chain([self.account.as_ref(), self.binding.as_ref()])
            .flatten()
        {
            if id.is_empty() || id.trim() != id || id.chars().any(char::is_control) {
                return Err("invalid reviewer identifier".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub route: String,
    /// What the user calls it.
    pub name: String,
    pub account: Option<String>,
    /// Whether every model listed is known to run on this machine. A route
    /// that could not be checked is not local.
    pub local: bool,
    /// Discovery is advisory. A manual id need not be listed.
    pub models: Vec<String>,
    /// The listed models known to run on this machine.
    pub local_models: Vec<String>,
    #[serde(skip)]
    pub(crate) ollama: Option<HashMap<String, String>>,
    /// What a pin on an endpoint or a bridge holds as its binding.
    pub binding: Option<String>,
    pub unavailable: Option<String>,
    /// Which kind of failure `unavailable` tells of.
    pub failure: Option<Failure>,
}

pub struct Request<'a> {
    pub policy: &'a str,
    pub input: &'a Value,
    pub schema: &'a Value,
    pub deadline: Instant,
    /// Set once nobody waits for the answer: the reviewer is then ended.
    pub(crate) cancel: Option<crate::short_lived::Cancel>,
}

impl Request<'_> {
    /// Whether nobody waits for the answer any more, or its time is over.
    /// Nothing is sent from then on.
    pub(crate) fn is_over(&self) -> bool {
        Instant::now() >= self.deadline
            || self
                .cancel
                .as_ref()
                .is_some_and(|cancel| cancel.load(std::sync::atomic::Ordering::SeqCst))
    }
}

#[derive(Debug, PartialEq)]
pub struct Response {
    pub model: String,
    pub answer: Value,
    pub usage: Option<Value>,
}

/// Why a review has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    /// Nothing answers at the reviewer's address.
    Offline,
    /// The key or login is missing or was refused.
    SignedOut,
    UnknownModel,
    /// Another model than the pinned one answered.
    AnotherModel,
    /// The endpoint or bridge is no longer what was chosen, so the user has
    /// to choose again.
    Changed,
    TimedOut,
    /// The reply is not what was asked for.
    Malformed,
    /// A quota or a rate is used up.
    Limited,
    /// Anything else, which the reason tells.
    Unavailable,
}

impl Failure {
    /// A runner can keep retrying a quota error until our deadline.
    pub(crate) fn stops_hosted(self) -> bool {
        matches!(self, Self::Limited | Self::Unavailable | Self::TimedOut)
    }
}

/// No verdict: the user is asked, and told the reason. It holds no key and
/// nothing a server or a program wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskUser {
    pub failure: Failure,
    pub reason: String,
}

impl AskUser {
    pub(crate) fn new(failure: Failure, reason: impl Into<String>) -> Self {
        let reason = reason.into();
        Self { failure, reason }
    }

    pub(crate) fn timed_out() -> Self {
        Self::new(Failure::TimedOut, "review timed out")
    }

    fn malformed(reason: impl Into<String>) -> Self {
        Self::new(Failure::Malformed, reason)
    }
}

pub(crate) const QUOTA: &str = "The reviewer reached its usage limit";
pub(crate) fn quota(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "quota",
        "usage limit",
        "rate limit",
        "rate_limit",
        "usage_limit",
        "too many requests",
        "429",
        "limit reached",
        "credit balance",
        "out of credits",
    ]
    .iter()
    .any(|s| lower.contains(s))
}

impl From<String> for AskUser {
    fn from(reason: String) -> Self {
        if reason == QUOTA {
            return Self::new(Failure::Limited, reason);
        }
        Self::new(Failure::Unavailable, reason)
    }
}

impl From<&str> for AskUser {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

/// The transport receives the exact pin even when discovery is unavailable.
pub trait Transport {
    fn routes(&self) -> Vec<Route>;
    fn send(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser>;
}

/// The most a reviewer may write for one verdict, in tokens, where the way
/// it is reached takes a limit. A verdict needs under a hundred. The rest is
/// for a model that thinks before it answers.
pub(crate) const OUTPUT_TOKENS: u32 = 1024;

/// Maximum encoded size of a review reply, including any result envelope.
pub(crate) const REPLY_BYTES: usize = 8192;

/// A text transport must consume its entire reply as one JSON document.
pub fn text_reply(text: &str) -> Result<Value, String> {
    if text.len() > REPLY_BYTES {
        return Err("review reply too large".into());
    }
    document(text)
}

/// Exactly one JSON document, in which no object repeats a key.
fn document(text: &str) -> Result<Value, String> {
    // Value alone keeps the last occurrence of a repeated key. Check
    // the original document before a conflicting verdict can be lost.
    struct Unique;
    impl<'de> Deserialize<'de> for Unique {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(Unique)
        }
    }
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = Self;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("JSON with unique keys")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Self, M::Error> {
            let mut keys = std::collections::HashSet::new();
            while let Some(key) = map.next_key::<String>()? {
                if !keys.insert(key) {
                    return Err(serde::de::Error::custom("duplicate key"));
                }
                map.next_value::<Unique>()?;
            }
            Ok(self)
        }
        fn visit_seq<S: serde::de::SeqAccess<'de>>(self, mut seq: S) -> Result<Self, S::Error> {
            while seq.next_element::<Unique>()?.is_some() {}
            Ok(self)
        }
        fn visit_str<E>(self, _: &str) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
            Ok(self)
        }
        fn visit_unit<E>(self) -> Result<Self, E> {
            Ok(self)
        }
    }
    serde_json::from_str::<Unique>(text)
        .and_then(|_| serde_json::from_str(text))
        .map_err(|_| "expected exactly one JSON response".into())
}

/// Text-only agents may wrap the entire document in one Markdown fence.
pub fn unstructured_reply(text: &str) -> Result<Value, String> {
    if text.len() > REPLY_BYTES {
        return Err("review reply too large".into());
    }
    let Some(fenced) = text.trim().strip_prefix("```") else {
        return text_reply(text);
    };
    let invalid = "expected one JSON code block";
    let (language, body) = fenced.split_once('\n').ok_or(invalid)?;
    let (document, end) = body.rsplit_once('\n').ok_or(invalid)?;
    if !matches!(language.trim_end(), "" | "json") || end.trim() != "```" {
        return Err(invalid.into());
    }
    text_reply(document)
}

pub fn review(
    transport: &dyn Transport,
    pin: &Pin,
    request: &Request,
) -> Result<Response, AskUser> {
    pin.check()?;
    let schema =
        jsonschema::validator_for(request.schema).map_err(|_| "invalid reviewer schema")?;
    let in_time = || {
        if Instant::now() >= request.deadline {
            Err(AskUser::timed_out())
        } else {
            Ok(())
        }
    };
    if request.is_over() {
        return Err(AskUser::timed_out());
    }
    let response = transport.send(pin, request);
    in_time()?;
    let response = response?;
    if response.model != pin.model {
        return Err(AskUser::new(
            Failure::AnotherModel,
            "another model answered the review",
        ));
    }
    if !schema.is_valid(&response.answer) {
        return Err(AskUser::malformed("review did not match the schema"));
    }
    in_time()?;
    Ok(response)
}

pub(crate) struct Harnesses<'a> {
    pub registry: &'a Registry,
    pub home: &'a Path,
    pub vars: &'a HashMap<String, String>,
    pub accounts: &'a Accounts,
    pub managed: fn(&HashMap<String, String>) -> bool,
}

/// A finished digest as text.
pub(crate) fn digest(hash: sha2::Sha256) -> String {
    use sha2::Digest;
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl Harnesses<'_> {
    pub(crate) fn directory(
        &self,
        id: &str,
        name: Option<&str>,
    ) -> Result<Option<PathBuf>, String> {
        let Some(name) = name else { return Ok(None) };
        let dir = self
            .accounts
            .list
            .get(name)
            .and_then(|a| a.directories.of(id))
            .ok_or("reviewer account has no directory for this harness")?;
        Ok(Some(crate::account::expand(self.home, dir)))
    }

    fn environment(&self, h: &dyn Harness, dir: Option<&Path>) -> HashMap<String, String> {
        let mut vars = self.vars.clone();
        if let Some(dir) = dir {
            for &key in h.reviewer_login_vars() {
                vars.remove(key);
            }
            vars.insert(
                h.describe().dir_var.to_string(),
                dir.to_string_lossy().into_owned(),
            );
        }
        vars
    }

    fn choose<'a>(
        &'a self,
        id: &str,
        dir: Option<&Path>,
        vars: &HashMap<String, String>,
    ) -> Result<judge::Chosen<'a>, AskUser> {
        let harness = self
            .registry
            .adapter_for(id)
            .filter(|h| h.source().is_none())
            .ok_or("reviewer is unavailable")?;
        if harness.judge().is_none() {
            return Err(AskUser::new(
                Failure::Offline,
                "no isolated reviewer invocation",
            ));
        }
        if harness.detect(vars).is_none() {
            return Err(AskUser::new(Failure::Offline, "reviewer is not installed"));
        }
        let signed_in = harness.signed_in(&AccountCtx {
            home: self.home,
            vars,
            keychain: &crate::setup::keychain_holds,
        });
        if signed_in != Some(true) {
            return Err(AskUser::new(
                Failure::SignedOut,
                "reviewer is not signed in",
            ));
        }
        // With no cross-harness directories choose can only return this route.
        judge::choose(
            self.registry,
            vars,
            &judge::Account {
                harness: id,
                config_dir: dir,
                dirs: None,
            },
            self.home,
            &|h, _| h.id() == id,
        )
        // The runner cannot carry the login into its isolated home.
        .map_err(|_| {
            AskUser::new(
                Failure::SignedOut,
                "the reviewer has no usable login for an isolated review",
            )
        })
    }

    /// Bind consent to the effective login, excluding unrelated changes
    /// to the shell environment and executable.
    pub(crate) fn identity(&self, pin: &Pin) -> Option<String> {
        use sha2::{Digest, Sha256};
        let h = self.registry.adapter_for(&pin.route)?;
        let dir = self.directory(&pin.route, pin.account.as_deref()).ok()?;
        let vars = self.environment(h, dir.as_deref());
        let ctx = AccountCtx {
            home: self.home,
            vars: &vars,
            keychain: &crate::setup::keychain_holds,
        };
        if h.signed_in(&ctx) != Some(true) {
            return None;
        }
        let login = h.reviewer_account(&ctx)?;
        let mut hash = Sha256::new();
        hash.update(format!("{dir:?} {login}"));
        for key in h.reviewer_login_vars() {
            hash.update(format!("{key} {:?}", vars.get(*key)));
        }
        Some(digest(hash))
    }

    /// A digest of what a review for a built-in harness's `pin` runs as: its
    /// binary, environment and login. It changes as the user signs in as
    /// another or changes the harness, and not as a login renews itself.
    pub(crate) fn standing(&self, pin: &Pin) -> Result<String, AskUser> {
        use sha2::{Digest, Sha256};
        let dir = self.directory(&pin.route, pin.account.as_deref())?;
        let harness = self
            .registry
            .adapter_for(&pin.route)
            .ok_or("unknown reviewer route")?;
        let vars = self.environment(harness, dir.as_deref());
        let binary = harness
            .detect(&vars)
            .ok_or_else(|| AskUser::new(Failure::Offline, "reviewer is not installed"))?;
        let ctx = AccountCtx {
            home: self.home,
            vars: &vars,
            keychain: &crate::setup::keychain_holds,
        };
        let meta = std::fs::metadata(&binary).ok();
        let ordered: std::collections::BTreeMap<_, _> = vars.iter().collect();
        let mut hash = Sha256::new();
        hash.update(format!(
            "{pin:?} {binary:?} {:?} {:?} {:?} {ordered:?} {}",
            meta.as_ref().map(|meta| meta.len()),
            meta.as_ref().and_then(|meta| meta.modified().ok()),
            harness.signed_in(&ctx),
            harness.reviewer_login(&ctx),
        ));
        if let Some(preparation) = harness.judge().and_then(|runner| runner.preparation()) {
            // A waiting print process has already read its user settings.
            let folder = crate::account::harness_dir(harness.describe(), self.home, None, &vars);
            for file in preparation.files {
                let meta = std::fs::metadata(folder.join(file)).ok();
                hash.update(format!("{:?}", meta.map(|m| (m.len(), m.modified().ok()))));
            }
        }
        Ok(digest(hash))
    }

    pub(crate) fn prepare_judge(
        &self,
        pin: &Pin,
        deadline: Instant,
        cancel: crate::short_lived::Cancel,
    ) -> Result<Box<dyn judge::Waiting>, String> {
        pin.check()?;
        if pin.model.starts_with('-') {
            return Err("a reviewer model cannot be a command line option".into());
        }
        let dir = self.directory(&pin.route, pin.account.as_deref())?;
        let harness = self
            .registry
            .adapter_for(&pin.route)
            .ok_or("unknown reviewer route")?;
        let vars = self.environment(harness, dir.as_deref());
        let chosen = self
            .choose(&pin.route, dir.as_deref(), &vars)
            .map_err(|why| why.reason)?;
        let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = folder.path().to_owned();
        let preparation = chosen
            .runner
            .preparation()
            .ok_or("reviewer cannot be prepared")?;
        (preparation.start)(
            &RunCtx {
                home: self.home,
                vars: &vars,
                config_dir: chosen.config_dir.as_deref(),
                folder: &path,
                deadline,
                models: &[Cow::Owned(pin.model.clone())],
                exact: true,
                cancel: Some(cancel),
            },
            folder,
        )
    }

    /// The isolated profile an added route's reviewer runs with.
    pub(crate) fn isolated(
        &self,
        pin: &Pin,
        scratch: &Path,
        cwd: &Path,
        request: &Request,
    ) -> Result<opencode::Prepared, String> {
        let dir = self.directory(&pin.route, pin.account.as_deref())?;
        let harness = self
            .registry
            .adapter_for(&pin.route)
            .ok_or("unknown reviewer route")?;
        opencode::prepare(
            self,
            harness,
            dir.as_deref(),
            scratch,
            cwd,
            Some((&pin.model, request)),
            None,
        )
    }

    fn added<T>(
        &self,
        h: &dyn Harness,
        dir: Option<&Path>,
        review: Option<(&str, &Request)>,
        run: impl FnOnce(opencode::Launch, &Path) -> Result<T, String>,
    ) -> Result<T, String> {
        let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
        let cwd = scratch.path().join("work");
        std::fs::create_dir(&cwd).map_err(|e| e.to_string())?;
        let cmd = opencode::launch(self, h, dir, scratch.path(), &cwd, review)?;
        run(cmd, &cwd)
    }

    fn route(
        &self,
        h: &dyn Harness,
        account: Option<String>,
        dir: Option<&Path>,
        cancel: &crate::short_lived::Cancel,
    ) -> Route {
        if h.source().is_some() {
            let mut models = h
                .describe()
                .models
                .iter()
                .map(|m| m.id.to_string())
                .collect();
            let unavailable = (|| -> Result<(), String> {
                let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
                let cwd = scratch.path().join("work");
                std::fs::create_dir(&cwd).map_err(|e| e.to_string())?;
                if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                    return Err("Discovery cancelled".into());
                }
                opencode::prepare(
                    self,
                    h,
                    dir,
                    scratch.path(),
                    &cwd,
                    None,
                    Some(cancel.clone()),
                )?
                .verified()?
                .discover(&cwd, &mut models)
            })()
            .err();
            return Route {
                route: h.id().to_owned(),
                name: h.describe().name.to_string(),
                account,
                local: false,
                models,
                ollama: None,
                local_models: Vec::new(),
                binding: None,
                failure: unavailable
                    .as_ref()
                    .map(|why| AskUser::from(why.clone()).failure),
                unavailable,
            };
        }
        let vars = self.environment(h, dir);
        let refused = self.choose(h.id(), dir, &vars).err();
        let mut route = Route {
            route: h.id().to_owned(),
            name: h.describe().name.to_string(),
            account,
            local: false,
            models: vec![],
            ollama: None,
            local_models: Vec::new(),
            binding: None,
            failure: refused.as_ref().map(|why| why.failure),
            unavailable: refused.map(|why| why.reason),
        };
        if h.detect(&vars).is_none() {
            return route;
        }
        let Ok(folder) = tempfile::tempdir() else {
            route.unavailable = Some("could not create the reviewer scratch directory".into());
            route.failure = Some(Failure::Unavailable);
            return route;
        };
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return route;
        }
        let models = h.reviewer_models(
            &crate::models::ModelsCtx {
                home: Some(self.home),
                env: &vars,
                project: folder.path(),
                config_dir: dir.and_then(Path::to_str),
            },
            cancel,
        );
        match models {
            Ok(models) => route.models = models,
            Err(why) if route.failure.is_none() => {
                route.failure = Some(if quota(&why) {
                    Failure::Limited
                } else {
                    Failure::Unavailable
                });
                route.unavailable = Some("The model list is unavailable.".into());
            }
            Err(_) => {}
        }
        route
    }
}

impl Harnesses<'_> {
    pub(crate) fn scan(
        &self,
        cancel: &crate::short_lived::Cancel,
        include: impl Fn(&str, Option<&str>) -> bool,
    ) -> Vec<Route> {
        let mut result = Vec::new();
        for h in self.registry.adapters() {
            let id = h.id();
            let mut accounts = vec![(None, None)];
            for name in self.accounts.list.keys() {
                if let Ok(Some(dir)) = self.directory(id, Some(name)) {
                    accounts.push((Some(name.clone()), Some(dir)));
                }
            }
            accounts.retain(|(account, _)| {
                include(id, account.as_deref()) && !cancel.load(std::sync::atomic::Ordering::SeqCst)
            });
            if h.source().is_none() {
                result.extend(
                    accounts
                        .into_iter()
                        .map(|(name, dir)| self.route(h, name, dir.as_deref(), cancel)),
                );
            } else {
                std::thread::scope(|scope| {
                    let jobs: Vec<_> = accounts
                        .into_iter()
                        .map(|(name, dir)| {
                            scope.spawn(move || self.route(h, name, dir.as_deref(), cancel))
                        })
                        .collect();
                    result.extend(jobs.into_iter().map(|job| job.join().unwrap()));
                });
            }
        }
        result
    }
}
impl Transport for Harnesses<'_> {
    fn routes(&self) -> Vec<Route> {
        self.scan(&Default::default(), |_, _| true)
    }

    fn send(&self, pin: &Pin, request: &Request) -> Result<Response, AskUser> {
        let dir = self.directory(&pin.route, pin.account.as_deref())?;
        let harness = self
            .registry
            .adapter_for(&pin.route)
            .ok_or("unknown reviewer route")?;
        if harness.source().is_some() {
            let sent = self.added(
                harness,
                dir.as_deref(),
                Some((&pin.model, request)),
                |cmd, cwd| crate::acp::reviewer::send(cmd.command, cwd, &pin.model, request),
            );
            return sent.map_err(AskUser::from);
        }
        if pin.model.starts_with('-') {
            return Err("a reviewer model cannot be a command line option".into());
        }
        let vars = self.environment(harness, dir.as_deref());
        let chosen = self.choose(&pin.route, dir.as_deref(), &vars)?;
        let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
        let ctx = RunCtx {
            home: self.home,
            vars: &vars,
            config_dir: chosen.config_dir.as_deref(),
            folder: folder.path(),
            deadline: request.deadline,
            models: &[Cow::Owned(pin.model.clone())],
            exact: true,
            cancel: request.cancel.clone(),
        };
        if request.is_over() {
            return Err(AskUser::timed_out());
        }
        let ran = chosen.runner.answer(
            &ctx,
            request.policy,
            &request.input.to_string(),
            &request.schema.to_string(),
        )?;
        Ok(Response {
            model: ran.model,
            answer: ran.answer,
            usage: ran.usage,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn one_document_with_an_optional_fence() {
        for wrapper in ["{}", " ```json\r\n{}\r\n``` ", "```\n{}\n```"] {
            let wrap = |body: &str| wrapper.replace("{}", body);
            assert_eq!(unstructured_reply(&wrap("[1]")).unwrap(), json!([1]));
            for bad in ["{} {}", "before {}", "{} after", r#"{"x":1,"x":2}"#] {
                assert!(unstructured_reply(&wrap(bad)).is_err());
            }
        }
        for bad in [
            "```js\n{}\n```",
            "before ```\n{}\n```",
            "```\n{}\n``` after",
            "```\n{}\n```\n```\n{}\n```",
        ] {
            assert!(unstructured_reply(bad).is_err());
        }
        assert!(
            unstructured_reply(&format!("```\n{}0\n```", " ".repeat(REPLY_BYTES - 1))).is_err()
        );
    }

    struct StandIn;
    impl Harness for StandIn {
        fn describe(&self) -> &crate::adapter::Description {
            &crate::codex_harness::CODEX_HARNESS
        }
        fn detect(&self, vars: &HashMap<String, String>) -> Option<PathBuf> {
            (!vars.contains_key("MISSING")).then(|| "fake".into())
        }
        fn launch(
            &self,
            _: &crate::adapter::LaunchCtx,
            _: &str,
        ) -> Result<crate::adapter::Surface, String> {
            unreachable!()
        }
        fn resume(
            &self,
            _: &crate::adapter::LaunchCtx,
            _: &str,
        ) -> Result<crate::adapter::Surface, String> {
            unreachable!()
        }
        fn signed_in(&self, ctx: &AccountCtx) -> Option<bool> {
            Some(ctx.vars.contains_key("CODEX_HOME"))
        }
        fn judge(&self) -> Option<&dyn judge::Runner> {
            Some(self)
        }
        fn models(&self) -> Option<&dyn crate::models::Models> {
            Some(self)
        }
    }
    impl crate::models::Models for StandIn {
        fn read(
            &self,
            ctx: &crate::models::ModelsCtx,
        ) -> Result<crate::models::ModelCatalog, String> {
            assert_eq!(
                ctx.env.get("CODEX_HOME").map(String::as_str),
                ctx.config_dir
            );
            let models = crate::codex_app_server::listed_models(
                &json!({"data":[{"model":"shared"},{"model":"large"}]}),
            )
            .into_iter()
            .map(|(model, _)| model)
            .collect();
            Ok(crate::models::ModelCatalog { models })
        }
    }
    impl judge::Runner for StandIn {
        fn usable(
            &self,
            _: &std::path::Path,
            _: Option<&std::path::Path>,
            vars: &HashMap<String, String>,
        ) -> Result<(), String> {
            if vars.contains_key("NO_FILE") {
                return Err("no usable login file".into());
            }
            Ok(())
        }
        fn answer(
            &self,
            ctx: &RunCtx,
            policy: &str,
            prompt: &str,
            schema: &str,
        ) -> Result<judge::Ran, String> {
            assert!(ctx.exact);
            assert_eq!(ctx.models, ["custom"]);
            assert_eq!(ctx.config_dir.unwrap(), ctx.home.join("work"));
            assert!(ctx.folder.read_dir().unwrap().next().is_none());
            assert!(ctx.deadline > Instant::now());
            assert_eq!((policy, prompt, schema), ("policy", "{}", "true"));
            Ok(judge::Ran {
                model: "custom".into(),
                answer: json!(ctx.folder),
                usage: None,
            })
        }
    }

    #[test]
    fn consent_boundary_known_causes_are_distinct_from_unknown_provider_errors() {
        let registry = Registry::for_test(vec![std::sync::Arc::new(StandIn)]);
        let home = tempfile::tempdir().unwrap();
        let routes = Harnesses {
            managed: |_| false,
            home: home.path(),
            registry: &registry,
            vars: &HashMap::new(),
            accounts: &Default::default(),
        };
        let failure = |reason: &str| {
            let vars = HashMap::from([
                (reason.into(), "yes".into()),
                ("CODEX_HOME".into(), "fixture".into()),
            ]);
            routes.choose("codex", None, &vars).err().unwrap().failure
        };
        assert_eq!(
            (failure("MISSING"), failure("NO_FILE")),
            (Failure::Offline, Failure::SignedOut)
        );
    }

    #[test]
    fn reviewer_keeps_accounts_separate_and_runs_only_the_manual_pin() {
        let registry = Registry::for_test(vec![std::sync::Arc::new(StandIn)]);
        let home = tempfile::tempdir().unwrap();
        let mut accounts = Accounts::default();
        for name in ["work", "personal"] {
            accounts.list.insert(
                name.into(),
                crate::settings::Account {
                    directories: crate::account::Dirs::one(
                        "codex",
                        &home.path().join(name).to_string_lossy(),
                    ),
                    extra: Default::default(),
                },
            );
        }
        let transport = Harnesses {
            managed: |_| false,
            home: home.path(),
            registry: &registry,
            vars: &HashMap::new(),
            accounts: &accounts,
        };
        let routes = transport.routes();
        assert_eq!(routes.len(), 3);
        assert!(routes[0].unavailable.is_some());
        assert_ne!(routes[1].account, routes[2].account);
        for route in &routes[1..] {
            assert!(!route.local && route.unavailable.is_none());
            assert_eq!(route.models, ["shared", "large"]);
        }
        let mut pin = Pin {
            route: "codex".into(),
            account: Some("work".into()),
            model: "custom".into(),
            binding: None,
        };
        let request = Request {
            policy: "policy",
            input: &json!({}),
            schema: &json!(true),
            deadline: Instant::now() + std::time::Duration::from_secs(60),
            cancel: None,
        };
        let first = review(&transport, &pin, &request).unwrap();
        assert!(!Path::new(first.answer.as_str().unwrap()).exists());
        assert_ne!(first, review(&transport, &pin, &request).unwrap());
        for account in [None, Some("gone".into())] {
            pin.account = account;
            assert!(review(&transport, &pin, &request).is_err());
        }
    }

    #[test]
    fn reviewer_reply_limit_counts_bytes_before_parsing() {
        let mut reply = json!("é".repeat((REPLY_BYTES - 2) / 2)).to_string();
        assert!(text_reply(&reply).is_ok());
        reply.push(' ');
        assert!(text_reply(&reply).is_err());
    }

    struct Fake(&'static str, &'static str);
    impl Transport for Fake {
        fn routes(&self) -> Vec<Route> {
            vec![]
        }
        fn send(&self, pin: &Pin, _: &Request) -> Result<Response, AskUser> {
            assert_eq!(pin.model, "manual");
            Ok(Response {
                model: self.0.into(),
                answer: text_reply(self.1)?,
                usage: Some(json!({"tokens":3})),
            })
        }
    }

    #[test]
    fn only_a_timely_exact_answer_passes() {
        let pin = Pin {
            route: "fake".into(),
            account: None,
            model: "manual".into(),
            binding: None,
        };
        let schema = json!({"type":"object","required":["choice"],"properties":{"choice":{"enum":["yes","no"]}},"additionalProperties":false});
        let mut req = Request {
            policy: "choose",
            input: &Value::Null,
            schema: &schema,
            deadline: Instant::now() + std::time::Duration::from_secs(60),
            cancel: None,
        };
        let good = r#"{"choice":"yes"}"#;
        assert_eq!(
            review(&Fake("manual", good), &pin, &req).unwrap().usage,
            Some(json!({"tokens":3}))
        );
        for bad in [
            "{}",
            r#"{"choice":"maybe"}"#,
            r#"{"choice":"yes","extra":0}"#,
            r#"{"choice":"yes"} {}"#,
            r#"{"choice":"no","choice":"yes"}"#,
            "prose",
        ] {
            assert!(review(&Fake("manual", bad), &pin, &req).is_err());
        }
        assert!(review(&Fake("other", good), &pin, &req).is_err());
        req.deadline = Instant::now();
        assert!(review(&Fake("manual", good), &pin, &req).is_err());
    }
}
