use super::address;
use crate::{
    project::{self, ProjectIdentity},
    Core,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

pub fn inventory(core: &Core) -> HashSet<String> {
    core.sessions_held()
        .into_iter()
        .map(|r| r.project)
        .collect::<HashSet<_>>()
        .into_iter()
        .filter_map(|path| {
            project::identify(Path::new(&path))
                .ok()
                .map(|id| id.remote().to_owned())
        })
        .collect()
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    identity: ProjectIdentity,
    name: String,
    machine: Option<String>,
    last_used: Option<u64>,
}

fn candidates(
    mut rows: Vec<Project>,
    target: &str,
    mut present: HashSet<String>,
) -> Vec<serde_json::Value> {
    for row in &rows {
        if row.machine.as_deref() == Some(target) {
            present.insert(row.identity.remote().to_owned());
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse((r.last_used, r.machine.is_some())));
    let mut seen = HashSet::new();
    rows.into_iter()
        .filter(|r| !present.contains(r.identity.remote()) && seen.insert(r.identity.clone()))
        .map(|r| {
            let address = address::known(r.identity.remote()).ok();
            serde_json::json!({
                "name":r.name,"machine":r.machine,"lastUsed":r.last_used,
                "identity":r.identity,"address":address
            })
        })
        .collect()
}

/// Only the requesting desktop needs the account mirror and open folders.
pub fn known_projects(
    core: &Core,
    target: &str,
    present: HashSet<String>,
    open: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut rows: Vec<Project> =
        serde_json::from_value(open).map_err(|_| "Invalid open projects")?;
    for row in core.sessions_held() {
        if let Ok(identity) = project::identify(Path::new(&row.project)) {
            rows.push(Project {
                name: identity.default_name(),
                identity,
                machine: Some(String::new()),
                last_used: row.last_turn.or(row.started),
            })
        }
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "linux", target_os = "windows"),
        not(target_env = "musl")
    ))]
    if let Ok(account) = core.account() {
        let view = account.overview();
        for p in view.projects.into_iter().filter(|p| p.sync) {
            rows.push(Project {
                identity: p.identity.clone(),
                name: p.name.clone(),
                machine: None,
                last_used: None,
            });
            for s in view.elsewhere.iter().filter(|s| s.project == p.id) {
                rows.push(Project {
                    identity: p.identity.clone(),
                    name: p.name.clone(),
                    machine: Some(crate::remote_path::relay_host(&s.machine_id)),
                    last_used: s.last_turn.or(s.started),
                })
            }
        }
    }
    Ok(serde_json::Value::Array(candidates(rows, target, present)))
}

#[test]
fn the_latest_source_wins_unless_the_target_has_the_checkout() {
    let row = |name: &str, machine: Option<&str>, last_used: Option<u64>| Project {
        name: name.into(),
        identity: ProjectIdentity::new(format!("github.com/team/{name}"), Some("sub".into()))
            .unwrap(),
        machine: machine.map(String::from),
        last_used,
    };
    let list = candidates(
        vec![
            row("old", Some(""), Some(1)),
            row("recent", Some(""), Some(4)),
            row("recent", Some("chord://other"), Some(6)),
            row("missing", None, None),
            row("here", Some("chord://target"), Some(2)),
            row("here", Some(""), Some(9)),
        ],
        "chord://target",
        HashSet::new(),
    );
    assert_eq!(list.len(), 3);
    assert_eq!(list[0]["machine"], "chord://other");
    assert_eq!(list[0]["identity"]["subpath"], "sub");
    assert_eq!(list[1]["name"], "old");
    assert_eq!(list[2]["name"], "missing");
}
