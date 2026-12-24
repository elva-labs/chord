//! What an ACP agent asks of the user, read into the choices and questions
//! of the integrated sessions, and the answers that go back.
//!
//! A permission request offers options of four kinds: allow once, allow
//! always, reject once and reject always. Each kind the window has a choice
//! for maps to it, and only to an option the agent really offered: allow
//! once to [`Choice::Allow`], allow always to [`Choice::AllowAlways`], with
//! the option's own name as what it keeps, and reject once to
//! [`Choice::Deny`]. Rejecting always has no choice of its own and is not
//! offered. [`Choice::Cancel`] is always offered: it answers `cancelled`
//! and stops the turn. A request whose options hold no reject once that
//! can be told apart from the rest is never put to the user.
//!
//! A question comes as a form, `elicitation/create`, whose schema is an
//! object of flat properties. Each property is a question: a string with
//! `oneOf` or `anyOf` choices of `const` and `title`, or with an `enum`; an
//! array of such choices for more than one pick; a yes or no; or a string
//! of the user's own words. A string property named after another with
//! `_other` added is room for the user's own words beside that one's
//! choices. A question none of whose properties the schema lists as
//! required may be left blank, and is then left out of the answer; one that
//! is listed must be answered. A question whose choice is listed offers its
//! choices alone, and one whose room for own words alone is listed takes
//! only words. A form of any other shape is not read, nor one whose choices
//! for a question share a label, since the window answers by label.

use std::cmp::Ordering;

use serde_json::{json, Map, Value};

use crate::integrated::{cut, Choice, Offer, Question, QuestionOption};

/// The most questions a form may hold, and choices a question may offer,
/// to be put to the user.
const QUESTIONS_KEEP: usize = 16;
const CHOICES_KEEP: usize = 64;

/// How long a question, a choice or an option's name may be, in bytes.
const WORDS_KEEP: usize = 1000;

/// The suffix of a property that holds the user's own words for another.
const OTHER: &str = "_other";

/// The answers a permission request takes: each choice with the option
/// that carries it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Options {
    pub picks: Vec<(Choice, String)>,
    pub offers: Vec<Offer>,
}

impl Options {
    /// The answer a choice makes, for one that was offered.
    pub fn answer(&self, choice: Choice) -> Option<Value> {
        if choice == Choice::Cancel {
            return Some(cancelled());
        }
        let (_, option) = self.picks.iter().find(|(pick, _)| *pick == choice)?;
        Some(selected(option))
    }

    /// The answer that refuses: the agent's own option for refusing once.
    pub fn refusal(&self) -> Value {
        self.answer(Choice::Deny).unwrap_or_else(cancelled)
    }
}

/// The answer that picks an option.
pub(super) fn selected(option: &str) -> Value {
    json!({ "outcome": { "outcome": "selected", "optionId": option } })
}

/// The answer to a permission request whose turn stopped, or that nobody
/// will answer.
pub(super) fn cancelled() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

/// What a permission request's options offer, or why it is not put to
/// the user: it offers no refusal to map to, or nothing to allow. An option
/// whose id the agent gave to options of more than one kind is left out,
/// since picking it may mean either.
pub(super) fn options(options: &Value, label: &str) -> Result<Options, &'static str> {
    let listed: Vec<(&str, &str, Option<String>)> = options
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| {
            Some((
                option["optionId"].as_str()?,
                option["kind"].as_str()?,
                option["name"].as_str().map(words),
            ))
        })
        .collect();
    let plain = |id: &str, kind: &str| {
        listed
            .iter()
            .all(|(other, other_kind, _)| *other != id || *other_kind == kind)
    };
    let first = |kind: &str| {
        listed
            .iter()
            .find(|(id, of, _)| *of == kind && !id.is_empty() && plain(id, kind))
    };
    let deny = first("reject_once").ok_or("it offers no way to refuse it once")?;
    let mut picks = vec![];
    let mut offers = vec![];
    if let Some((id, _, _)) = first("allow_once") {
        picks.push((Choice::Allow, id.to_string()));
        offers.push(Offer {
            choice: Choice::Allow,
            remembers: None,
            message: false,
        });
    }
    if let Some((id, _, name)) = first("allow_always") {
        picks.push((Choice::AllowAlways, id.to_string()));
        offers.push(Offer {
            choice: Choice::AllowAlways,
            remembers: Some(match name.as_deref().filter(|name| !name.is_empty()) {
                Some(name) => format!("{name}, as {label}{}", Offer::AGENT_KEEPS),
                None => format!("this, as {label}{}", Offer::AGENT_KEEPS),
            }),
            message: false,
        });
    }
    if picks.is_empty() {
        return Err("it offers nothing to allow");
    }
    picks.push((Choice::Deny, deny.0.to_string()));
    for choice in [Choice::Deny, Choice::Cancel] {
        offers.push(Offer {
            choice,
            remembers: None,
            message: false,
        });
    }
    Ok(Options { picks, offers })
}

/// One question of a form, as the answer names it.
#[derive(Debug, Clone, PartialEq)]
enum Field {
    /// Choices, one or more picked, each going back as its value; `other`
    /// the property for the user's own words, where there is one.
    Choices {
        key: String,
        values: Vec<Value>,
        many: bool,
        other: Option<String>,
    },
    /// Yes or no.
    YesNo { key: String },
    /// The user's own words.
    Words { key: String },
}

/// A form as it is answered: its questions, and the properties the
/// answer must hold.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Form {
    fields: Vec<Field>,
    required: Vec<String>,
}

/// The labels a yes or no question offers.
const YES: &str = "Yes";
const NO: &str = "No";

/// A form's questions, or why it cannot be put to the user.
pub(super) fn form(params: &Value) -> Result<(Vec<Question>, Form), String> {
    if params["mode"] != "form" {
        return Err("it is not a form".into());
    }
    let schema = &params["requestedSchema"];
    let properties = match (&schema["type"], &schema["properties"]) {
        (type_, Value::Object(properties)) if type_ == "object" => properties,
        _ => return Err("its form has no properties".into()),
    };
    let required: Vec<String> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|key| properties.contains_key(*key))
        .map(str::to_string)
        .collect();
    let listed = |key: &str| required.iter().any(|known| known == key);
    let mut keys: Vec<&String> = properties.keys().collect();
    keys.sort_by(|a, b| natural(a, b));
    let mut questions = vec![];
    let mut fields = vec![];
    for key in &keys {
        // Room for the user's own words beside another question's choices
        // goes with that question.
        if let Some(of) = key.strip_suffix(OTHER) {
            if properties.get(of).is_some_and(chooses) && properties[*key]["type"] == "string" {
                continue;
            }
        }
        let property = &properties[*key];
        let title = text(&property["title"])
            .or_else(|| text(&property["description"]))
            .or_else(|| {
                (keys.len() == 1)
                    .then(|| text(&params["message"]))
                    .flatten()
            })
            .unwrap_or_else(|| key.to_string());
        let other = Some(format!("{key}{OTHER}"))
            .filter(|other| properties.get(other).is_some_and(|p| p["type"] == "string"));
        let optional = !listed(key) && !other.as_deref().is_some_and(listed);
        // The window sends picks or words, never both, so a form that
        // requires both cannot be answered.
        if listed(key) && other.as_deref().is_some_and(listed) && chooses(property) {
            return Err(format!(
                "the question {key:?} requires both a choice and words of the user's own"
            ));
        }
        // A question whose choice is required takes no words of the user's
        // own, and one whose own words alone are required takes only those.
        let other = other.filter(|_| !listed(key));
        let (field, options, many, own) = if let Some(words) = other
            .as_ref()
            .filter(|other| chooses(property) && listed(other))
        {
            (Field::Words { key: words.clone() }, vec![], false, true)
        } else if chooses(property) {
            let many = property["type"] == "array";
            let choices = if many {
                choices(&property["items"])
            } else {
                choices(property)
            };
            let Some(choices) = choices.filter(|c| !c.is_empty() && c.len() <= CHOICES_KEEP) else {
                return Err(format!(
                    "the question {key:?} has no choices that can be read"
                ));
            };
            let (values, options): (Vec<Value>, Vec<QuestionOption>) = choices.into_iter().unzip();
            let mut labels: Vec<&str> =
                options.iter().map(|option| option.label.as_str()).collect();
            labels.sort_unstable();
            if labels.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err(format!(
                    "the question {key:?} offers two choices that read alike"
                ));
            }
            let own = other.is_some();
            (
                Field::Choices {
                    key: key.to_string(),
                    values,
                    many,
                    other,
                },
                options,
                many,
                own,
            )
        } else if property["type"] == "boolean" {
            let options = [YES, NO]
                .map(|label| QuestionOption {
                    label: label.into(),
                    description: None,
                })
                .to_vec();
            (
                Field::YesNo {
                    key: key.to_string(),
                },
                options,
                false,
                false,
            )
        } else if property["type"] == "string" && plain_string(property) {
            (
                Field::Words {
                    key: key.to_string(),
                },
                vec![],
                false,
                true,
            )
        } else {
            return Err(format!(
                "the question {key:?} is of a kind Chord does not show"
            ));
        };
        questions.push(Question {
            header: None,
            question: title,
            options,
            multiple: many,
            secret: false,
            other: own,
            optional,
        });
        fields.push(field);
    }
    if fields.is_empty() || fields.len() > QUESTIONS_KEEP {
        return Err("its form holds no questions, or too many".into());
    }
    Ok((questions, Form { fields, required }))
}

impl Form {
    /// The content that answers the form, each question's answer the
    /// labels picked or the user's own words as typed. A question left
    /// unanswered, or answered only with blanks, is left out, and is an
    /// error where the form requires it.
    pub fn content(
        &self,
        questions: &[Question],
        answers: &[Vec<String>],
    ) -> Result<Value, String> {
        let mut content = Map::new();
        for ((field, question), answer) in self.fields.iter().zip(questions).zip(answers) {
            let answer: Vec<&str> = answer
                .iter()
                .map(String::as_str)
                .filter(|said| !said.trim().is_empty())
                .collect();
            if answer.is_empty() {
                continue;
            }
            let value_of = |label: &str| {
                question
                    .options
                    .iter()
                    .position(|option| option.label == label)
            };
            match field {
                Field::Choices {
                    key,
                    values,
                    many,
                    other,
                } => {
                    let picked: Vec<Value> = answer
                        .iter()
                        .filter_map(|label| value_of(label).map(|at| values[at].clone()))
                        .collect();
                    let own: Vec<&str> = answer
                        .iter()
                        .copied()
                        .filter(|label| value_of(label).is_none())
                        .collect();
                    if *many && !picked.is_empty() {
                        content.insert(key.clone(), Value::Array(picked));
                    } else if let Some(first) = picked.into_iter().next() {
                        content.insert(key.clone(), first);
                    }
                    if let (Some(other), false) = (other, own.is_empty()) {
                        content.insert(other.clone(), json!(own.join("\n")));
                    }
                }
                Field::YesNo { key } => {
                    if let Some(yes) = match answer[0] {
                        YES => Some(true),
                        NO => Some(false),
                        _ => None,
                    } {
                        content.insert(key.clone(), json!(yes));
                    }
                }
                Field::Words { key } => {
                    content.insert(key.clone(), json!(answer.join("\n")));
                }
            }
        }
        for (field, question) in self.fields.iter().zip(questions) {
            let (Field::Choices { key, .. } | Field::YesNo { key } | Field::Words { key }) = field;
            if self.required.contains(key) && !content.contains_key(key) {
                return Err(format!("{:?} has no answer", question.question));
            }
        }
        Ok(json!({ "action": "accept", "content": content }))
    }
}

/// The answer that declines a form, and the one for a form whose turn
/// stopped or that nobody will answer.
pub(super) fn declined() -> Value {
    json!({ "action": "decline" })
}

pub(super) fn dismissed() -> Value {
    json!({ "action": "cancel" })
}

/// Whether a property offers choices: a string with `oneOf`, `anyOf` or
/// `enum`, or an array of one.
fn chooses(property: &Value) -> bool {
    let listed = |value: &Value| {
        value["type"] == "string"
            && (value["oneOf"].is_array() || value["anyOf"].is_array() || value["enum"].is_array())
    };
    listed(property)
        || (property["type"] == "array"
            && (listed(&property["items"]) || property["items"]["anyOf"].is_array()))
}

/// A string with nothing but limits on its length, a pattern or a format.
fn plain_string(property: &Value) -> bool {
    property.as_object().is_some_and(|fields| {
        fields.keys().all(|key| {
            [
                "type",
                "title",
                "description",
                "default",
                "minLength",
                "maxLength",
                "pattern",
                "format",
            ]
            .contains(&key.as_str())
        })
    })
}

/// The choices a string schema offers, each value with its label, or None
/// where one cannot be read.
fn choices(schema: &Value) -> Option<Vec<(Value, QuestionOption)>> {
    if let Some(listed) = schema["oneOf"].as_array().or(schema["anyOf"].as_array()) {
        return listed
            .iter()
            .map(|choice| {
                let value = choice["const"].as_str()?;
                let label = text(&choice["title"]).unwrap_or_else(|| words(value));
                Some((
                    json!(value),
                    QuestionOption {
                        label,
                        description: text(&choice["description"]),
                    },
                ))
            })
            .collect();
    }
    let names = schema["enumNames"].as_array();
    schema["enum"]
        .as_array()?
        .iter()
        .enumerate()
        .map(|(at, value)| {
            let value = value.as_str()?;
            let label = names
                .and_then(|names| text(names.get(at)?))
                .unwrap_or_else(|| words(value));
            Some((
                json!(value),
                QuestionOption {
                    label,
                    description: None,
                },
            ))
        })
        .collect()
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(words)
        .filter(|text| !text.trim().is_empty())
}

/// Words from the agent as the window may show them: cut to a bound.
fn words(text: &str) -> String {
    let mut text = text.trim().to_string();
    cut(&mut text, WORDS_KEEP);
    text
}

/// Keys in the order a person reads them: `q2` before `q10`.
fn natural(a: &str, b: &str) -> Ordering {
    let split = |key: &str| {
        let digits = key.len() - key.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let (head, tail) = key.split_at(key.len() - digits);
        (head.to_string(), tail.parse::<u64>().ok())
    };
    let base = |key: &str| key.strip_suffix(OTHER).unwrap_or(key).to_string();
    let (a_head, a_number) = split(&base(a));
    let (b_head, b_number) = split(&base(b));
    a_head
        .cmp(&b_head)
        .then(a_number.cmp(&b_number))
        .then(a.len().cmp(&b.len()))
        .then(a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antigravity_s_two_options_offer_allow_deny_and_cancel_and_nothing_always() {
        let read = options(
            &json!([
                {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
            ]),
            "Antigravity CLI",
        )
        .unwrap();
        let choices: Vec<Choice> = read.offers.iter().map(|offer| offer.choice).collect();
        assert_eq!(choices, [Choice::Allow, Choice::Deny, Choice::Cancel]);
        assert_eq!(read.answer(Choice::Allow), Some(selected("allow")));
        assert_eq!(read.answer(Choice::Deny), Some(selected("deny")));
        assert_eq!(read.answer(Choice::Cancel), Some(cancelled()));
        assert_eq!(read.answer(Choice::AllowAlways), None);
        assert_eq!(read.answer(Choice::AllowSession), None);
    }

    #[test]
    fn an_always_option_maps_with_its_own_name_and_rejecting_always_is_not_offered() {
        let read = options(
            &json!([
                {"optionId": "a", "name": "Allow", "kind": "allow_once"},
                {"optionId": "aa", "name": "Always allow rm", "kind": "allow_always"},
                {"optionId": "ra", "name": "Never", "kind": "reject_always"},
                {"optionId": "r", "name": "Deny", "kind": "reject_once"},
            ]),
            "Agent",
        )
        .unwrap();
        let always = &read.offers[1];
        assert_eq!(always.choice, Choice::AllowAlways);
        assert_eq!(
            always.remembers.as_deref(),
            Some("Always allow rm, as Agent keeps it")
        );
        assert_eq!(read.answer(Choice::AllowAlways), Some(selected("aa")));
        assert_eq!(read.refusal(), selected("r"));
        assert!(!read.picks.iter().any(|(_, id)| id == "ra"));
    }

    #[test]
    fn options_that_cannot_refuse_or_that_share_an_id_are_not_put_to_the_user() {
        let only_allow = json!([
            {"optionId": "yes", "kind": "allow_once"},
            {"optionId": "always", "kind": "allow_always"},
        ]);
        assert!(options(&only_allow, "A").is_err());
        let only_always_reject = json!([
            {"optionId": "yes", "kind": "allow_once"},
            {"optionId": "never", "kind": "reject_always"},
        ]);
        assert!(options(&only_always_reject, "A").is_err());
        let shared = json!([
            {"optionId": "x", "kind": "allow_once"},
            {"optionId": "x", "kind": "reject_once"},
        ]);
        assert!(options(&shared, "A").is_err());
        let only_deny = json!([{"optionId": "no", "kind": "reject_once"}]);
        assert!(options(&only_deny, "A").is_err());
        for malformed in [json!(null), json!("x"), json!([1, {"kind": "allow_once"}])] {
            assert!(options(&malformed, "A").is_err());
        }
    }

    /// The form `agy` 1.5.20 sent for a question with two choices.
    fn agy_form() -> Value {
        json!({
            "sessionId": "s", "toolCallId": "call_1127", "mode": "form",
            "message": "The agent has a question.",
            "requestedSchema": {"type": "object", "properties": {
                "q1": {"type": "string", "title": "Which color do you prefer?",
                       "oneOf": [{"const": "1", "title": "Red"}, {"const": "2", "title": "Blue"}]},
                "q1_other": {"type": "string", "title": "Other",
                             "description": "Optional free-form answer to: Which color do you prefer?"}
            }}
        })
    }

    #[test]
    fn antigravity_s_form_is_one_question_with_room_for_the_user_s_own_words() {
        let (questions, form) = form(&agy_form()).unwrap();
        assert_eq!(questions.len(), 1);
        let question = &questions[0];
        assert_eq!(question.question, "Which color do you prefer?");
        let labels: Vec<&str> = question.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["Red", "Blue"]);
        assert!(question.other && !question.multiple && !question.secret);
        assert_eq!(
            form.content(&questions, &[vec!["Blue".into()]]).unwrap(),
            json!({"action": "accept", "content": {"q1": "2"}})
        );
        assert_eq!(
            form.content(&questions, &[vec!["Green, please".into()]])
                .unwrap(),
            json!({"action": "accept", "content": {"q1_other": "Green, please"}})
        );
    }

    #[test]
    fn several_questions_come_in_the_order_they_are_numbered() {
        let mut properties = Map::new();
        for n in [10, 2, 1] {
            properties.insert(
                format!("q{n}"),
                json!({"type": "string", "title": format!("Q{n}"), "enum": ["a", "b"]}),
            );
        }
        properties.insert(
            "pick".into(),
            json!({"type": "array", "title": "Pick", "items": {"anyOf": [{"const": "x", "title": "X"}, {"const": "y", "title": "Y"}]}}),
        );
        properties.insert("ok".into(), json!({"type": "boolean", "title": "OK?"}));
        properties.insert("why".into(), json!({"type": "string", "maxLength": 50}));
        let params = json!({"mode": "form", "message": "m", "requestedSchema": {"type": "object", "properties": properties}});
        let (questions, form) = form(&params).unwrap();
        let titles: Vec<&str> = questions.iter().map(|q| q.question.as_str()).collect();
        assert_eq!(titles, ["OK?", "Pick", "Q1", "Q2", "Q10", "why"]);
        assert!(questions[1].multiple);
        assert!(questions[5].other && questions[5].options.is_empty());
        let content = form.content(
            &questions,
            &[
                vec!["No".into()],
                vec!["X".into(), "Y".into()],
                vec!["b".into()],
                vec![],
                vec!["a".into()],
                vec!["Because".into()],
            ],
        );
        assert_eq!(
            content.unwrap(),
            json!({"action": "accept", "content": {"ok": false, "pick": ["x", "y"], "q1": "b", "q10": "a", "why": "Because"}})
        );
    }

    #[test]
    fn a_form_of_a_shape_not_known_is_not_read() {
        let shaped = |property: Value| json!({"mode": "form", "message": "m", "requestedSchema": {"type": "object", "properties": {"a": property}}});
        for property in [
            json!({"type": "number", "title": "How many?"}),
            json!({"type": "object", "properties": {}}),
            json!({"type": "string", "oneOf": [{"title": "no const"}]}),
            json!({"type": "string", "oneOf": []}),
            json!({"type": "string", "unknownKeyword": 1}),
        ] {
            assert!(form(&shaped(property.clone())).is_err(), "{property}");
        }
        assert!(form(&json!({"mode": "url", "url": "https://x"})).is_err());
        assert!(form(&json!({"mode": "form", "requestedSchema": {"type": "object"}})).is_err());
        let many: Map<String, Value> = (0..=QUESTIONS_KEEP)
            .map(|n| (format!("q{n}"), json!({"type": "string"})))
            .collect();
        assert!(form(
            &json!({"mode": "form", "requestedSchema": {"type": "object", "properties": many}})
        )
        .is_err());
    }

    #[test]
    fn a_form_that_offers_choices_that_read_alike_is_not_read() {
        let alike = |a: String, b: String| {
            json!({"mode": "form", "requestedSchema": {"type": "object", "properties": {"q": {
                "type": "string", "oneOf": [{"const": "1", "title": a}, {"const": "2", "title": b}]
            }}}})
        };
        assert!(form(&alike("Red".into(), " Red ".into())).is_err());
        let long = "x".repeat(WORDS_KEEP);
        assert!(form(&alike(format!("{long}a"), format!("{long}b"))).is_err());
        assert!(form(&alike("Red".into(), "Blue".into())).is_ok());
    }

    #[test]
    fn only_questions_the_form_does_not_require_may_be_left_blank() {
        let params = json!({"mode": "form", "requestedSchema": {"type": "object",
        "required": ["name", "ok", "unknown"],
        "properties": {
            "name": {"type": "string", "title": "Name"},
            "ok": {"type": "boolean", "title": "OK?"},
            "notes": {"type": "string", "title": "Notes"}
        }}});
        let (questions, form) = form(&params).unwrap();
        let optional: Vec<(&str, bool)> = questions
            .iter()
            .map(|q| (q.question.as_str(), q.optional))
            .collect();
        assert_eq!(optional, [("Name", false), ("Notes", true), ("OK?", false)]);
        assert_eq!(
            form.content(&questions, &[vec!["Al".into()], vec![], vec!["Yes".into()]])
                .unwrap(),
            json!({"action": "accept", "content": {"name": "Al", "ok": true}})
        );
        let error = form
            .content(&questions, &[vec![" ".into()], vec![], vec!["No".into()]])
            .unwrap_err();
        assert!(error.starts_with(r#""Name" has no answer"#), "{error}");
    }

    #[test]
    fn a_question_whose_choice_is_required_offers_its_choices_alone() {
        let mut required = agy_form();
        required["requestedSchema"]["required"] = json!(["q1"]);
        let (questions, form) = form(&required).unwrap();
        assert!(!questions[0].optional && !questions[0].other);
        assert_eq!(questions[0].options.len(), 2);
        assert!(form
            .content(&questions, &[vec![]])
            .unwrap_err()
            .contains("has no answer"));
        assert_eq!(
            form.content(&questions, &[vec!["Red".into()]]).unwrap(),
            json!({"action": "accept", "content": {"q1": "1"}})
        );
        let (questions, _) = super::form(&agy_form()).unwrap();
        assert!(questions[0].optional && questions[0].other);
    }

    #[test]
    fn a_form_that_requires_both_a_choice_and_own_words_is_not_read() {
        let mut both = agy_form();
        both["requestedSchema"]["required"] = json!(["q1", "q1_other"]);
        assert!(form(&both)
            .unwrap_err()
            .contains("requires both a choice and words"));
    }

    #[test]
    fn a_question_whose_own_words_alone_are_required_takes_only_words() {
        let mut required = agy_form();
        required["requestedSchema"]["required"] = json!(["q1_other"]);
        let (questions, form) = form(&required).unwrap();
        let question = &questions[0];
        assert!(!question.optional && question.other && question.options.is_empty());
        assert_eq!(question.question, "Which color do you prefer?");
        assert_eq!(
            form.content(&questions, &[vec!["Green".into()]]).unwrap(),
            json!({"action": "accept", "content": {"q1_other": "Green"}})
        );
        assert!(form
            .content(&questions, &[vec![" ".into()]])
            .unwrap_err()
            .contains("has no answer"));
    }

    #[test]
    fn the_user_s_own_words_go_back_as_typed_and_blanks_are_left_out() {
        let (questions, form) = form(&agy_form()).unwrap();
        assert_eq!(
            form.content(&questions, &[vec!["  Green\n".into(), " ".into()]])
                .unwrap(),
            json!({"action": "accept", "content": {"q1_other": "  Green\n"}})
        );
        assert_eq!(
            form.content(&questions, &[vec!["  ".into()]]).unwrap(),
            json!({"action": "accept", "content": {}})
        );
    }
}
