//! A held row's readable conversations. Only a from link carries messages.
//! The caller can select a part of this row, never a transcript by path.
use crate::history_part::{page, Read, Segment};
use crate::integrated::{History, Image};
use crate::Core;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

struct Conversation {
    id: String,
    scope: String,
    recorded: bool,
}

fn chain(core: &Core, head: &str) -> Result<Vec<Conversation>, String> {
    let store = core.session_store_get()?;
    let mut result = Vec::new();
    let mut next = Some(head);
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = next {
        if !seen.insert(id) {
            break;
        }
        result.push(Conversation {
            id: id.into(),
            recorded: store.data.continuations.contains_key(id),
            scope: crate::history_part::hex(Sha256::digest(id)),
        });
        next = store
            .data
            .continuations
            .get(id)
            .and_then(|link| link.from.as_deref())
            .filter(|id| !store.data.quarantined.contains(*id));
    }
    Ok(result)
}

pub(crate) fn picture_session(core: &Core, head: &str, scope: &str) -> Result<String, String> {
    chain(core, head)?
        .into_iter()
        .find(|c| c.scope == scope)
        .map(|c| c.id)
        .ok_or_else(|| "The conversation is unavailable.".into())
}

/// A single batch can straddle a boundary. Preserve the requested order,
/// including missing pictures and unqualified refs from an older computer.
pub(crate) fn images(
    core: &Core,
    head: &str,
    refs: &[String],
    load: impl Fn(&str, &[String]) -> Result<Vec<Option<Image>>, String>,
) -> Result<Vec<Option<Image>>, String> {
    let conversations = chain(core, head)?;
    let mut groups = std::collections::BTreeMap::<&str, Vec<(usize, String)>>::new();
    let mut answer = vec![None; refs.len()];
    for (at, reference) in refs.iter().enumerate() {
        let (id, name) = match reference
            .strip_prefix("chord:")
            .and_then(|s| s.split_once(':'))
        {
            Some((scope, name)) => {
                let Some(c) = conversations.iter().find(|c| c.scope == scope) else {
                    continue;
                };
                (c.id.as_str(), name)
            }
            None => (head, reference.as_str()),
        };
        groups.entry(id).or_default().push((at, name.into()));
    }
    for (id, group) in groups {
        let (indices, names): (Vec<_>, Vec<_>) = group.into_iter().unzip();
        let found = load(id, &names)?;
        for (index, image) in indices.into_iter().zip(found) {
            answer[index] = image;
        }
    }
    Ok(answer)
}

pub(crate) fn read(
    core: &Core,
    head: &str,
    mut request: Read,
    presentations: Option<Value>,
    load: impl Fn(&str) -> Result<Option<History>, String>,
    missing: impl Fn(&str) -> bool,
) -> Result<Value, String> {
    let conversations = chain(core, head)?;
    // A cursor proves the prefix of one transcript only. Include the
    // nearby scopes in catch-up replies, even when no item follows it.
    let scopes: Vec<_> = conversations
        .iter()
        .take(256)
        .map(|c| c.scope.as_str())
        .collect();
    let catch_up = request.after.is_some();
    let cursor = request.before.as_ref().or(request.after.as_ref());
    let named = cursor
        .and_then(|id| id.split_once(':'))
        .and_then(|(scope, _)| conversations.iter().position(|c| c.scope == scope));
    let mut reset = cursor.is_some() && named.is_none();
    if reset && !(request.before.is_some() && request.after.is_some()) {
        request = Read::default();
    }
    let before = request.before.as_ref().and(named);
    let mut index = named.unwrap_or(0);
    let mut forward = request.after.is_some();
    let mut first = false;
    let mut empty = None;
    let mut unavailable = None;
    loop {
        let conversation = &conversations[index];
        let history = match load(&conversation.id) {
            Ok(Some(history)) => history,
            Ok(None) => return Ok(Value::Null),
            Err(_) if before.is_some() && missing(&conversation.id) => History::default(),
            // Skipping the cursor's own conversation can hide its unread
            // prefix without leaving a gap between conversation scopes.
            Err(error)
                if conversations.len() == 1
                    || before == Some(index)
                    || (index == 0 && named == Some(0)) =>
            {
                return Err(error)
            }
            Err(error) => {
                // Keep looking for older messages. A read failure leaves
                // the entire crossing unconfirmed, even across empty links.
                unavailable.get_or_insert(error);
                History::default()
            }
        };
        let has_cursor = request.before.is_some() || request.after.is_some();
        let history_cut = history.cut;
        let mut answer = page(
            history,
            std::mem::take(&mut request),
            presentations.clone(),
            Some(Segment {
                scope: &conversation.scope,
                chain: if catch_up {
                    &scopes
                } else if let Some(start) = before.filter(|&start| {
                    unavailable.is_none() && index > start + 1 && index < scopes.len()
                }) {
                    // Everything between the endpoints was empty or gone.
                    &scopes[start..=index]
                } else {
                    &[]
                },
                head: &conversations[0].scope,
                older: index + 1 < conversations.len(),
                first,
                reset,
                unlinked: reset && !conversation.recorded,
                gap: forward && (unavailable.is_some() || (first && history_cut)),
            }),
        )?;
        if has_cursor && answer["part"]["missing"] == true && index != 0 {
            // A deleted earlier transcript can still have a readable
            // neighbour. A changed prefix requires a fresh tail.
            if !answer["items"].as_array().unwrap().is_empty() {
                reset = true;
                forward = false;
                index = 0;
                continue;
            }
            answer["part"]["missing"] = json!(false);
        }
        if !answer["items"].as_array().unwrap().is_empty() {
            return Ok(answer);
        }
        if has_cursor || empty.is_none() {
            empty = Some(answer);
        }
        if forward && index > 0 {
            index -= 1;
            first = true;
        } else if !forward && index + 1 < conversations.len() {
            index += 1;
        } else {
            if named.is_none() || before.is_some() {
                if let Some(error) = unavailable {
                    return Err(error);
                }
            }
            let mut answer = empty.unwrap();
            answer["part"]["after"] = json!(false);
            answer["part"]["before"] = json!(false);
            if forward && unavailable.is_some() {
                answer["part"]["shortened"] = json!(true);
            }
            return Ok(answer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::testing::Recorder;
    use crate::integrated::{Event, Said};
    use crate::scratch::Scratch;
    use std::sync::Arc;

    fn check_before_cursor(head: &str) {
        let home = Scratch::new("before-cursor");
        let core = Core::in_home(Arc::new(Recorder::default()), home.path().to_owned());
        core.session_store_hand_over(
            serde_json::from_value(json!({"continuations":{
                "c":{"from":"b"}, "b":{"from":"a"}
            }}))
            .unwrap(),
        )
        .unwrap();
        let load = |id: &str| {
            let mut history = History::default();
            for at in 0..2 {
                history.items.push(Said {
                    at,
                    model: None,
                    event: Event::Text {
                        complete_reply: false,
                        may_offer_command: false,
                        block: at.to_string(),
                        text: format!("{id}{at}"),
                        done: true,
                        parent: None,
                    },
                });
            }
            Ok(Some(history))
        };
        // The phone holds only the second item of b. Its cursor is the
        // same when a later conversation has become the head.
        let b = read(&core, "b", Read::default(), None, load, |_| false).unwrap();
        let before = || Read {
            before: Some(b["part"]["ids"][1].as_str().unwrap().to_owned()),
            after: None,
        };
        let unavailable = |id: &str| {
            if id == "b" {
                Err("cannot read b".into())
            } else {
                load(id)
            }
        };
        let failed = read(&core, head, before(), None, unavailable, |_| false);
        assert_eq!(failed.unwrap_err(), "cannot read b");
        let retry = read(&core, head, before(), None, load, |_| false).unwrap();
        assert_eq!(retry["part"]["ids"], json!([b["part"]["ids"][0]]));
        let gone = read(&core, head, before(), None, unavailable, |id| id == "b").unwrap();
        assert_eq!(gone["items"][0]["event"]["text"], "a0");
    }

    #[test]
    fn before_cursor_in_the_newest_conversation_survives_a_read_error() {
        check_before_cursor("b");
    }

    #[test]
    fn before_cursor_in_an_older_conversation_survives_a_read_error() {
        check_before_cursor("c");
    }
}
