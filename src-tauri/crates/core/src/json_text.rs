//! Changes to one member of a JSON object in a file's text, leaving every
//! other byte of the text as it was: the other members, their order, the
//! spacing and the line breaks. For files a harness shares with other
//! programs of its maker's and with the user, where writing back a parsed
//! copy would reorder and reformat what is not Chord's.
//!
//! The text is checked to be JSON before anything is changed, so the
//! scanner here only ever walks valid JSON.

use serde_json::Value;

/// A member of an object: its key, where it begins, and where its value
/// begins and ends, as byte offsets into the text.
struct Member {
    key: String,
    start: usize,
    value: (usize, usize),
}

fn skip_space(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && matches!(bytes[at], b' ' | b'\t' | b'\n' | b'\r') {
        at += 1;
    }
    at
}

/// Where the string that opens at `at` ends, past its closing quote.
fn string_end(bytes: &[u8], at: usize) -> usize {
    let mut at = at + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    at
}

/// Where the value that begins at `at` ends.
fn value_end(bytes: &[u8], at: usize) -> usize {
    match bytes.get(at) {
        Some(b'"') => string_end(bytes, at),
        Some(b'{' | b'[') => {
            let mut depth = 0usize;
            let mut at = at;
            while at < bytes.len() {
                match bytes[at] {
                    b'"' => {
                        at = string_end(bytes, at);
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return at + 1;
                        }
                    }
                    _ => {}
                }
                at += 1;
            }
            at
        }
        _ => {
            let mut at = at;
            while at < bytes.len()
                && !matches!(bytes[at], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r')
            {
                at += 1;
            }
            at
        }
    }
}

/// The members of the object that opens at `open`, and where it closes.
fn members(text: &str, open: usize) -> (Vec<Member>, usize) {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = skip_space(bytes, open + 1);
    while at < bytes.len() && bytes[at] == b'"' {
        let key_end = string_end(bytes, at);
        let key = serde_json::from_str::<String>(&text[at..key_end]).unwrap_or_default();
        let colon = skip_space(bytes, key_end);
        let value_start = skip_space(bytes, colon + 1);
        let end = value_end(bytes, value_start);
        found.push(Member {
            key,
            start: at,
            value: (value_start, end),
        });
        at = skip_space(bytes, end);
        if bytes.get(at) == Some(&b',') {
            at = skip_space(bytes, at + 1);
        }
    }
    (found, at)
}

/// A file's text as an object to change: the text, checked to be a JSON
/// object, or an empty one where the text holds nothing. Text that is not
/// a JSON object is an error, so nothing is written over it.
pub(crate) fn object(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok("{}".to_string());
    }
    let bare = text.strip_prefix('\u{feff}').unwrap_or(text);
    match serde_json::from_str::<Value>(bare) {
        Ok(Value::Object(_)) => Ok(text.to_string()),
        Ok(_) => Err("it is not a JSON object".to_string()),
        Err(error) => Err(format!("it is not JSON: {error}")),
    }
}

/// The one member of `found` with the key, None where there is none or
/// more than one.
fn only<'a>(found: &'a [Member], key: &str) -> Option<&'a Member> {
    let mut with = found.iter().filter(|member| member.key == key);
    let member = with.next()?;
    with.next().is_none().then_some(member)
}

/// The first key of the path of keys `at` that its object gives more than
/// once, walking down while each is given once and is an object. None
/// where every key on the way is given once at most. A JSON reader takes
/// one of the members given twice and another may take the other, so a
/// change there could not say which it changes.
pub(crate) fn twice(text: &str, at: &[&str]) -> Option<String> {
    let mut open = text.find('{')?;
    for key in at {
        let (found, _) = members(text, open);
        let count = found.iter().filter(|member| member.key == *key).count();
        if count > 1 {
            return Some(key.to_string());
        }
        let member = only(&found, key)?;
        if text.as_bytes().get(member.value.0) != Some(&b'{') {
            return None;
        }
        open = member.value.0;
    }
    None
}

/// Where the object at the path of keys `path` opens in the object text,
/// None where a key on the way is missing, given twice or names something
/// else.
fn open_at(text: &str, path: &[&str]) -> Option<usize> {
    let mut open = text.find('{')?;
    for key in path {
        let (found, _) = members(text, open);
        let member = only(&found, key)?;
        if text.as_bytes().get(member.value.0) != Some(&b'{') {
            return None;
        }
        open = member.value.0;
    }
    Some(open)
}

/// The value at the path of keys `path`, then `key`, in the object text.
/// None where any of them is given twice.
pub(crate) fn get(text: &str, path: &[&str], key: &str) -> Option<Value> {
    let open = open_at(text, path)?;
    let (found, _) = members(text, open);
    let member = only(&found, key)?;
    serde_json::from_str(&text[member.value.0..member.value.1]).ok()
}

/// The object text with `key` set to `value` in the object at the path of
/// keys `path`, made where a key on the way is missing. A member that is
/// there has its value replaced in place; a new one goes last, spaced as
/// the member before it. An error where a key on the way names something
/// other than an object.
pub(crate) fn set(text: &str, path: &[&str], key: &str, value: &Value) -> Result<String, String> {
    let mut open = text.find('{').ok_or("it is not a JSON object")?;
    for (depth, step) in path.iter().enumerate() {
        let (found, _) = members(text, open);
        match found.iter().find(|member| member.key == *step) {
            Some(member) if text.as_bytes().get(member.value.0) == Some(&b'{') => {
                open = member.value.0;
            }
            Some(_) => return Err(format!("its {step:?} is not an object")),
            None => {
                let mut nested = value.clone();
                let mut inner = serde_json::Map::new();
                inner.insert(key.to_string(), nested.take());
                let mut made = Value::Object(inner);
                for outer in path[depth + 1..].iter().rev() {
                    let mut wrap = serde_json::Map::new();
                    wrap.insert(outer.to_string(), made);
                    made = Value::Object(wrap);
                }
                return Ok(insert(text, open, step, &made));
            }
        }
    }
    let (found, _) = members(text, open);
    if let Some(member) = found.iter().find(|member| member.key == key) {
        let (start, end) = member.value;
        return Ok(format!("{}{}{}", &text[..start], value, &text[end..]));
    }
    Ok(insert(text, open, key, value))
}

/// The object text with a member added last to the object at `open`.
fn insert(text: &str, open: usize, key: &str, value: &Value) -> String {
    let (found, close) = members(text, open);
    let member = format!("{}: {value}", Value::String(key.to_string()));
    match found.last() {
        None => format!("{}{member}{}", &text[..open + 1], &text[close..]),
        Some(last) => {
            let before = found
                .len()
                .checked_sub(2)
                .map_or(open + 1, |previous| found[previous].value.1 + 1);
            let spacing = &text[before.min(last.start)..last.start];
            let spacing = match spacing.rfind('\n') {
                Some(line) => &spacing[line..],
                None => " ",
            };
            let end = last.value.1;
            format!("{},{spacing}{member}{}", &text[..end], &text[end..])
        }
    }
}

/// The items of the list that opens at `open`, each by where it begins
/// and ends, and where the list closes.
fn items(text: &str, open: usize) -> (Vec<(usize, usize)>, usize) {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = skip_space(bytes, open + 1);
    while at < bytes.len() && bytes[at] != b']' {
        let end = value_end(bytes, at);
        found.push((at, end));
        at = skip_space(bytes, end);
        if bytes.get(at) == Some(&b',') {
            at = skip_space(bytes, at + 1);
        }
    }
    (found, at)
}

/// The object text with `value` added last to the list `key` names in the
/// object at the path of keys `path`, spaced as the item before it, so
/// that every other byte stays as it was. The list is made, as [`set`]
/// makes a member, where `key` is missing. An error where `key` names
/// something other than a list.
pub(crate) fn push(text: &str, path: &[&str], key: &str, value: &Value) -> Result<String, String> {
    let member = open_at(text, path).and_then(|open| {
        members(text, open)
            .0
            .into_iter()
            .find(|member| member.key == key)
    });
    let Some(member) = member else {
        return set(text, path, key, &Value::Array(vec![value.clone()]));
    };
    let open = member.value.0;
    if text.as_bytes().get(open) != Some(&b'[') {
        return Err(format!("its {key:?} is not a list"));
    }
    let (found, close) = items(text, open);
    Ok(match found.last() {
        None => format!("{}{value}{}", &text[..open + 1], &text[close..]),
        Some(&(start, end)) => {
            let before = found
                .len()
                .checked_sub(2)
                .map_or(open + 1, |previous| found[previous].1 + 1);
            let spacing = &text[before.min(start)..start];
            let spacing = match spacing.rfind('\n') {
                Some(line) => &spacing[line..],
                None => " ",
            };
            format!("{},{spacing}{value}{}", &text[..end], &text[end..])
        }
    })
}

/// The object text without `key` in the object at the path of keys
/// `path`, and whether it was there.
pub(crate) fn remove(text: &str, path: &[&str], key: &str) -> (String, bool) {
    let Some(open) = open_at(text, path) else {
        return (text.to_string(), false);
    };
    let (found, close) = members(text, open);
    let Some(at) = found.iter().position(|member| member.key == key) else {
        return (text.to_string(), false);
    };
    let (start, end) = if found.len() == 1 {
        (open + 1, close)
    } else if at == 0 {
        (found[0].start, found[1].start)
    } else {
        (found[at - 1].value.1, found[at].value.1)
    };
    (format!("{}{}", &text[..start], &text[end..]), true)
}

/// The keys of the object at the path of keys `path`, in the order the
/// text gives them. None where there is no such object.
pub(crate) fn keys(text: &str, path: &[&str]) -> Option<Vec<String>> {
    let open = open_at(text, path)?;
    Some(
        members(text, open)
            .0
            .into_iter()
            .map(|member| member.key)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_member_is_added_beside_others_as_they_are_spaced() {
        let text = "{\n  \"b\": [1, 2],\n    \"a\" :{\"x\":1}\n}\n";
        let added = set(text, &[], "chord", &json!({"k": 1})).unwrap();
        assert_eq!(
            added,
            "{\n  \"b\": [1, 2],\n    \"a\" :{\"x\":1},\n    \"chord\": {\"k\":1}\n}\n"
        );
        let replaced = set(&added, &[], "chord", &json!(2)).unwrap();
        assert_eq!(
            replaced,
            "{\n  \"b\": [1, 2],\n    \"a\" :{\"x\":1},\n    \"chord\": 2\n}\n"
        );
        assert_eq!(remove(&replaced, &[], "chord"), (text.to_string(), true));
    }

    #[test]
    fn an_item_is_added_last_to_a_list_as_its_items_are_spaced() {
        let text = "{\n  \"a\": 1,\n  \"l\": [\n    \"x\",\n    \"y\"\n  ]\n}\n";
        assert_eq!(
            push(text, &[], "l", &json!("z")).unwrap(),
            "{\n  \"a\": 1,\n  \"l\": [\n    \"x\",\n    \"y\",\n    \"z\"\n  ]\n}\n"
        );
        let one = "{\"l\": [\n  \"x\"\n]}";
        assert_eq!(
            push(one, &[], "l", &json!("z")).unwrap(),
            "{\"l\": [\n  \"x\",\n  \"z\"\n]}"
        );
        assert_eq!(
            push(r#"{"l":["x",{"k":[1]}]}"#, &[], "l", &json!(2)).unwrap(),
            r#"{"l":["x",{"k":[1]}, 2]}"#
        );
        assert_eq!(
            push(r#"{"l": [ ]}"#, &[], "l", &json!(1)).unwrap(),
            r#"{"l": [1]}"#
        );
        assert_eq!(
            push(r#"{"a": 1}"#, &[], "l", &json!(1)).unwrap(),
            r#"{"a": 1, "l": [1]}"#
        );
        assert!(push(r#"{"l": "x"}"#, &[], "l", &json!(1)).is_err());
    }

    #[test]
    fn a_member_is_added_to_an_empty_object_and_in_a_nested_one() {
        assert_eq!(set("{}", &[], "a", &json!(1)).unwrap(), r#"{"a": 1}"#);
        assert_eq!(
            set("{ }", &["mcpServers"], "chord", &json!({})).unwrap(),
            r#"{"mcpServers": {"chord":{}}}"#
        );
        let text = r#"{"mcpServers":{"other":{"command":"x, \"}"}},"z":true}"#;
        let added = set(text, &["mcpServers"], "chord", &json!({"command": "d"})).unwrap();
        assert_eq!(
            added,
            r#"{"mcpServers":{"other":{"command":"x, \"}"}, "chord": {"command":"d"}},"z":true}"#
        );
        assert_eq!(
            get(&added, &["mcpServers"], "chord"),
            Some(json!({"command": "d"}))
        );
        assert_eq!(remove(&added, &["mcpServers"], "chord").0, text);
        assert!(set(r#"{"mcpServers":[]}"#, &["mcpServers"], "chord", &json!(1)).is_err());
    }

    #[test]
    fn the_first_or_only_member_goes_with_its_comma() {
        let text = r#"{"chord": 1, "b": 2}"#;
        assert_eq!(
            remove(text, &[], "chord"),
            (r#"{"b": 2}"#.to_string(), true)
        );
        assert_eq!(remove(r#"{"chord": 1}"#, &[], "chord").0, "{}");
        assert!(!remove(r#"{"b": 1}"#, &[], "chord").1);
        assert_eq!(
            keys(r#"{"b": 1, "a": {}}"#, &[]),
            Some(vec!["b".into(), "a".into()])
        );
    }

    #[test]
    fn a_member_given_twice_is_read_as_none_and_named() {
        let text = r#"{"mcpServers": {"chord": {"command": "a"}, "chord": {"command": "b"}}}"#;
        assert_eq!(get(text, &["mcpServers"], "chord"), None);
        assert_eq!(twice(text, &["mcpServers", "chord"]), Some("chord".into()));
        let outer = r#"{"mcpServers": {"chord": 1}, "mcpServers": {}}"#;
        assert_eq!(get(outer, &["mcpServers"], "chord"), None);
        assert_eq!(
            twice(outer, &["mcpServers", "chord"]),
            Some("mcpServers".into())
        );
        let once = r#"{"mcpServers": {"chord": 1, "other": 2}}"#;
        assert_eq!(get(once, &["mcpServers"], "chord"), Some(json!(1)));
        assert_eq!(twice(once, &["mcpServers", "chord"]), None);
        assert_eq!(twice("{}", &["chord"]), None);
    }

    #[test]
    fn text_that_is_not_an_object_is_refused() {
        assert_eq!(object("").unwrap(), "{}");
        assert_eq!(object("  \n").unwrap(), "{}");
        assert!(object("[]").is_err());
        assert!(object("{\"a\":").is_err());
    }
}
