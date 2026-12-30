//! The `hints` record: which one-time hints were shown on any machine or
//! phone, and the switch for them.
//!
//! A hint shown is the field `shown.<id>`, true and never taken back. The
//! switch is `on`, there once the user chose. So what two sides hold is
//! never a difference to ask about: they are joined, everything shown on
//! either stays shown, and while a machine is being set up with an
//! account, off on either side stays off. The record syncs whatever the
//! machine's sync switches say.

use serde_json::{Map, Value};

use super::body::Body;
use super::items::Fields;
use super::state::Mirror;
use crate::settings::{self, Settings};

pub const ON: &str = "on";
const SHOWN: &str = "shown.";

/// Whether the record's field is one this build reads.
pub fn owns(field: &str) -> bool {
    field == ON || shown_id(field).is_some()
}

fn shown_id(field: &str) -> Option<&str> {
    field
        .strip_prefix(SHOWN)
        .filter(|id| settings::is_hint_id(id))
}

/// What this machine holds of the record.
pub fn item(settings: &Settings) -> Fields {
    let mut item: Fields = settings
        .hints_shown
        .iter()
        .map(|id| (format!("{SHOWN}{id}"), Value::Bool(true)))
        .collect();
    if let Some(on) = settings.hints {
        item.insert(ON.into(), Value::Bool(on));
    }
    item
}

/// The hints a record says were shown.
fn shown(body: &Body) -> impl Iterator<Item = &str> {
    body.fields
        .iter()
        .filter(|(_, entry)| entry.value == Value::Bool(true))
        .filter_map(|(field, _)| shown_id(field))
}

/// The settings change that joins the record into `current`, an empty
/// object for none. `joining` while the machine is being set up.
pub fn join(mirror: &Mirror, current: &Settings, joining: bool) -> Value {
    let mut change = Map::new();
    let new: Vec<Value> = shown(&mirror.body)
        .filter(|id| !current.hints_shown.contains(*id))
        .map(Value::from)
        .collect();
    if !new.is_empty() {
        change.insert("hintsShown".into(), Value::Array(new));
    }
    let on = mirror.body.fields.get(ON).and_then(|e| e.value.as_bool());
    if let Some(on) = on.filter(|_| !mirror.pending.contains(ON)) {
        let stays_off = joining && current.hints == Some(false);
        if current.hints != Some(on) && !stays_off {
            change.insert("hints".into(), Value::Bool(on));
        }
    }
    Value::Object(change)
}

/// Whether the record holds something the settings lack.
pub fn lacks(mirror: &Mirror, current: &Settings) -> bool {
    join(mirror, current, false)
        .as_object()
        .is_some_and(|change| !change.is_empty())
}

/// Notes as seen what the record and this machine both hold. What only
/// this machine holds is left to be sent.
pub fn note_seen(mirror: &mut Mirror, written: &Settings) {
    for (field, value) in item(written) {
        if mirror
            .body
            .fields
            .get(&field)
            .is_some_and(|e| e.value == value)
        {
            mirror.seen.insert(field, value);
        }
    }
}
