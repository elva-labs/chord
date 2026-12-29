//! Repository work belongs to the machine that owns the checkout.
pub(crate) mod address;
mod check;
pub(crate) use check::unreachable;
mod jobs;
mod projects;
mod run;
pub(crate) mod ssh;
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
    parent: Option<PathBuf>,
    home: PathBuf,
    vars: HashMap<String, String>,
}

impl Machine {
    fn under(mut self, parent: PathBuf) -> Result<Self, String> {
        if !parent.as_os_str().is_empty() {
            if !parent.is_absolute() {
                return Err("Expected an absolute parent folder".into());
            }
            self.parent = Some(parent);
        }
        Ok(self)
    }

    fn scratch(&self) -> std::io::Result<tempfile::TempDir> {
        let dir = match &self.parent {
            Some(parent) => tempfile::tempdir_in(parent)?,
            None => tempfile::tempdir()?,
        };
        repository_context(dir.path())?;
        Ok(dir)
    }
}

// Git discovers conditional gitdir includes only in a repository.
// These markers live in private scratch space outside the checkout.
fn repository_context(dir: &Path) -> std::io::Result<()> {
    let git = dir.join(".git");
    std::fs::create_dir(&git)?;
    std::fs::create_dir(git.join("objects"))?;
    std::fs::create_dir(git.join("refs"))?;
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n")
}

use crate::project::folder_name;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    Inventory,
    Parse {
        address: String,
    },
    Check {
        #[serde(default)]
        path: PathBuf,
        address: Input,
    },
    Trust {
        #[serde(default)]
        path: PathBuf,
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
    with_sink(core, params, core.sink.clone(), None)
}

pub(crate) fn with_sink(
    core: &Core,
    params: Value,
    sink: std::sync::Arc<dyn crate::Sink>,
    phone: Option<&str>,
) -> Result<Value, String> {
    let offer = |path: &Path, url: &str| match phone {
        Some(device) => format!("phone:{device}\0{}\0{url}", path.display()),
        None => url.to_owned(),
    };
    let op = serde_json::from_value(params).map_err(|_| "Invalid clone request")?;
    let machine = || {
        let home = core.home().ok_or("No home directory")?.to_owned();
        let vars = env::environment().vars.clone();
        #[cfg(all(test, unix))]
        let vars = core.clones.test_env.get().cloned().unwrap_or(vars);
        Ok::<_, String>(Machine {
            home,
            vars,
            parent: None,
        })
    };
    Ok(match op {
        Request::Inventory => json!(projects::inventory(core)),
        Request::Parse { address } => json!(address::parse(&address)?),
        Request::Check { address, path } => {
            let address = match address {
                Input::Address(raw) => address::parse(&raw)?,
                Input::Known(id) => address::known(id.remote())?,
            };
            let answer = machine()?.under(path.clone())?.check(address);
            if let check::Check::UnknownKey {
                url,
                host,
                port,
                fingerprint,
                ..
            } = &answer
            {
                core.clone_keys
                    .remember(&offer(&path, url), host, *port, fingerprint);
            }
            json!(answer)
        }
        Request::Trust {
            path,
            url,
            host,
            port,
            fingerprint,
        } => {
            full(&url)?;
            if !core
                .clone_keys
                .take(&offer(&path, &url), &host, port, &fingerprint)
            {
                return Err("Check this server key again before trusting it".into());
            }
            let machine = machine()?.under(path)?;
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
                        || phone.is_none_or(|owner| core.phone_allowed(owner)),
                    )?;
                    Value::Null
                }
                check::Check::Unreachable => return Err("unreachable".into()),
                check::Check::ChangedKey { .. } | check::Check::UnknownKey { .. } => {
                    return Err("Server key no longer matches the check".into())
                }
                _ => return Err("Server did not offer an unknown key".into()),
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
            // The phone checks the destination before taking the job
            // lock. Installation always claims it by exclusive rename.
            if phone.is_none() && target(&dest, &remote)? != "absent" {
                return Err("That name is taken".into());
            }
            let subpath = subpath
                .map(RelativePath::new)
                .transpose()
                .map_err(|e| e.to_string())?;
            core.clones.start_for(
                machine()?,
                sink,
                jobs::Plan {
                    path,
                    name,
                    url,
                    remote,
                    subpath,
                },
                phone.is_some(),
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
