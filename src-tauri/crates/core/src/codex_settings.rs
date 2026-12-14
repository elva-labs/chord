//! Codex's own settings a session is set to beyond the model, the mode and
//! the effort: its speed, how much of its reasoning it summarises, and its
//! web search.
//!
//! The speed is Codex's service tier. Each model lists the tiers it offers
//! beside the standard one, Fast among them, and `turn/start` takes the
//! tier and the summary for that turn and the turns after it. Web search is
//! a setting of the thread's configuration alone, which Codex reads when it
//! starts, resumes or forks a thread, so a change of it applies from the
//! session's next start.
//!
//! Each compares against Codex's own default, so a setting the user's
//! configuration makes shows as set from the start: Fast is never on
//! without its chip. Nothing is sent for a setting that was not chosen,
//! and a chosen speed the model does not offer runs at the standard one.
//!
//! Codex keeps a turn's tier and summary with the thread and takes them up
//! again when it resumes it, so a value chosen is kept and sent even where
//! it is the default, which is what takes back an earlier one.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::integrated::{AgentSetting, AgentValues, ModeInfo};

pub(crate) const SPEED: &str = "speed";
pub(crate) const SUMMARY: &str = "summary";
pub(crate) const SEARCH: &str = "search";

/// The standard tier, as Codex takes it.
const STANDARD: &str = "default";
/// The tier Codex's configuration once named `fast`.
const PRIORITY: &str = "priority";

/// Codex's reasoning summaries, with what each shows.
const SUMMARIES: &[(&str, &str, &str)] = &[
    (
        "auto",
        "Auto",
        "As much of its thinking as Codex finds useful.",
    ),
    ("concise", "Concise", "A short summary of its thinking."),
    ("detailed", "Detailed", "A fuller summary of its thinking."),
    ("none", "None", "No thinking shown."),
];
/// What the models Codex lists run on where nothing sets a summary. Their
/// catalog says so, and the protocol does not pass it on.
const DEFAULT_SUMMARY: &str = "none";

/// Codex's web search modes, in its own words.
const SEARCHES: &[(&str, &str, &str)] = &[
    ("disabled", "Off", "Codex does not search."),
    ("cached", "Cached", "OpenAI's index, no live fetch."),
    ("indexed", "Indexed", "Live pages where the index allows."),
    ("live", "Live", "Searches and reads the live web."),
];
const DEFAULT_SEARCH: &str = "cached";
const LIVE: &str = "live";

/// A tier a model offers beside the standard one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tier {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

/// What a session is set to and what Codex says of it.
#[derive(Debug, Default)]
pub(crate) struct CodexSettings {
    /// What the start or the user chose, by key.
    chosen: AgentValues,
    /// The tiers each model offers, by the model's id.
    tiers: HashMap<String, Vec<Tier>>,
    /// The tier the user's configuration names.
    config_tier: Option<String>,
    /// The tier the thread reported when it started.
    thread_tier: Option<String>,
    config_summary: Option<String>,
    config_search: Option<String>,
    /// The web search the thread was started with.
    started_search: Option<String>,
}

/// The settings a terminal session starts on, each a `key=value` of
/// Codex's configuration for `-c`: those Codex has and that read. A tier
/// is taken as named, since a terminal session's model is not known to
/// offer it until Codex starts.
pub(crate) fn config(values: &AgentValues) -> Vec<String> {
    let chosen = CodexSettings::new(values).chosen;
    let mut flags = Vec::new();
    if let Some(speed) = chosen.get(SPEED) {
        flags.push(format!("service_tier=\"{speed}\""));
    }
    if let Some(summary) = chosen.get(SUMMARY) {
        flags.push(format!("model_reasoning_summary=\"{summary}\""));
    }
    if let Some(search) = chosen.get(SEARCH) {
        flags.push(format!("web_search=\"{search}\""));
    }
    flags
}

/// A tier as Codex names it, the legacy `fast` read as the tier it stands
/// for and none as the standard one.
fn tier_of(value: &Value) -> Option<String> {
    let tier = value.as_str()?.trim();
    match tier {
        "" => None,
        "fast" => Some(PRIORITY.into()),
        tier => Some(tier.to_string()),
    }
}

fn known(list: &[(&str, &str, &str)], value: &str) -> bool {
    list.iter().any(|(known, ..)| *known == value)
}

fn choices(list: &[(&str, &str, &str)]) -> Vec<ModeInfo> {
    list.iter()
        .map(|(value, name, about)| ModeInfo {
            value: value.to_string(),
            name: name.to_string(),
            description: Some(about.to_string()),
        })
        .collect()
}

/// A token Codex could take as a tier: letters, digits and a little
/// punctuation.
fn tier_like(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= crate::integrated::LONGEST_AGENT_SETTING
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl CodexSettings {
    /// The settings a session starts on, those Codex has and that read.
    pub(crate) fn new(start: &AgentValues) -> Self {
        let chosen = start
            .iter()
            .filter(|(key, value)| match key.as_str() {
                SPEED => tier_like(value),
                SUMMARY => known(SUMMARIES, value),
                SEARCH => known(SEARCHES, value),
                _ => false,
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        CodexSettings {
            chosen,
            ..CodexSettings::default()
        }
    }

    /// What a thread is started, resumed or forked with: the standard
    /// speed and the summary where they were chosen, so a resumed thread
    /// does not take up the ones it had before, and the web search. Another
    /// speed waits for the first turn, once the model is known to offer it.
    pub(crate) fn start(&self, params: &mut Value, config: &mut Map<String, Value>) {
        if self
            .chosen
            .get(SPEED)
            .is_some_and(|speed| speed == STANDARD)
        {
            params["serviceTier"] = Value::from(STANDARD);
        }
        for (key, setting) in [(SUMMARY, "model_reasoning_summary"), (SEARCH, "web_search")] {
            if let Some(value) = self.chosen.get(key) {
                config.insert(setting.into(), Value::from(value.as_str()));
            }
        }
    }

    /// The tiers a model list's page names, kept for each model.
    pub(crate) fn read_models(&mut self, page: &Value) {
        for model in page["data"].as_array().into_iter().flatten() {
            let Some(id) = model["model"].as_str().or(model["id"].as_str()) else {
                continue;
            };
            let tiers = model["serviceTiers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|tier| {
                    let id = tier_of(&tier["id"]).filter(|id| id != STANDARD)?;
                    Some(Tier {
                        name: tier["name"]
                            .as_str()
                            .map(str::trim)
                            .filter(|name| !name.is_empty())
                            .unwrap_or(&id)
                            .to_string(),
                        description: tier["description"]
                            .as_str()
                            .map(str::trim)
                            .filter(|about| !about.is_empty())
                            .map(str::to_string),
                        id,
                    })
                })
                .collect();
            self.tiers.insert(id.to_string(), tiers);
        }
    }

    /// What the user's configuration sets, as `config/read` gives it.
    pub(crate) fn read_config(&mut self, config: &Value) {
        self.config_tier = tier_of(&config["service_tier"]);
        self.config_summary = config["model_reasoning_summary"]
            .as_str()
            .filter(|summary| known(SUMMARIES, summary))
            .map(str::to_string);
        self.config_search = configured_search(config);
    }

    /// What the thread said of itself when it started.
    pub(crate) fn started(&mut self, started: &Value) {
        self.thread_tier = tier_of(&started["serviceTier"]);
        self.started_search = self
            .chosen
            .get(SEARCH)
            .cloned()
            .or_else(|| self.config_search.clone());
    }

    fn speed(&self) -> String {
        self.chosen
            .get(SPEED)
            .cloned()
            .or_else(|| self.thread_tier.clone())
            .or_else(|| self.config_tier.clone())
            .unwrap_or_else(|| STANDARD.into())
    }

    fn summary(&self) -> String {
        self.chosen
            .get(SUMMARY)
            .or(self.config_summary.as_ref())
            .cloned()
            .unwrap_or_else(|| DEFAULT_SUMMARY.into())
    }

    fn search(&self) -> String {
        self.chosen
            .get(SEARCH)
            .or(self.config_search.as_ref())
            .cloned()
            .unwrap_or_else(|| DEFAULT_SEARCH.into())
    }

    /// The tier `id` as some model names it.
    fn tier(&self, id: &str) -> Option<&Tier> {
        self.tiers.values().flatten().find(|tier| tier.id == id)
    }

    fn offers(&self, model: Option<&str>, tier: &str) -> bool {
        tier == STANDARD
            || model
                .and_then(|model| self.tiers.get(model))
                .is_some_and(|tiers| tiers.iter().any(|known| known.id == tier))
    }

    /// Whether `value` is a choice of the setting `key`.
    pub(crate) fn takes(&self, key: &str, value: &str) -> bool {
        match key {
            SPEED => value == STANDARD || value == self.speed() || self.tier(value).is_some(),
            SUMMARY => known(SUMMARIES, value),
            SEARCH => known(SEARCHES, value),
            _ => false,
        }
    }

    pub(crate) fn choose(&mut self, key: &str, value: &str) {
        self.chosen.insert(key.to_string(), value.to_string());
    }

    /// What a turn on `model` is sent: the tier and the summary chosen,
    /// each as the model takes it. A model that offers none of the chosen
    /// tier runs at the standard one, and one that does not reason is sent
    /// no summary.
    pub(crate) fn put(&self, params: &mut Value, model: Option<&str>, reasons: bool) {
        if let Some(speed) = self.chosen.get(SPEED) {
            let tier = if self.offers(model, speed) {
                speed.as_str()
            } else {
                STANDARD
            };
            params["serviceTier"] = Value::String(tier.to_string());
        }
        if let Some(summary) = self.chosen.get(SUMMARY).filter(|_| reasons) {
            params["summary"] = Value::String(summary.clone());
        }
    }

    /// Each setting as it now stands, for a session on `model` (named
    /// `model_name`) in `mode`.
    pub(crate) fn listed(
        &self,
        model: Option<&str>,
        model_name: &str,
        reasons: bool,
        mode: Option<&str>,
    ) -> Vec<AgentSetting> {
        vec![
            self.speed_setting(model, model_name),
            self.summary_setting(model_name, reasons),
            self.search_setting(mode),
        ]
    }

    fn speed_setting(&self, model: Option<&str>, model_name: &str) -> AgentSetting {
        let value = self.speed();
        let mut choices = vec![ModeInfo {
            value: STANDARD.into(),
            name: "Standard".into(),
            description: Some("The usual speed and use of your plan.".into()),
        }];
        let offered = model.and_then(|model| self.tiers.get(model));
        let tier_choice = |tier: &Tier| ModeInfo {
            value: tier.id.clone(),
            name: tier.name.clone(),
            description: tier.description.clone(),
        };
        choices.extend(offered.into_iter().flatten().map(tier_choice));
        // A tier chosen that the model does not offer stays a choice, so
        // the menu shows what is set.
        if !choices.iter().any(|choice| choice.value == value) {
            choices.push(match self.tier(&value) {
                Some(tier) => tier_choice(tier),
                None => ModeInfo {
                    value: value.clone(),
                    name: value.clone(),
                    description: None,
                },
            });
        }
        let name = choices
            .iter()
            .find(|choice| choice.value == value)
            .map_or(value.clone(), |choice| choice.name.clone());
        AgentSetting {
            key: SPEED.into(),
            name: "Speed".into(),
            held: (!self.offers(model, &value)).then(|| format!("{model_name} has no {name}")),
            value,
            default: STANDARD.into(),
            unchosen: self.config_tier.clone().unwrap_or_else(|| STANDARD.into()),
            chosen: self.chosen.get(SPEED).cloned(),
            choices,
            later: None,
        }
    }

    fn summary_setting(&self, model_name: &str, reasons: bool) -> AgentSetting {
        AgentSetting {
            key: SUMMARY.into(),
            name: "Summary".into(),
            value: self.summary(),
            default: DEFAULT_SUMMARY.into(),
            unchosen: self
                .config_summary
                .clone()
                .unwrap_or_else(|| DEFAULT_SUMMARY.into()),
            chosen: self.chosen.get(SUMMARY).cloned(),
            choices: choices(SUMMARIES),
            held: (!reasons).then(|| format!("{model_name} takes no reasoning summary")),
            later: None,
        }
    }

    /// Under full access Codex searches the live web where the mode would
    /// search its cache, so cached and live are the same there.
    fn search_setting(&self, mode: Option<&str>) -> AgentSetting {
        let full =
            mode.is_some_and(|mode| mode == "full-access" || mode.contains("danger-full-access"));
        let raw = self.search();
        let runs = |search: &str| {
            if full && (search == DEFAULT_SEARCH || search == LIVE) {
                LIVE.to_string()
            } else {
                search.to_string()
            }
        };
        let mut choices = choices(SEARCHES);
        if full {
            for choice in &mut choices {
                if choice.value == DEFAULT_SEARCH {
                    choice.description = Some("Live while the mode is Full access.".into());
                }
            }
        }
        let started = runs(self.started_search.as_deref().unwrap_or(DEFAULT_SEARCH));
        let until = choices
            .iter()
            .find(|choice| choice.value == started)
            .map_or(started.as_str(), |choice| choice.name.as_str());
        let later = format!("Applies from the session's next start, {until} until then");
        AgentSetting {
            key: SEARCH.into(),
            name: "Web search".into(),
            value: runs(&raw),
            default: runs(DEFAULT_SEARCH),
            unchosen: self
                .config_search
                .clone()
                .unwrap_or_else(|| DEFAULT_SEARCH.into()),
            chosen: self.chosen.get(SEARCH).cloned(),
            choices,
            held: None,
            later: (runs(&raw) != started).then_some(later),
        }
    }
}

/// The web search the user's configuration sets, as Codex resolves it: its
/// own key, else the features that set one.
fn configured_search(config: &Value) -> Option<String> {
    if let Some(search) = config["web_search"].as_str().filter(|s| known(SEARCHES, s)) {
        return Some(search.to_string());
    }
    let feature = |name: &str| config["features"][name] == true;
    if feature("web_search_cached") {
        Some("cached".into())
    } else if feature("web_search_request") {
        Some(LIVE.into())
    } else if feature("web_search_indexed_default") {
        Some("indexed".into())
    } else {
        None
    }
}

#[cfg(test)]
#[path = "codex_settings_tests.rs"]
mod tests;
