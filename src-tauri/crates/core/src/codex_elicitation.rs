//! A form an MCP server asks the user to fill in through Codex, as an
//! `mcpServer/elicitation/request` in `form` mode: a flat object schema
//! whose fields are text, numbers, yes or no, or picks from a list. Each
//! field is drawn as one question, and the answers go back as the
//! content the schema describes. A field the schema does not list as
//! required may be left blank, and is then left out of the content; every
//! field may be when the schema lists none. A required pick of several
//! that may hold none may be left blank too, and goes as an empty list. A
//! form with no fields asks only to go on. Anything else in a form, a nested object or a field of a kind not
//! listed, more fields or choices than are kept, or choices of a field
//! that read alike, since the window answers by label, is not drawn at
//! all, and the form is declined.

use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::integrated::{cut, Question, QuestionOption};

/// The most fields a form may hold, and choices a field may offer, to be
/// drawn.
const FIELDS_KEEP: usize = 16;
const CHOICES_KEEP: usize = 64;

/// How long the words of a question or a choice may be, in bytes.
const WORDS_KEEP: usize = 1000;

/// How many characters of a field's title its chip shows.
const CHIP_KEEP: usize = 28;

/// The largest whole number a number holds exactly, 2^53 - 1.
const EXACT: f64 = 9_007_199_254_740_991.0;

/// The one answer to a form with no fields.
const GO_ON: &str = "Continue";
const YES: &str = "Yes";
const NO: &str = "No";

/// A form a text field's answer takes, as the schema names it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Format {
    Email,
    Uri,
    Date,
    DateTime,
}

impl Format {
    fn read(name: &Value) -> Option<Format> {
        match name.as_str()? {
            "email" => Some(Format::Email),
            "uri" => Some(Format::Uri),
            "date" => Some(Format::Date),
            "date-time" => Some(Format::DateTime),
            _ => None,
        }
    }

    /// The format in words, with an example where one helps.
    fn words(self) -> &'static str {
        match self {
            Format::Email => "An email address",
            Format::Uri => "A web address, such as https://example.com",
            Format::Date => "A date, such as 2026-12-31",
            Format::DateTime => "A date and time, such as 2026-12-31T09:30:00Z",
        }
    }

    /// Whether the text has this format's shape, at a glance: the server
    /// checks it whole.
    fn fits(self, text: &str) -> bool {
        let digits = |part: &str, count: usize| {
            part.len() == count && part.bytes().all(|b| b.is_ascii_digit())
        };
        let date = |text: &str| {
            let parts: Vec<&str> = text.split('-').collect();
            matches!(parts.as_slice(), [year, month, day]
                if digits(year, 4) && digits(month, 2) && digits(day, 2)
                    && (1..=12).contains(&month.parse::<u8>().unwrap_or(0))
                    && (1..=31).contains(&day.parse::<u8>().unwrap_or(0)))
        };
        match self {
            Format::Email => {
                text.split_once('@')
                    .is_some_and(|(name, host)| !name.is_empty() && host.contains('.'))
                    && !text.contains(char::is_whitespace)
            }
            Format::Uri => {
                text.split_once(':').is_some_and(|(scheme, rest)| {
                    scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                        && scheme
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
                        && !rest.is_empty()
                }) && !text.contains(char::is_whitespace)
            }
            Format::Date => date(text),
            Format::DateTime => text.split_once(['T', 't']).is_some_and(|(day, time)| {
                date(day)
                    && time.len() >= 5
                    && time.is_char_boundary(5)
                    && time[..5]
                        .split_once(':')
                        .is_some_and(|(h, m)| digits(h, 2) && digits(m, 2))
            }),
        }
    }
}

/// A form being answered, by what each of its fields takes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Form {
    fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq)]
struct Field {
    key: String,
    label: String,
    takes: Takes,
    /// Whether the schema lists the field as required, so the content
    /// holds it even when it is left blank.
    required: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Takes {
    Text {
        min: Option<u64>,
        max: Option<u64>,
        format: Option<Format>,
    },
    Number {
        integer: bool,
        min: Option<f64>,
        max: Option<f64>,
    },
    YesNo,
    /// Values with the label each is shown by, in the same order.
    Pick {
        values: Vec<String>,
        labels: Vec<String>,
        multiple: bool,
        min: Option<u64>,
        max: Option<u64>,
    },
}

/// The form a request asks for and its questions, in the order the
/// server lists its fields, which `line`, the request as it came, holds.
/// None where the request is not a form this side can draw.
pub(crate) fn form(params: &Value, line: &str) -> Option<(Form, Vec<Question>)> {
    if params["mode"] != "form" {
        return None;
    }
    let schema = &params["requestedSchema"];
    if schema["type"] != "object" {
        return None;
    }
    let properties = schema["properties"].as_object()?;
    if properties.len() > FIELDS_KEEP {
        return None;
    }
    let asker = format!("{} asks", server(params["serverName"].as_str()));
    let message = words(&params["message"]);
    let lead = match &message {
        Some(message) => format!("{asker}: {message}"),
        None => asker.clone(),
    };
    if properties.is_empty() {
        let question = Question {
            header: None,
            question: lead,
            options: vec![QuestionOption {
                label: GO_ON.into(),
                description: None,
            }],
            multiple: false,
            secret: false,
            other: false,
            optional: false,
        };
        return Some((Form { fields: vec![] }, vec![question]));
    }
    let mut keys = order(line);
    keys.retain(|key| properties.contains_key(key));
    // Keys the line did not give in order follow, sorted.
    for key in properties.keys() {
        if !keys.contains(key) {
            keys.push(key.clone());
        }
    }
    let listed: Vec<&str> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut fields = Vec::new();
    let mut questions = Vec::new();
    for (at, key) in keys.into_iter().enumerate() {
        let property = &properties[&key];
        let label = words(&property["title"]).unwrap_or_else(|| kept(&key));
        let description = words(&property["description"]);
        let (takes, options) = takes(property)?;
        // Every question says who asks, since a server's words can read
        // as anyone's.
        let (chip, short) = chip(&label);
        let hint = hint(&takes);
        let body = match (description, &hint) {
            // A title the chip cuts short is read whole in the question.
            (Some(description), _) if short => sentences(&label, &description),
            (Some(description), _) => description,
            (None, Some(_)) if !short => String::new(),
            (None, _) => label.clone(),
        };
        let body = match hint {
            Some(hint) if body.is_empty() => hint,
            Some(hint) => sentences(&body, &hint),
            None => body,
        };
        let question = match (at, &message) {
            (0, Some(_)) => sentences(&lead, &body),
            _ => format!("{asker}: {body}"),
        };
        let multiple = matches!(takes, Takes::Pick { multiple: true, .. });
        let required = listed.contains(&key.as_str());
        let none_picked = matches!(
            takes,
            Takes::Pick {
                multiple: true,
                min: None | Some(0),
                ..
            }
        );
        questions.push(Question {
            header: Some(chip),
            question,
            other: options.is_empty(),
            options,
            multiple,
            secret: false,
            optional: !required || none_picked,
        });
        fields.push(Field {
            key,
            label,
            takes,
            required,
        });
    }
    Some((Form { fields }, questions))
}

/// The longest web address a page to open may have, in bytes.
const PAGE_KEEP: usize = 8192;

/// The page an MCP server asks the user to open, from an
/// `mcpServer/elicitation/request` in `url` mode: its address as a browser
/// reads it, and the server's words on why. None for a request of another
/// mode, or an address that is not plain `http` or `https` or is longer
/// than is kept, which the user is never asked to open.
pub(crate) fn page(params: &Value) -> Option<(String, Option<String>)> {
    if params["mode"] != "url" {
        return None;
    }
    let url = web_page(params["url"].as_str()?)?;
    let message = params["message"]
        .as_str()
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(|message| {
            let mut message = message.to_string();
            cut(&mut message, WORDS_KEEP);
            message
        });
    Some((url, message))
}

/// A web address as a browser reads it, where it is plain `http` or
/// `https` with a host and no longer than is kept: one the user may be
/// asked to open.
pub(crate) fn web_page(given: &str) -> Option<String> {
    if given.len() > PAGE_KEEP {
        return None;
    }
    let url = url::Url::parse(given.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        return None;
    }
    Some(url.to_string())
}

/// An MCP server as a sentence starts with it: by its name, or as an MCP
/// server where it has none.
pub(crate) fn server(name: Option<&str>) -> String {
    match name.map(str::trim) {
        Some(name) if !name.is_empty() => format!("The {name} MCP server"),
        _ => "An MCP server".to_string(),
    }
}

/// A server's name as one word of a command typed in a shell, quoted
/// where it holds anything but letters, digits, `-`, `_` and `.`.
pub(crate) fn shell_word(name: &str) -> String {
    if !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    {
        name.to_string()
    } else {
        crate::hook::shell_quote(name)
    }
}

/// What a field takes and the options it is picked from, none where it
/// takes the user's own words. None for a field this side cannot draw.
fn takes(property: &Value) -> Option<(Takes, Vec<QuestionOption>)> {
    let option = |label: &str| QuestionOption {
        label: label.to_string(),
        description: None,
    };
    let count = |key: &str| property[key].as_u64();
    let picks = |values: Vec<String>, labels: Vec<String>, multiple: bool| {
        let distinct = labels
            .iter()
            .enumerate()
            .all(|(at, label)| !labels[..at].contains(label));
        if values.is_empty() || values.len() > CHOICES_KEEP || !distinct {
            return None;
        }
        let options = labels.iter().map(|label| option(label)).collect();
        Some((
            Takes::Pick {
                values,
                labels,
                multiple,
                min: count("minItems"),
                max: count("maxItems"),
            },
            options,
        ))
    };
    match property["type"].as_str()? {
        "string" if property.get("oneOf").is_some() => {
            let (values, labels) = titled(&property["oneOf"])?;
            picks(values, labels, false)
        }
        "string" if property.get("enum").is_some() => {
            let values = strings(&property["enum"])?;
            let labels = match property.get("enumNames") {
                Some(Value::Null) | None => labels(&values)?,
                Some(names) => {
                    labels(&strings(names).filter(|names| names.len() == values.len())?)?
                }
            };
            picks(values, labels, false)
        }
        "string" => Some((
            Takes::Text {
                min: count("minLength"),
                max: count("maxLength"),
                format: Format::read(&property["format"]),
            },
            vec![],
        )),
        kind @ ("number" | "integer") => Some((
            Takes::Number {
                integer: kind == "integer",
                min: property["minimum"].as_f64(),
                max: property["maximum"].as_f64(),
            },
            vec![],
        )),
        "boolean" => Some((Takes::YesNo, vec![option(YES), option(NO)])),
        "array" => {
            let items = &property["items"];
            if items.get("anyOf").is_some() {
                let (values, labels) = titled(&items["anyOf"])?;
                picks(values, labels, true)
            } else if items["type"] == "string" {
                let values = strings(&items["enum"])?;
                let labels = labels(&values)?;
                picks(values, labels, true)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Values and their titles from a list of `{const, title}`.
fn titled(list: &Value) -> Option<(Vec<String>, Vec<String>)> {
    list.as_array()?
        .iter()
        .map(|each| {
            let value = each["const"].as_str()?.to_string();
            let title = words(&each["title"]).or_else(|| label(&value))?;
            Some((value, title))
        })
        .collect::<Option<Vec<_>>>()
        .map(|pairs| pairs.into_iter().unzip())
}

/// The labels choices are shown and answered by: trimmed, as answers
/// are, so a choice reads as it is picked. None where one has no words.
fn labels(texts: &[String]) -> Option<Vec<String>> {
    texts.iter().map(|text| label(text)).collect()
}

fn label(text: &str) -> Option<String> {
    words(&Value::from(text))
}

fn strings(list: &Value) -> Option<Vec<String>> {
    list.as_array()?
        .iter()
        .map(|each| each.as_str().map(str::to_string))
        .collect()
}

/// What a field takes, where the question should say it before it is
/// answered: a number and its range, or how long or how many.
fn hint(takes: &Takes) -> Option<String> {
    match takes {
        Takes::Text { min, max, format } => {
            let range = range(*min, *max).map(|range| format!("{range} characters"));
            match (format, range) {
                (Some(format), Some(range)) => Some(format!("{}, {range}", format.words())),
                (Some(format), None) => Some(format.words().to_string()),
                (None, Some(range)) => {
                    let mut chars = range.chars();
                    chars
                        .next()
                        .map(|first| first.to_uppercase().chain(chars).collect())
                }
                (None, None) => None,
            }
        }
        Takes::Number { integer, min, max } => {
            let kind = if *integer {
                "A whole number"
            } else {
                "A number"
            };
            Some(match range(*min, *max) {
                Some(range) if min.is_some() && max.is_some() => format!("{kind} {range}"),
                Some(range) => format!("{kind} of {range}"),
                None => kind.to_string(),
            })
        }
        Takes::Pick {
            multiple: true,
            min,
            max,
            ..
        } => match (min, max) {
            (Some(min), Some(max)) if min == max => Some(format!("Pick {min}")),
            (Some(min), Some(max)) => Some(format!("Pick from {min} to {max}")),
            (Some(min), None) => Some(format!("Pick at least {min}")),
            (None, Some(max)) => Some(format!("Pick up to {max}")),
            (None, None) => None,
        },
        Takes::Pick { .. } | Takes::YesNo => None,
    }
}

/// A range in words, "from 1 to 5", "at least 1" or "at most 5".
fn range<T: std::fmt::Display + PartialEq>(min: Option<T>, max: Option<T>) -> Option<String> {
    match (min, max) {
        (Some(min), Some(max)) if min == max => Some(format!("exactly {min}")),
        (Some(min), Some(max)) => Some(format!("from {min} to {max}")),
        (Some(min), None) => Some(format!("at least {min}")),
        (None, Some(max)) => Some(format!("at most {max}")),
        (None, None) => None,
    }
}

/// A title short enough for a chip, and whether it was cut to be.
fn chip(title: &str) -> (String, bool) {
    if title.chars().count() <= CHIP_KEEP {
        return (title.to_string(), false);
    }
    let kept: String = title.chars().take(CHIP_KEEP - 1).collect();
    (format!("{}\u{2026}", kept.trim_end()), true)
}

/// Two pieces of text as sentences, the first ended where it is not.
fn sentences(first: &str, then: &str) -> String {
    if first.ends_with(['.', '?', '!', ':']) {
        format!("{first} {then}")
    } else {
        format!("{first}. {then}")
    }
}

/// A string's words, trimmed and cut to what is kept, where it has any.
fn words(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(kept)
}

fn kept(text: &str) -> String {
    let mut text = text.to_string();
    cut(&mut text, WORDS_KEEP);
    text
}

impl Form {
    /// The content the answers make, one per question, or what is wrong
    /// with them. A field left blank that the schema does not require is
    /// left out.
    pub(crate) fn content(&self, answers: &[Vec<String>]) -> Result<Value, String> {
        if self.fields.is_empty() {
            return match answers {
                [answer] if answer.len() == 1 && answer[0].trim() == GO_ON => Ok(json!({})),
                _ => Err(format!("the form is answered with {GO_ON:?}")),
            };
        }
        if answers.len() != self.fields.len() {
            return Err(format!(
                "{} answers for {} fields",
                answers.len(),
                self.fields.len()
            ));
        }
        let mut content = Map::new();
        for (field, answer) in self.fields.iter().zip(answers) {
            let answer: Vec<&str> = answer
                .iter()
                .map(|a| a.trim())
                .filter(|a| !a.is_empty())
                .collect();
            if answer.is_empty() && !field.required {
                continue;
            }
            let label = &field.label;
            let one = || match answer.as_slice() {
                [one] => Ok(*one),
                [] => Err(format!("{label} has no answer")),
                _ => Err(format!("{label} takes one answer")),
            };
            let value = match &field.takes {
                Takes::Text { min, max, format } => {
                    let text = one()?;
                    if let Some(format) = format.filter(|format| !format.fits(text)) {
                        return Err(format!("{label} takes {}", format.words().to_lowercase()));
                    }
                    let length = text.chars().count() as u64;
                    if min.is_some_and(|min| length < min) {
                        return Err(format!(
                            "{label} takes at least {} characters",
                            min.unwrap_or_default()
                        ));
                    }
                    if max.is_some_and(|max| length > max) {
                        return Err(format!(
                            "{label} takes at most {} characters",
                            max.unwrap_or_default()
                        ));
                    }
                    json!(text)
                }
                Takes::Number { integer, min, max } => {
                    let text = one()?;
                    let number: f64 = text
                        .parse()
                        .ok()
                        .filter(|n: &f64| n.is_finite())
                        .ok_or_else(|| format!("{label} takes a number"))?;
                    if *integer && number.fract() != 0.0 {
                        return Err(format!("{label} takes a whole number"));
                    }
                    if *integer && number.abs() > EXACT {
                        return Err(format!(
                            "{label} takes a whole number from -{EXACT} to {EXACT}"
                        ));
                    }
                    if let Some(min) = min.filter(|min| number < *min) {
                        return Err(format!("{label} takes a number of at least {min}"));
                    }
                    if let Some(max) = max.filter(|max| number > *max) {
                        return Err(format!("{label} takes a number of at most {max}"));
                    }
                    if *integer {
                        json!(number as i64)
                    } else {
                        json!(number)
                    }
                }
                Takes::YesNo => match one()? {
                    YES => json!(true),
                    NO => json!(false),
                    other => return Err(format!("{other:?} is not one of the options of {label}")),
                },
                Takes::Pick {
                    values,
                    labels,
                    multiple,
                    min,
                    max,
                } => {
                    let value = |picked: &str| {
                        labels
                            .iter()
                            .position(|known| known == picked)
                            .map(|at| values[at].clone())
                            .ok_or_else(|| {
                                format!("{picked:?} is not one of the options of {label}")
                            })
                    };
                    if *multiple {
                        let picked = answer
                            .iter()
                            .map(|picked| value(picked))
                            .collect::<Result<Vec<_>, _>>()?;
                        let count = picked.len() as u64;
                        if min.is_some_and(|min| count < min) {
                            return Err(format!(
                                "{label} takes at least {} picks",
                                min.unwrap_or_default()
                            ));
                        }
                        if max.is_some_and(|max| count > max) {
                            return Err(format!(
                                "{label} takes at most {} picks",
                                max.unwrap_or_default()
                            ));
                        }
                        json!(picked)
                    } else {
                        json!(value(one()?)?)
                    }
                }
            };
            content.insert(field.key.clone(), value);
        }
        Ok(Value::Object(content))
    }
}

/// The keys of a request's `params.requestedSchema.properties` in the
/// order its line gives them, or none where the line does not read.
fn order(line: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Line {
        params: Params,
    }
    #[derive(Deserialize)]
    struct Params {
        #[serde(rename = "requestedSchema")]
        schema: Schema,
    }
    #[derive(Deserialize)]
    struct Schema {
        properties: Keys,
    }
    serde_json::from_str::<Line>(line)
        .map(|line| line.params.schema.properties.0)
        .unwrap_or_default()
}

/// The keys of an object, in the order each first comes, its values
/// passed over.
struct Keys(Vec<String>);

impl<'de> Deserialize<'de> for Keys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visit;
        impl<'de> Visitor<'de> for Visit {
            type Value = Keys;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Keys, A::Error> {
                let mut keys = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    map.next_value::<IgnoredAny>()?;
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
                Ok(Keys(keys))
            }
        }
        deserializer.deserialize_map(Visit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(schema: Value) -> (Value, String) {
        let params = json!({"threadId": "t", "serverName": "tickets", "mode": "form",
                            "message": "Fill in the ticket", "requestedSchema": schema});
        let line = json!({"id": 1, "method": "mcpServer/elicitation/request", "params": params})
            .to_string();
        (params, line)
    }

    fn drawn(schema: Value) -> Option<(Form, Vec<Question>)> {
        let (params, line) = request(schema);
        form(&params, &line)
    }

    fn answers(given: &[&[&str]]) -> Vec<Vec<String>> {
        given
            .iter()
            .map(|answer| answer.iter().map(|a| a.to_string()).collect())
            .collect()
    }

    #[test]
    fn each_kind_of_field_is_a_question_in_the_order_the_server_gives() {
        let line = r#"{"id":1,"method":"mcpServer/elicitation/request","params":{"threadId":"t","serverName":"tickets","mode":"form","message":"Fill in the ticket","requestedSchema":{"type":"object","required":["title"],"properties":{
            "title":{"type":"string","title":"Title","description":"A short summary","maxLength":10},
            "count":{"type":"integer","minimum":1,"maximum":5},
            "urgent":{"type":"boolean","title":"Urgent"},
            "kind":{"type":"string","oneOf":[{"const":"bug","title":"Bug"},{"const":"task","title":"Task"}]},
            "area":{"type":"string","enum":["ui","core"],"enumNames":["Interface","Core"]},
            "tags":{"type":"array","items":{"type":"string","enum":["a","b","c"]},"maxItems":2},
            "teams":{"type":"array","items":{"anyOf":[{"const":"x","title":"Team X"}]}}
        }}}}"#;
        let params: Value = serde_json::from_str::<Value>(line).unwrap()["params"].clone();
        let (form, questions) = form(&params, line).unwrap();
        let headers: Vec<_> = questions
            .iter()
            .map(|q| q.header.clone().unwrap())
            .collect();
        assert_eq!(
            headers,
            ["Title", "count", "Urgent", "kind", "area", "tags", "teams"]
        );
        assert_eq!(
            questions[0].question,
            "The tickets MCP server asks: Fill in the ticket. A short summary. At most 10 characters"
        );
        assert_eq!(
            questions[1].question,
            "The tickets MCP server asks: A whole number from 1 to 5"
        );
        assert_eq!(
            questions[5].question,
            "The tickets MCP server asks: Pick up to 2"
        );
        assert_eq!(questions[2].question, "The tickets MCP server asks: Urgent");
        assert!(questions
            .iter()
            .all(|q| q.question.starts_with("The tickets MCP server asks: ")));
        assert!(questions[0].other && questions[1].other);
        let labels = |at: usize| -> Vec<String> {
            questions[at]
                .options
                .iter()
                .map(|o| o.label.clone())
                .collect()
        };
        assert_eq!(labels(2), ["Yes", "No"]);
        assert_eq!(labels(3), ["Bug", "Task"]);
        assert_eq!(labels(4), ["Interface", "Core"]);
        assert!(!questions[3].other && !questions[3].multiple);
        assert!(questions[5].multiple && questions[6].multiple);
        let optional: Vec<bool> = questions.iter().map(|q| q.optional).collect();
        assert_eq!(optional, [false, true, true, true, true, true, true]);

        let content = form
            .content(&answers(&[
                &["Crash"],
                &["3"],
                &["No"],
                &["Bug"],
                &["Core"],
                &["a", "c"],
                &["Team X"],
            ]))
            .unwrap();
        assert_eq!(
            content,
            json!({"title": "Crash", "count": 3, "urgent": false, "kind": "bug",
                   "area": "core", "tags": ["a", "c"], "teams": ["x"]})
        );
        assert!(content["count"].is_i64());
    }

    #[test]
    fn answers_the_schema_does_not_take_are_turned_back_with_why() {
        let (form, _) = drawn(json!({"type": "object", "required": ["name", "age", "tags"], "properties": {
            "name": {"type": "string", "minLength": 2, "maxLength": 4},
            "age": {"type": "integer", "minimum": 0, "maximum": 120},
            "tags": {"type": "array", "items": {"type": "string", "enum": ["a", "b"]}, "minItems": 1}
        }}))
        .unwrap();
        // Fields come sorted here, as `drawn`'s line gives them.
        let wrong = |given: &[&[&str]]| form.content(&answers(given)).unwrap_err();
        assert!(wrong(&[&["x"], &["Al"], &["a"]]).contains("takes a number"));
        assert!(wrong(&[&["2.5"], &["Al"], &["a"]]).contains("whole number"));
        assert!(wrong(&[&["200"], &["Al"], &["a"]]).contains("at most 120"));
        assert!(wrong(&[&["-1"], &["Al"], &["a"]]).contains("at least 0"));
        assert!(wrong(&[&["5"], &["Al"], &["z"]]).contains("not one of the options"));
        assert!(wrong(&[&["5"], &["Al"], &[]]).contains("at least 1 picks"));
        assert!(wrong(&[&["5"], &["A"], &["a"]]).contains("at least 2 characters"));
        assert!(wrong(&[&["5"], &["Alfred"], &["a"]]).contains("at most 4 characters"));
        assert!(wrong(&[&["5"], &["Al"]]).contains("2 answers for 3 fields"));
        assert!(wrong(&[&["5"], &[" "], &["a"]]).contains("no answer"));
        assert_eq!(
            form.content(&answers(&[&["30"], &[" Al "], &["b"]]))
                .unwrap(),
            json!({"age": 30, "name": "Al", "tags": ["b"]})
        );
    }

    #[test]
    fn a_field_the_schema_does_not_require_may_be_left_blank_and_is_left_out() {
        let (form, questions) = drawn(
            json!({"type": "object", "required": ["title", "labels"], "properties": {
                "title": {"type": "string"},
                "labels": {"type": "array", "items": {"type": "string", "enum": ["bug", "ci"]}},
                "notes": {"type": "string", "format": "email"},
                "team": {"type": "string", "enum": ["core", "docs"]},
                "urgent": {"type": "boolean"},
                "count": {"type": "integer"}
            }}),
        )
        .unwrap();
        // Fields come sorted here: count, labels, notes, team, title, urgent.
        let optional: Vec<bool> = questions.iter().map(|q| q.optional).collect();
        assert_eq!(optional, [true, true, true, true, false, true]);
        assert_eq!(
            form.content(&answers(&[&[], &[], &[" "], &[], &["Crash"], &[]]))
                .unwrap(),
            json!({"title": "Crash", "labels": []})
        );
        assert!(form
            .content(&answers(&[&[], &[], &[], &[], &[" "], &[]]))
            .unwrap_err()
            .contains("title has no answer"));
        // A field given an answer is checked as any other.
        assert!(form
            .content(&answers(&[&[], &[], &["me"], &[], &["Crash"], &[]]))
            .unwrap_err()
            .contains("takes an email address"));
        assert_eq!(
            form.content(&answers(&[
                &["2"],
                &["ci"],
                &["a@b.co"],
                &["docs"],
                &["Crash"],
                &["Yes"]
            ]))
            .unwrap(),
            json!({"count": 2, "labels": ["ci"], "notes": "a@b.co", "team": "docs",
                   "title": "Crash", "urgent": true})
        );
    }

    #[test]
    fn a_required_pick_of_several_is_optional_only_where_it_may_hold_none() {
        let (form, questions) = drawn(json!({"type": "object", "required": ["a", "b", "c"], "properties": {
            "a": {"type": "array", "items": {"type": "string", "enum": ["x", "y"]}, "minItems": 0},
            "b": {"type": "array", "items": {"type": "string", "enum": ["x", "y"]}, "minItems": 1},
            "c": {"type": "array", "items": {"anyOf": [{"const": "x", "title": "X"}]}}
        }}))
        .unwrap();
        let optional: Vec<bool> = questions.iter().map(|q| q.optional).collect();
        assert_eq!(optional, [true, false, true]);
        assert!(form
            .content(&answers(&[&[], &[], &[]]))
            .unwrap_err()
            .contains("b takes at least 1 picks"));
        assert_eq!(
            form.content(&answers(&[&[], &["y"], &[]])).unwrap(),
            json!({"a": [], "b": ["y"], "c": []})
        );
    }

    #[test]
    fn a_schema_that_lists_nothing_required_leaves_every_field_optional() {
        let (form, questions) = drawn(json!({"type": "object", "properties": {
            "a": {"type": "string"},
            "b": {"type": "array", "items": {"type": "string", "enum": ["x"]}, "minItems": 1}
        }}))
        .unwrap();
        assert!(questions.iter().all(|q| q.optional));
        assert_eq!(form.content(&answers(&[&[], &[]])).unwrap(), json!({}));
    }

    #[test]
    fn a_form_with_no_fields_asks_only_to_go_on() {
        let (form, questions) = drawn(json!({"type": "object", "properties": {}})).unwrap();
        assert_eq!(questions.len(), 1);
        assert_eq!(questions[0].options[0].label, "Continue");
        assert!(!questions[0].other && !questions[0].optional);
        assert_eq!(form.content(&answers(&[&["Continue"]])).unwrap(), json!({}));
        assert!(form.content(&answers(&[&["Other"]])).is_err());
    }

    #[test]
    fn what_the_question_ui_cannot_draw_is_not_a_form() {
        for schema in [
            json!({"type": "object", "properties": {"inner": {"type": "object", "properties": {}}}}),
            json!({"type": "object", "properties": {"list": {"type": "array", "items": {"type": "number"}}}}),
            json!({"type": "object", "properties": {"a": {"type": "string", "enum": []}}}),
            json!({"type": "object", "properties": {"a": {"type": "string", "enum": ["x", "y"], "enumNames": ["Same", "Same"]}}}),
            json!({"type": "object", "properties": {"a": {"type": "string", "enum": ["x", "y"], "enumNames": ["One"]}}}),
            json!({"type": "object", "properties": {"a": {}}}),
            json!({"type": "object", "properties": {"a": {"type": "string", "enum": ["main", "main "]}}}),
            json!({"type": "object", "properties": {"a": {"type": "string", "enum": ["x", " "]}}}),
            json!({"type": "object", "properties": {"a": {"type": "string", "oneOf": [{"const": "x", "title": " X "}, {"const": "y", "title": "X"}]}}}),
            json!({"type": "object", "properties": {"a": {"type": "array", "items": {"type": "string", "enum": ["", "b"]}}}}),
            json!({"type": "array"}),
        ] {
            assert!(drawn(schema.clone()).is_none(), "{schema}");
        }
        let many: Map<String, Value> = (0..17)
            .map(|n| (format!("f{n}"), json!({"type": "string"})))
            .collect();
        assert!(drawn(json!({"type": "object", "properties": many})).is_none());
        let choices: Vec<String> = (0..65).map(|n| format!("c{n}")).collect();
        assert!(drawn(
            json!({"type": "object", "properties": {"a": {"type": "string", "enum": choices}}})
        )
        .is_none());
        let (mut params, line) = request(json!({"type": "object", "properties": {}}));
        for mode in ["url", "openai/form", "openaiForm"] {
            params["mode"] = json!(mode);
            assert!(form(&params, &line).is_none(), "{mode}");
        }
    }

    #[test]
    fn a_choice_is_shown_and_answered_by_its_trimmed_words() {
        let (form, questions) = drawn(json!({"type": "object", "properties": {
            "branch": {"type": "string", "enum": [" main", "dev"]}
        }}))
        .unwrap();
        assert_eq!(questions[0].options[0].label, "main");
        assert_eq!(
            form.content(&answers(&[&["main"]])).unwrap(),
            json!({"branch": " main"})
        );
    }

    #[test]
    fn a_long_title_is_cut_in_its_chip_and_read_whole_in_the_question() {
        let title = "The name of the release branch to tag";
        let (_, questions) = drawn(json!({"type": "object", "properties": {
            "branch": {"type": "string", "title": title, "description": "Where to tag"}
        }}))
        .unwrap();
        let chip = questions[0].header.clone().unwrap();
        assert_eq!(chip, "The name of the release bra\u{2026}");
        assert_eq!(chip.chars().count(), CHIP_KEEP);
        assert!(questions[0]
            .question
            .ends_with("The name of the release branch to tag. Where to tag"));
    }

    #[test]
    fn a_text_field_with_a_format_says_it_and_turns_back_what_does_not_fit() {
        let (form, questions) = drawn(json!({"type": "object", "properties": {
            "a": {"type": "string", "format": "email"},
            "b": {"type": "string", "format": "date", "description": "When"},
            "c": {"type": "string", "format": "date-time"},
            "d": {"type": "string", "format": "uri", "maxLength": 80}
        }}))
        .unwrap();
        assert!(questions[0]
            .question
            .ends_with(": Fill in the ticket. An email address"));
        assert!(questions[1]
            .question
            .ends_with(": When. A date, such as 2026-12-31"));
        assert!(questions[3]
            .question
            .ends_with(": A web address, such as https://example.com, at most 80 characters"));
        let fine = [
            "me@example.com",
            "2026-12-31",
            "2026-12-31T09:30:00Z",
            "https://x.org",
        ];
        let given = |at: usize, text: &str| {
            let mut all: Vec<Vec<String>> = fine.iter().map(|f| vec![f.to_string()]).collect();
            all[at] = vec![text.to_string()];
            form.content(&all)
        };
        assert!(given(0, fine[0]).is_ok());
        for (at, wrong) in [
            (0, "me"),
            (0, "me@here"),
            (1, "31/12/2026"),
            (1, "2026-13-01"),
            (2, "2026-12-31"),
            (2, "2026-12-31T9"),
            (3, "example.com"),
        ] {
            let error = given(at, wrong).unwrap_err();
            assert!(error.contains(" takes a"), "{wrong}: {error}");
        }
    }

    #[test]
    fn a_whole_number_too_large_to_keep_exactly_is_turned_back() {
        let (form, _) = drawn(json!({"type": "object", "properties": {
            "n": {"type": "integer"}
        }}))
        .unwrap();
        for big in ["1e20", "9007199254740993", "-9007199254740993"] {
            let error = form.content(&answers(&[&[big]])).unwrap_err();
            assert!(error.contains("from -9007199254740991"), "{big}: {error}");
        }
        assert_eq!(
            form.content(&answers(&[&["9007199254740991"]])).unwrap(),
            json!({"n": 9_007_199_254_740_991_i64})
        );
    }

    #[test]
    fn a_key_the_line_repeats_is_one_field() {
        let repeated = (0..40)
            .map(|_| r#""a":{"type":"string"}"#)
            .collect::<Vec<_>>()
            .join(",");
        let line = format!(
            r#"{{"id":1,"method":"mcpServer/elicitation/request","params":{{"serverName":"s","mode":"form","message":"","requestedSchema":{{"type":"object","properties":{{"b":{{"type":"string"}},{repeated}}}}}}}}}"#
        );
        let params = serde_json::from_str::<Value>(&line).unwrap()["params"].clone();
        let (_, questions) = form(&params, &line).unwrap();
        let headers: Vec<_> = questions
            .iter()
            .map(|q| q.header.clone().unwrap())
            .collect();
        assert_eq!(headers, ["b", "a"]);
    }

    #[test]
    fn a_line_that_does_not_give_the_order_leaves_the_fields_sorted() {
        let params = json!({"serverName": "s", "mode": "form", "message": "",
            "requestedSchema": {"type": "object", "properties": {"b": {"type": "string"}, "a": {"type": "string"}}}});
        let (_, questions) = form(&params, "not json").unwrap();
        assert_eq!(questions[0].header.as_deref(), Some("a"));
        assert_eq!(questions[0].question, "The s MCP server asks: a");
    }

    #[test]
    fn a_server_with_no_name_is_an_mcp_server() {
        let params = json!({"mode": "form", "message": "Go on?",
            "requestedSchema": {"type": "object", "properties": {}}});
        let (_, questions) = form(&params, "").unwrap();
        assert_eq!(questions[0].question, "An MCP server asks: Go on?");
    }
}
