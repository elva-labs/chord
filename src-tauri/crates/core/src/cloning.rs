//! Repository work belongs to the machine that owns the checkout.
mod address;
mod check;
mod jobs;
mod projects;
mod run;
mod ssh;
use crate::{carry::RelativePath, env, project, Core};
pub(crate) use jobs::Jobs;
pub use projects::known_projects;
use serde::Deserialize;
use serde_json::{json, Value};
pub(crate) use ssh::Offers;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

struct Machine {
    home: PathBuf,
    vars: HashMap<String, String>,
}

fn folder_name(name: &str) -> Result<(), String> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if name.eq_ignore_ascii_case(".git")
        || name.eq_ignore_ascii_case("git~1")
        || matches!(
            stem.as_str(),
            "CONIN$" | "CONOUT$" | "COM¹" | "COM²" | "COM³" | "LPT¹" | "LPT²" | "LPT³"
        )
        || RelativePath::new(&stem).is_err() && !stem.is_empty()
        || name.contains(['/', '\\'])
        || name.trim().is_empty()
        || RelativePath::new(name).is_err()
    {
        return Err("Invalid folder name".into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    Inventory,
    Parse {
        address: String,
    },
    Check {
        address: Input,
    },
    Trust {
        url: String,
        host: String,
        port: u16,
        fingerprint: String,
    },
    Target {
        path: PathBuf,
        name: String,
        url: String,
    },
    Start {
        path: PathBuf,
        name: String,
        url: String,
        subpath: Option<String>,
    },
    Jobs,
    Cancel {
        id: String,
    },
    PublicKey,
    MakeKey,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Input {
    Address(String),
    Known(project::ProjectIdentity),
}

fn full(url: &str) -> Result<address::Address, String> {
    let a = address::parse(url)?;
    a.first
        .as_ref()
        .ok_or("Expected a complete repository address")?;
    Ok(a)
}

fn destination(path: &Path, name: &str) -> Result<PathBuf, String> {
    folder_name(name)?;
    if !path.is_absolute() {
        return Err("Expected an absolute parent folder".into());
    }
    Ok(path.join(name))
}

fn target(path: &Path, remote: &str) -> Result<&'static str, String> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("absent"),
        Err(e) => Err(e.to_string()),
        Ok(meta)
            if meta.is_dir()
                && project::identify(path)
                    .is_ok_and(|id| id.subpath().is_none() && id.remote() == remote) =>
        {
            Ok("same")
        }
        _ => Ok("other"),
    }
}

pub fn request(core: &Core, params: Value) -> Result<Value, String> {
    // A qualified drive path has a slash between the relay host and drive.
    #[cfg(windows)]
    let params = {
        let mut params = params;
        if let Some(path) = params["path"]
            .as_str()
            .and_then(|p| p.strip_prefix('/'))
            .filter(|p| Path::new(p).is_absolute())
        {
            params["path"] = json!(path);
        }
        params
    };
    let op = serde_json::from_value(params).map_err(|_| "Invalid clone request")?;
    let machine = || {
        let home = core.home().ok_or("No home directory")?.to_owned();
        let vars = env::environment().vars.clone();
        Ok::<_, String>(Machine { home, vars })
    };
    Ok(match op {
        Request::Inventory => json!(projects::inventory(core)),
        Request::Parse { address } => json!(address::parse(&address)?),
        Request::Check { address } => {
            let address = match address {
                Input::Address(raw) => address::parse(&raw)?,
                Input::Known(id) => address::known(id.remote())?,
            };
            let answer = machine()?.check(address);
            if let check::Check::UnknownKey {
                url,
                host,
                port,
                fingerprint,
                ..
            } = &answer
            {
                core.clone_keys.remember(url, host, *port, fingerprint);
            }
            json!(answer)
        }
        Request::Trust {
            url,
            host,
            port,
            fingerprint,
        } => {
            full(&url)?;
            if !core.clone_keys.take(&url, &host, port, &fingerprint) {
                return Err("Check this server key again before trusting it".into());
            }
            let machine = machine()?;
            match machine.probe(&url) {
                check::Check::UnknownKey {
                    host: h,
                    port: p,
                    fingerprint: f,
                    ..
                } if h == host && p == port && f == fingerprint => {
                    machine.trust(
                        &url,
                        ssh::Unknown {
                            host,
                            port,
                            fingerprint,
                        },
                    )?;
                    Value::Null
                }
                _ => return Err("Server key no longer matches the check".into()),
            }
        }
        Request::Target { path, name, url } => {
            json!(target(&destination(&path, &name)?, &full(&url)?.remote)?)
        }
        Request::Start {
            path,
            name,
            url,
            subpath,
        } => {
            let dest = destination(&path, &name)?;
            let remote = full(&url)?.remote;
            if target(&dest, &remote)? != "absent" {
                return Err("That name is taken".into());
            }
            let subpath = subpath
                .map(RelativePath::new)
                .transpose()
                .map_err(|e| e.to_string())?;
            core.clones.start(
                machine()?,
                core.sink.clone(),
                jobs::Plan {
                    path,
                    name,
                    url,
                    remote,
                    subpath,
                },
            )?
        }
        Request::Cancel { id } => core.clones.cancel(&id)?,
        Request::Jobs => core.clones.list(),
        Request::PublicKey => json!(machine()?.key()),
        Request::MakeKey => json!(machine()?.make_key()?),
    })
}

#[cfg(test)]
mod tests;
