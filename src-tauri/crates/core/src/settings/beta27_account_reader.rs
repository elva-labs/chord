//! Account reader definitions from v1.0.0-beta.27 (021d0ace39a06351b370e94256091bb16298598f).

#![allow(dead_code)]
use crate::account::Dirs;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
const LONGEST_ACCOUNT: usize = 40;
const OWN_ACCOUNT: &str = "Default";
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Account {
    pub directories: Dirs,
}

impl<'de> Deserialize<'de> for Account {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        stored_account(&value, true).map_err(serde::de::Error::custom)
    }
}

/// The keys of an account in the settings file that the versions before
/// its `directories` table read, by harness id, and the only ones they
/// read: Claude Code's and Codex's. No later harness has one.
const EARLIER_KEYS: [(&str, &str); 2] = [
    (
        crate::claude_harness::ID,
        crate::claude_harness::EARLIER_KEY,
    ),
    (crate::codex_harness::ID, crate::codex_harness::EARLIER_KEY),
];

/// An account as the file or the window gives it, by the rule [`Account`]
/// describes. Read `strict`, a value that is not an object, a `directories`
/// that is not a table or a directory that is not text does not read;
/// otherwise the account reads with no directories, or the entry is passed
/// over.
fn stored_account(value: &Value, strict: bool) -> Result<Account, String> {
    let mut directories = BTreeMap::new();
    let Some(fields) = value.as_object() else {
        return match strict {
            true => Err("an account is a table of directories".into()),
            false => Ok(Account::default()),
        };
    };
    let mut take = |harness: &str, dir: &Value| match dir {
        Value::String(dir) => {
            directories.insert(harness.to_string(), dir.clone());
            Ok(())
        }
        Value::Null => Ok(()),
        _ if strict => Err(format!("the directory for {harness} is a path")),
        _ => Ok(()),
    };
    match fields.get("directories") {
        Some(Value::Object(given)) => {
            for (harness, dir) in given {
                take(harness, dir)?;
            }
        }
        Some(_) if strict => return Err("directories is a table by harness".into()),
        Some(_) => return Ok(Account::default()),
        None => {
            for (harness, key) in EARLIER_KEYS {
                if let Some(dir) = fields.get(key) {
                    take(harness, dir)?;
                }
            }
        }
    }
    Ok(Account {
        directories: Dirs(directories),
    })
}

fn account_shape(registry: &crate::adapter::Registry, name: &str) -> String {
    let described = registry.harnesses();
    let products: Vec<&str> = described
        .iter()
        .filter(|harness| harness.takes_account_dir())
        .map(|harness| harness.product.as_ref())
        .collect();
    let mut words = String::new();
    for (n, product) in products.iter().enumerate() {
        let joint = match n {
            0 => "a directory for ",
            n if n + 1 == products.len() => " and one for ",
            _ => ", one for ",
        };
        words.push_str(joint);
        words.push_str(product);
    }
    format!("{name} is {words}")
}

fn account_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.chars().count() > LONGEST_ACCOUNT {
        return Err(format!(
            "an account's name is a few words, {LONGEST_ACCOUNT} characters at most"
        ));
    }
    if name.trim().eq_ignore_ascii_case(OWN_ACCOUNT) {
        return Err(format!(
            "{OWN_ACCOUNT} is the harnesses' own login, so no account can be called that"
        ));
    }
    Ok(())
}

fn account(
    registry: &crate::adapter::Registry,
    name: &str,
    value: &Value,
) -> Result<Account, String> {
    account_name(name)?;
    let account = stored_account(value, true).map_err(|_| account_shape(registry, name))?;
    for dir in account.directories.0.values() {
        if !is_directory(dir) {
            return Err(format!("a directory of {name} is a path, not {dir:?}"));
        }
    }
    Ok(account)
}

fn is_directory(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.len() <= 512 && !text.contains('\0')
}

pub(super) fn reads(value: &Value) -> bool {
    account(&crate::adapter::Registry::default(), "Work", value).is_ok()
}
