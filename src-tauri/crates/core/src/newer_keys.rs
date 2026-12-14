//! What a newer Chord wrote in a JSON file this build reads and writes.
//!
//! Two versions may share a home: a pre-release beside the stable app, or a
//! user who goes back a version. A file this build writes keeps the keys it
//! does not know, with their values as they were, so the newer version
//! finds them again. A key is not known when the file has it and what this
//! build reads from that file, written again, does not. No list of keys is
//! kept for it, and a key this build does know is never mistaken for one.
//!
//! The keys stay in the file. They are not part of what is read from it, so
//! nothing that is sent what was read is sent them.
//!
//! A key this build stops reading is one it does not know, and is kept. To
//! retire a key, a build goes on reading it and writes it as absent.

use std::collections::BTreeMap;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Where in a file a newer version could add a key: the names that lead to
/// the table, from the top. [`EACH`] stands for every entry of a table
/// whose names are the user's own, and `#id` for every entry of a list,
/// told apart by its `id`. An empty place is the file itself.
///
/// A list whose entries are such a place also keeps the entries this build
/// does not read, each where it stood.
pub(crate) type Place = &'static [&'static str];

/// Every entry of a table, in a [`Place`].
pub(crate) const EACH: &str = "*";

/// Puts into `next`, which is about to be written over `file`, each key of
/// `file` at one of `places` that `read` lacks, `read` being what this
/// build makes of `file`. A table or an entry `next` no longer has takes
/// its keys with it.
pub(crate) fn keep(places: &[Place], file: &Value, read: &Value, next: &mut Value) {
    for place in places {
        keep_at(place, file, read, next);
    }
}

fn keep_at(place: &[&str], file: &Value, read: &Value, next: &mut Value) {
    let Some((step, rest)) = place.split_first() else {
        let (Some(file), Some(next)) = (file.as_object(), next.as_object_mut()) else {
            return;
        };
        for (key, value) in file {
            if read.get(key).is_none() && !next.contains_key(key) {
                next.insert(key.clone(), value.clone());
            }
        }
        return;
    };
    if let Some(id) = step.strip_prefix('#') {
        keep_in_list(id, rest, file, read, next);
    } else if *step == EACH {
        for (name, next) in next.as_object_mut().into_iter().flatten() {
            if let (Some(file), Some(read)) = (file.get(name), read.get(name)) {
                keep_at(rest, file, read, next);
            }
        }
    } else if let (Some(file), Some(read), Some(next)) =
        (file.get(step), read.get(step), next.get_mut(step))
    {
        keep_at(rest, file, read, next);
    }
}

fn keep_in_list(id: &str, rest: &[&str], file: &Value, read: &Value, next: &mut Value) {
    let (Some(file), Some(next)) = (file.as_array(), next.as_array_mut()) else {
        return;
    };
    for (at, entry) in file.iter().enumerate() {
        let named = entry.get(id);
        let same = |other: &Value| named.is_some() && other.get(id) == named;
        let read = read
            .as_array()
            .and_then(|read| read.iter().find(|read| same(read)));
        match (read, next.iter_mut().find(|next| same(next))) {
            (Some(read), Some(next)) => keep_at(rest, entry, read, next),
            (None, None) if rest.is_empty() => next.insert(at.min(next.len()), entry.clone()),
            _ => {}
        }
    }
}

/// `next` as the file at `path` is to hold it: with the keys the file has at
/// `places` that a `T` does not.
pub(crate) fn kept<T: Serialize + DeserializeOwned>(
    path: &Path,
    places: &[Place],
    next: &T,
) -> serde_json::Result<Value> {
    let mut next = serde_json::to_value(next)?;
    let file = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    if let Some(file) = file {
        let read = serde_json::from_value::<T>(file.clone())
            .and_then(serde_json::to_value)
            .unwrap_or_default();
        keep(places, &file, &read, &mut next);
    }
    Ok(next)
}

/// Reads a list one entry at a time, so one that does not read costs itself
/// and not the file.
pub(crate) fn list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let entries = Vec::<Value>::deserialize(deserializer)?;
    Ok(entries
        .into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect())
}

/// Reads a table one entry at a time, as [`list`] does a list.
pub(crate) fn table<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let entries = BTreeMap::<String, Value>::deserialize(deserializer)?;
    Ok(entries
        .into_iter()
        .filter_map(|(name, entry)| Some((name, serde_json::from_value(entry).ok()?)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn keeping(places: &[Place], file: Value, read: Value, mut next: Value) -> Value {
        keep(places, &file, &read, &mut next);
        next
    }

    #[test]
    fn a_key_is_kept_only_at_a_place_and_only_where_it_is_not_known() {
        assert_eq!(
            keeping(
                &[&[], &["table"]],
                json!({ "new": null, "known": 1, "table": { "new": [1] }, "names": { "gone": 1 } }),
                json!({ "known": 1, "table": {}, "names": {} }),
                json!({ "table": {}, "names": {} }),
            ),
            json!({ "new": null, "table": { "new": [1] }, "names": {} })
        );
    }

    #[test]
    fn what_is_written_under_the_name_stands() {
        assert_eq!(
            keeping(&[&[]], json!({ "a": 1 }), json!({}), json!({ "a": 2 })),
            json!({ "a": 2 })
        );
    }

    #[test]
    fn an_entry_taken_away_takes_its_keys_and_one_named_afresh_has_none() {
        let file = json!({ "by": { "a": { "x": 1 }, "b": { "x": 2 }, "odd": { "x": 3 } } });
        let read = json!({ "by": { "a": {}, "b": {} } });
        assert_eq!(
            keeping(
                &[&["by", EACH]],
                file,
                read,
                json!({ "by": { "a": {}, "odd": {} } })
            ),
            json!({ "by": { "a": { "x": 1 }, "odd": {} } })
        );
    }

    #[test]
    fn a_key_read_and_written_as_absent_goes_and_one_not_read_stays() {
        #[derive(Serialize, Deserialize)]
        struct Note {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            retired: Option<u8>,
            seen: bool,
        }
        let dir = crate::scratch::Scratch::new("newer-keys-retired");
        let path = dir.path().join("note.json");
        std::fs::write(&path, r#"{"retired":3,"seen":false,"later":1}"#).unwrap();
        let next = Note {
            retired: None,
            seen: true,
        };
        assert_eq!(
            kept(&path, &[&[]], &next).unwrap(),
            json!({ "seen": true, "later": 1 })
        );
    }

    #[test]
    fn a_list_s_entries_are_told_apart_by_id_and_unread_ones_stand_where_they_stood() {
        let file = json!([{ "id": "a", "x": 1 }, { "odd": 1 }, { "id": "b", "x": 2 }, { "id": "c", "x": 3 }]);
        let read = json!([{ "id": "a" }, { "id": "b" }, { "id": "c" }]);
        assert_eq!(
            keeping(
                &[&["#id"]],
                file,
                read,
                json!([{ "id": "c" }, { "id": "a" }])
            ),
            json!([{ "id": "c", "x": 3 }, { "odd": 1 }, { "id": "a", "x": 1 }])
        );
    }
}
