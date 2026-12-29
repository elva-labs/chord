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
    let mut deleted = 0;
    let mut forward = request.after.is_some();
    let mut first = false;
    let mut empty = None;
    let mut unavailable = None;
    loop {
        let conversation = &conversations[index];
        let history = match load(&conversation.id) {
            Ok(Some(history)) => history,
            Ok(None) => return Ok(Value::Null),
            Err(error) if conversations.len() == 1 || (index == 0 && named == Some(0)) => {
                return Err(error)
            }
            Err(error) => {
                // Leave the phone's before cursor in place on a failed read.
                // Only a confirmed absence lets the page pass this link.
                if let Some(start) = before {
                    if !missing(&conversation.id) {
                        return Err(error);
                    }
                    if index > start {
                        deleted += 1;
                    }
                }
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
                    deleted > 0 && index == start + deleted + 1 && index < scopes.len()
                }) {
                    // Both endpoints and only deleted conversations between.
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
            if named.is_none() {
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
