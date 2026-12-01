//! The model, the mode and the effort of an ACP agent's session, as its
//! config options say them.
//!
//! An agent lists what a session can be switched between as config
//! options, each a select of values under an id, and says them whole again
//! in each `config_option_update` and in the answer to each change. The
//! options of the categories `model`, `mode` and `thought_level` are read;
//! the last is the effort, whose values may change with the model. An
//! agent that lists no mode option may give its modes the older way, as
//! `modes`, changed with `session/set_mode` and reported in a
//! `current_mode_update`.

use serde_json::Value;

use crate::integrated::cut;

/// The most values a select may offer that are read, and how long a
/// value, a name or a description may be, in bytes. A name or a description
/// is cut to it; an id or a value longer than it is not read, since it
/// goes back to the agent as it was given.
const VALUES_KEEP: usize = 256;
const WORDS_KEEP: usize = 1000;

/// One value of a select.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Entry {
    pub value: String,
    pub name: Option<String>,
    pub description: Option<String>,
}

/// A select: the id a change names, the value it is on, and the values it
/// offers.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Select {
    pub id: String,
    pub current: Option<String>,
    pub values: Vec<Entry>,
}

impl Select {
    pub fn offers(&self, value: &str) -> bool {
        self.values.iter().any(|known| known.value == value)
    }

    pub fn values(&self) -> Vec<String> {
        self.values
            .iter()
            .map(|known| known.value.clone())
            .collect()
    }
}

/// Which of the three a select is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    Model,
    Mode,
    Effort,
}

impl Setting {
    pub fn named(self) -> &'static str {
        match self {
            Setting::Model => "model",
            Setting::Mode => "mode",
            Setting::Effort => "effort",
        }
    }
}

/// What the agent last said of the three.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Config {
    pub model: Option<Select>,
    pub mode: Option<Select>,
    pub effort: Option<Select>,
    /// The mode is the older `modes`, changed with `session/set_mode`.
    pub modes_of_old: bool,
}

impl Config {
    pub fn select(&self, setting: Setting) -> Option<&Select> {
        match setting {
            Setting::Model => self.model.as_ref(),
            Setting::Mode => self.mode.as_ref(),
            Setting::Effort => self.effort.as_ref(),
        }
    }

    pub fn current(&self, setting: Setting) -> Option<String> {
        self.select(setting)?.current.clone()
    }

    /// Takes the config options as the agent says them whole. A category
    /// they no longer hold is gone, but for a mode given the older way.
    pub fn options(&mut self, options: &Value) {
        let Some(options) = options.as_array() else {
            return;
        };
        let found = |category: &str| {
            options
                .iter()
                .filter(|option| option["type"] == "select")
                .find(|option| {
                    option["category"]
                        .as_str()
                        .or_else(|| option["id"].as_str())
                        == Some(category)
                })
                .and_then(select)
        };
        self.model = found("model");
        self.effort = found("thought_level");
        match found("mode") {
            Some(mode) => {
                self.mode = Some(mode);
                self.modes_of_old = false;
            }
            None if self.modes_of_old => {}
            None => self.mode = None,
        }
    }

    /// Takes the older `modes`, where no config option gives the mode.
    pub fn modes(&mut self, modes: &Value) {
        if self.mode.is_some() && !self.modes_of_old {
            return;
        }
        let values: Vec<Entry> = modes["availableModes"]
            .as_array()
            .into_iter()
            .flatten()
            .take(VALUES_KEEP)
            .filter_map(|mode| {
                Some(Entry {
                    value: exact(&mode["id"])?,
                    name: words(&mode["name"]),
                    description: words(&mode["description"]),
                })
            })
            .collect();
        if values.is_empty() {
            return;
        }
        self.mode = Some(Select {
            id: String::new(),
            current: exact(&modes["currentModeId"]),
            values,
        });
        self.modes_of_old = true;
    }

    /// A value the agent says a select is on now.
    pub fn reported(&mut self, setting: Setting, value: &str) {
        let select = match setting {
            Setting::Model => self.model.as_mut(),
            Setting::Mode => self.mode.as_mut(),
            Setting::Effort => self.effort.as_mut(),
        };
        if let Some(select) = select {
            select.current = Some(value.to_string());
        }
    }
}

/// A select option, its values flat or in groups.
fn select(option: &Value) -> Option<Select> {
    let id = exact(&option["id"])?;
    let values = option["options"]
        .as_array()?
        .iter()
        .flat_map(|entry| match entry["options"].as_array() {
            Some(grouped) => grouped.iter().collect::<Vec<_>>(),
            None => vec![entry],
        })
        .take(VALUES_KEEP)
        .filter_map(|entry| {
            Some(Entry {
                value: exact(&entry["value"])?,
                name: words(&entry["name"]),
                description: words(&entry["description"]),
            })
        })
        .collect();
    Some(Select {
        id,
        current: exact(&option["currentValue"]),
        values,
    })
}

/// An id or a value as the agent gave it, where it is not blank and not
/// too long.
fn exact(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.trim().is_empty() && text.len() <= WORDS_KEEP)
        .map(str::to_string)
}

fn words(value: &Value) -> Option<String> {
    let mut text = value.as_str()?.trim().to_string();
    if text.is_empty() {
        return None;
    }
    cut(&mut text, WORDS_KEEP);
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The config options `agy` 1.5.20 gave for a new session, cut down.
    fn agy_options() -> Value {
        json!([
            {"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "gemini-4-neon",
             "options": [{"value": "gemini-4-neon", "name": "Gemini 4 Neon"}, {"value": "gemini-4-carbon", "name": "Gemini 4 Carbon"}]},
            {"id": "thought_level", "name": "Thinking Level", "category": "thought_level", "type": "select", "currentValue": "high",
             "options": [{"value": "low", "name": "Low"}, {"value": "medium", "name": "Medium"}, {"value": "high", "name": "High"}, {"value": "xhigh", "name": "Extra"}]},
            {"id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": "default",
             "options": [{"value": "default", "name": "Default", "description": "Ask before edits and commands, per your permission settings."}, {"value": "plan", "name": "Plan"}]}
        ])
    }

    #[test]
    fn the_three_selects_are_read_by_category() {
        let mut config = Config::default();
        config.options(&agy_options());
        assert_eq!(
            config.current(Setting::Model).as_deref(),
            Some("gemini-4-neon")
        );
        assert_eq!(config.current(Setting::Effort).as_deref(), Some("high"));
        assert_eq!(config.current(Setting::Mode).as_deref(), Some("default"));
        assert_eq!(
            config.effort.as_ref().unwrap().values(),
            ["low", "medium", "high", "xhigh"]
        );
        assert!(config.model.as_ref().unwrap().offers("gemini-4-carbon"));
        assert_eq!(config.mode.as_ref().unwrap().id, "mode");
    }

    #[test]
    fn grouped_values_are_read_and_a_select_given_no_more_is_gone() {
        let mut config = Config::default();
        config.options(&agy_options());
        config.options(&json!([
            {"id": "m", "category": "model", "type": "select", "currentValue": "b",
             "options": [{"group": "g1", "name": "One", "options": [{"value": "a"}]}, {"group": "g2", "name": "Two", "options": [{"value": "b"}]}]},
            {"id": "flag", "category": "_x", "type": "boolean", "currentValue": true}
        ]));
        assert_eq!(config.model.as_ref().unwrap().values(), ["a", "b"]);
        assert_eq!(config.model.as_ref().unwrap().id, "m");
        assert!(config.effort.is_none() && config.mode.is_none());
    }

    #[test]
    fn modes_given_the_older_way_stand_where_no_option_gives_the_mode() {
        let mut config = Config::default();
        config.modes(&json!({"currentModeId": "ask", "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "code", "name": "Code"}]}));
        config.options(&json!([]));
        assert!(config.modes_of_old);
        assert_eq!(config.current(Setting::Mode).as_deref(), Some("ask"));
        config.reported(Setting::Mode, "code");
        assert_eq!(config.current(Setting::Mode).as_deref(), Some("code"));
        // Config options that give the mode win.
        config.options(&agy_options());
        assert!(!config.modes_of_old);
        config.modes(&json!({"currentModeId": "ask", "availableModes": [{"id": "ask"}]}));
        assert_eq!(config.current(Setting::Mode).as_deref(), Some("default"));
    }

    #[test]
    fn values_are_kept_as_the_agent_gave_them_and_one_too_long_is_not_read() {
        let long = "m".repeat(WORDS_KEEP + 1);
        let mut config = Config::default();
        config.options(&json!([
            {"id": "model", "category": "model", "type": "select", "currentValue": " spaced ",
             "options": [{"value": " spaced ", "name": "  Spaced  "}, {"value": long}]}
        ]));
        let model = config.model.unwrap();
        assert_eq!(model.current.as_deref(), Some(" spaced "));
        assert_eq!(model.values(), [" spaced "]);
        assert_eq!(model.values[0].name.as_deref(), Some("Spaced"));
    }
}
