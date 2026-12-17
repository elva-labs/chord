//! A record's body, a map from field name to an entry holding the value,
//! the hybrid logical clock time it was written at and the device that
//! wrote it, and the merge of two bodies field by field.
//!
//! ```json
//! {"fields": {"palette": {"v": "dusk", "t": "0001764316800000-0003", "d": "Q2hvcmQgZGV2aWNlIGlkIDE"}}}
//! ```
//!
//! Whatever a body holds that this build does not use is kept as it came
//! and written back: fields of no kind this build knows, keys beside
//! `fields`, and keys of an entry beside `v`, `t` and `d`. An entry whose
//! time or device does not parse is treated as absent in the merge, and
//! is kept as it came and written back until an entry that parses takes
//! its field.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::account_crypto::wire::Id;

/// The largest counter a time holds before it carries into the
/// milliseconds.
const MOST_COUNTER: u16 = u16::MAX;
/// The largest milliseconds sixteen digits hold.
const MOST_MS: u64 = 9_999_999_999_999_999;

/// A hybrid logical clock time: the wall clock in milliseconds and a
/// counter, written as 16 zero-padded digits, a hyphen and four hex digits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    pub ms: u64,
    pub counter: u16,
}

impl Stamp {
    pub fn new(ms: u64, counter: u16) -> Self {
        Stamp {
            ms: ms.min(MOST_MS),
            counter,
        }
    }

    /// Reads a time, or none when it is not 16 digits, a hyphen and four
    /// hex digits.
    pub fn parse(text: &str) -> Option<Self> {
        let (ms, counter) = text.split_once('-')?;
        if ms.len() != 16 || !ms.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if counter.len() != 4 || !counter.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Stamp {
            ms: ms.parse().ok()?,
            counter: u16::from_str_radix(counter, 16).ok()?,
        })
    }

    /// The time one after this one: the counter one higher, carrying into
    /// the milliseconds when it is full. The highest time there is has no
    /// time after it and is answered as it is, never a lower one.
    pub fn next(self) -> Self {
        if self.counter < MOST_COUNTER {
            Stamp::new(self.ms, self.counter + 1)
        } else if self.ms < MOST_MS {
            Stamp::new(self.ms + 1, 0)
        } else {
            self
        }
    }
}

impl fmt::Display for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016}-{:04x}", self.ms, self.counter)
    }
}

impl Serialize for Stamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Stamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Stamp::parse(&text).ok_or_else(|| de::Error::custom("not a clock time"))
    }
}

/// One field's value, when it was written and by which device. A removed
/// field keeps an entry whose value is null.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub value: Value,
    pub stamp: Stamp,
    pub device: Id,
    /// Keys of the entry beside `v`, `t` and `d`, as they came.
    pub rest: Map<String, Value>,
}

impl Entry {
    pub fn new(value: Value, stamp: Stamp, device: Id) -> Self {
        Entry {
            value,
            stamp,
            device,
            rest: Map::new(),
        }
    }

    /// Whether this entry wins over `other`: the higher time, and the
    /// higher device id when the times are the same.
    pub fn beats(&self, other: &Entry) -> bool {
        self.order(other) == Ordering::Greater
    }

    fn order(&self, other: &Entry) -> Ordering {
        self.stamp
            .cmp(&other.stamp)
            .then_with(|| self.device.as_bytes().cmp(other.device.as_bytes()))
    }

    /// Whether two entries are the same write: the same time and device.
    pub fn same_write(&self, other: &Entry) -> bool {
        self.order(other) == Ordering::Equal
    }

    fn read(value: &Value) -> Option<Entry> {
        let object = value.as_object()?;
        let stamp = Stamp::parse(object.get("t")?.as_str()?)?;
        let device: Id = object.get("d")?.as_str()?.parse().ok()?;
        let value = object.get("v")?.clone();
        let rest = object
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "v" | "t" | "d"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Some(Entry {
            value,
            stamp,
            device,
            rest,
        })
    }

    fn written(&self) -> Value {
        let mut object = self.rest.clone();
        object.insert("v".into(), self.value.clone());
        object.insert("t".into(), Value::String(self.stamp.to_string()));
        object.insert("d".into(), Value::String(self.device.to_string()));
        Value::Object(object)
    }
}

/// A record's body.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Body {
    pub fields: BTreeMap<String, Entry>,
    /// The entries of `fields` that do not read, as they came, by field.
    /// None of them has an entry in `fields`.
    pub unread: Map<String, Value>,
    /// Keys of the body beside `fields`, as they came.
    pub rest: Map<String, Value>,
}

/// Why bytes are not a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotABody;

impl fmt::Display for NotABody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the record's body is not a map of fields")
    }
}

impl Body {
    /// Reads a body from its JSON. Entries that do not read are kept apart
    /// in `unread`.
    pub fn read(json: &[u8]) -> Result<Body, NotABody> {
        let value: Value = serde_json::from_slice(json).map_err(|_| NotABody)?;
        Body::from_value(&value)
    }

    pub fn from_value(value: &Value) -> Result<Body, NotABody> {
        let object = value.as_object().ok_or(NotABody)?;
        let mut fields = BTreeMap::new();
        let mut unread = Map::new();
        match object.get("fields") {
            None => {}
            Some(Value::Object(entries)) => {
                for (name, entry) in entries {
                    match Entry::read(entry) {
                        Some(read) => {
                            fields.insert(name.clone(), read);
                        }
                        None => {
                            unread.insert(name.clone(), entry.clone());
                        }
                    }
                }
            }
            Some(_) => return Err(NotABody),
        }
        let rest = object
            .iter()
            .filter(|(key, _)| *key != "fields")
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Ok(Body {
            fields,
            unread,
            rest,
        })
    }

    pub fn to_value(&self) -> Value {
        let mut object = self.rest.clone();
        let mut fields = self.unread.clone();
        for (name, entry) in &self.fields {
            fields.insert(name.clone(), entry.written());
        }
        object.insert("fields".into(), Value::Object(fields));
        Value::Object(object)
    }

    /// Sets a field's entry, in place of any entry for it that did not
    /// read.
    pub fn set(&mut self, name: &str, entry: Entry) {
        self.unread.remove(name);
        self.fields.insert(name.to_string(), entry);
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(&self.to_value()).unwrap_or_default()
    }

    /// Takes each entry of `other` that wins over this body's entry for the
    /// same field, or that this body has none for, and the keys beside
    /// `fields` this body does not have. An entry of `other` that does not
    /// read is kept when this body has no entry for its field. Answers with
    /// the names of the fields taken.
    pub fn merge(&mut self, other: &Body) -> Vec<String> {
        let mut taken = Vec::new();
        for (name, entry) in &other.fields {
            let wins = self.fields.get(name).is_none_or(|kept| entry.beats(kept));
            if wins {
                self.set(name, entry.clone());
                taken.push(name.clone());
            }
        }
        for (name, entry) in &other.unread {
            if !self.fields.contains_key(name) {
                self.unread.insert(name.clone(), entry.clone());
            }
        }
        for (key, value) in &other.rest {
            self.rest
                .entry(key.clone())
                .or_insert_with(|| value.clone());
        }
        taken
    }
}

impl Serialize for Body {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Body {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Body::from_value(&value).map_err(de::Error::custom)
    }
}
