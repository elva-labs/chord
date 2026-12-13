//! `chord-remote update`: replaces the running binary with the build of the
//! latest release of its channel, or of the version asked for, unless
//! Homebrew keeps it.
//!
//! The stable channel takes the latest release that is not a pre-release.
//! The beta channel takes the newest release of all, by semantic
//! versioning's order, so it moves from one pre-release to the next and on
//! to a stable release, as Homebrew's beta formula does. A binary follows
//! the channel it was installed from: the one it was last told or last
//! updated on, kept beside the daemon's other files, and otherwise the beta
//! channel for a pre-release and the stable one for a release.
//!
//! The release's own listing names each asset's size and SHA-256 digest; the
//! download is checked against both before anything is replaced. The check
//! sits behind [`Verify`], so a signature check against a key built into
//! Chord can be added beside the digest. The new binary is written beside the
//! old one, asked for its version, and renamed over it.

use std::cmp::Ordering;
use std::fmt;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

const RELEASES: &str = "https://api.github.com/repos/elva-labs/chord/releases";
/// How many of the latest releases the beta channel looks through.
const BETA_LISTED: u32 = 30;
/// The most of the release listing that is read.
const LISTING_LIMIT: u64 = 4 * 1024 * 1024;
/// The most of a binary that is downloaded.
const BINARY_LIMIT: u64 = 512 * 1024 * 1024;

/// The machine's operating system and architecture as the release's asset
/// names write them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub os: &'static str,
    pub arch: &'static str,
}

impl Machine {
    pub fn current() -> Option<Machine> {
        let os = match std::env::consts::OS {
            "linux" => "linux",
            "macos" => "darwin",
            _ => return None,
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x86_64",
            "aarch64" => "aarch64",
            _ => return None,
        };
        Some(Machine { os, arch })
    }

    pub fn asset(&self) -> String {
        format!("chord-remote-{}-{}", self.os, self.arch)
    }
}

/// A failure, as a sentence for a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn err<T>(text: impl Into<String>) -> Result<T, Error> {
    Err(Error(text.into()))
}

/// Fetches an address over HTTPS, following redirects over HTTPS, and
/// returns at most `limit` bytes of the body of a 200 answer.
pub trait Fetch {
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, String>;
}

/// Runs a binary and returns what `version` prints.
pub trait Probe {
    fn version(&self, exe: &Path) -> Result<String, String>;
}

/// [`Probe`] that starts the binary.
pub struct Spawn;

impl Probe for Spawn {
    fn version(&self, exe: &Path) -> Result<String, String> {
        let out = std::process::Command::new(exe)
            .arg("version")
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("it exited with {}", out.status));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

/// An asset of a release as its listing describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
    /// `sha256:<hex>` when the release publishes one.
    pub digest: Option<String>,
}

/// Decides whether a downloaded binary is the one the release published.
/// Every step must pass.
pub trait Verify {
    fn check(&self, asset: &Asset, bytes: &[u8]) -> Result<(), Error>;
}

/// The size and SHA-256 digest the release's listing gives. A release that
/// publishes no digest is refused.
pub struct Digest;

impl Verify for Digest {
    fn check(&self, asset: &Asset, bytes: &[u8]) -> Result<(), Error> {
        let Some(digest) = &asset.digest else {
            return err(format!(
                "The release publishes no digest for {}, so the download cannot be checked and is not installed.",
                asset.name
            ));
        };
        let Some(want) = digest.strip_prefix("sha256:") else {
            return err(format!(
                "The release's digest for {} is not a SHA-256 ({digest}), so the download cannot be checked and is not installed.",
                asset.name
            ));
        };
        if let Some(size) = asset.size {
            if size != bytes.len() as u64 {
                return err(format!(
                    "The download of {} is {} bytes and the release says {size}; nothing was replaced.",
                    asset.name,
                    bytes.len()
                ));
            }
        }
        let got = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if !got.eq_ignore_ascii_case(want) {
            return err(format!(
                "The download of {} does not match the release's SHA-256 digest; nothing was replaced.",
                asset.name
            ));
        }
        Ok(())
    }
}

/// Which releases an update takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    /// Releases that are not pre-releases.
    #[default]
    Stable,
    /// Every release, pre-releases among them.
    Beta,
}

impl Channel {
    pub fn parse(text: &str) -> Option<Channel> {
        match text.trim() {
            "stable" => Some(Channel::Stable),
            "beta" => Some(Channel::Beta),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Beta => "beta",
        }
    }
}

/// Where the channel a binary follows is kept, in the app's folder under
/// `home`.
pub fn channel_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("remote").join("channel")
}

/// The channel to update on: the one `asked`, else the one kept under
/// `home`, else the beta channel for a pre-release `current` and the
/// stable one for a release.
pub fn resolve_channel(home: &Path, asked: Option<Channel>, current: &str) -> Channel {
    asked
        .or_else(|| {
            std::fs::read_to_string(channel_path(home))
                .ok()
                .and_then(|text| Channel::parse(&text))
        })
        .unwrap_or(if current.contains('-') {
            Channel::Beta
        } else {
            Channel::Stable
        })
}

/// Keeps `channel` under `home` as the one this binary follows.
pub fn keep_channel(home: &Path, channel: Channel) -> std::io::Result<()> {
    let path = channel_path(home);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("partial");
    std::fs::write(&partial, format!("{}\n", channel.name()))?;
    std::fs::rename(partial, path)
}

/// What to update to and how.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// A release tag, with or without the leading `v`; the latest of the
    /// channel when unset.
    pub version: Option<String>,
    /// Install even when the release is not newer than this build.
    pub force: bool,
    /// The releases to take the latest of.
    pub channel: Channel,
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Updated {
        from: String,
        to: String,
    },
    Current {
        version: String,
    },
    /// Not done, and why, as a sentence.
    Refused(String),
}

/// What an update needs from the machine, all of it handed in.
pub struct Update<'a> {
    pub fetch: &'a dyn Fetch,
    pub probe: &'a dyn Probe,
    pub verify: &'a [&'a dyn Verify],
    pub machine: Machine,
    /// This build's version.
    pub current: &'a str,
    /// The running binary.
    pub exe: &'a Path,
}

/// Whether Homebrew keeps a build at this path: in its cellar, or under one
/// of its prefixes. The daemon applies the same rule to itself.
pub fn by_homebrew(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == "Cellar")
        || path.starts_with("/opt/homebrew")
        || path.starts_with("/home/linuxbrew/.linuxbrew")
}

impl Update<'_> {
    pub fn run(&self, options: &Options) -> Result<Outcome, Error> {
        let real = std::fs::canonicalize(self.exe).map_err(|e| {
            Error(format!(
                "Could not find this binary at {}: {e}.",
                self.exe.display()
            ))
        })?;
        if by_homebrew(&real) {
            return Ok(Outcome::Refused(
                "This binary is kept by Homebrew. Run `brew upgrade chord-remote` instead (or `chord-remote-beta` for the beta)."
                    .to_string(),
            ));
        }
        let url = match (&options.version, options.channel) {
            (None, Channel::Stable) => format!("{RELEASES}/latest"),
            (None, Channel::Beta) => format!("{RELEASES}?per_page={BETA_LISTED}"),
            (Some(v), _) => format!("{RELEASES}/tags/v{}", v.trim_start_matches('v')),
        };
        let listing = self
            .fetch
            .get(&url, LISTING_LIMIT)
            .map_err(|e| Error(format!("Could not read the release from {url}: {e}.")))?;
        let release = match (&options.version, options.channel) {
            (None, Channel::Beta) => newest_release(&listing)?,
            _ => parse_release(&listing)?,
        };
        let target = release.tag.trim_start_matches('v').to_string();
        let newer = compare(&target, self.current) == Ordering::Greater;
        if !newer && !options.force {
            return Ok(Outcome::Current {
                version: self.current.to_string(),
            });
        }
        if target == self.current && !options.force {
            return Ok(Outcome::Current {
                version: self.current.to_string(),
            });
        }
        let name = self.machine.asset();
        let Some(asset) = release.assets.iter().find(|a| a.name == name) else {
            return err(format!(
                "Release {} has no {name} for this machine.",
                release.tag
            ));
        };
        let bytes = self
            .fetch
            .get(&asset.url, BINARY_LIMIT)
            .map_err(|e| Error(format!("Could not download {name}: {e}.")))?;
        for step in self.verify {
            step.check(asset, &bytes)?;
        }
        self.replace(&real, &bytes, &target)?;
        Ok(Outcome::Updated {
            from: self.current.to_string(),
            to: target,
        })
    }

    fn replace(&self, real: &Path, bytes: &[u8], expect: &str) -> Result<(), Error> {
        let mode = std::fs::metadata(real)
            .map_err(|e| Error(format!("Could not read {}: {e}.", real.display())))?
            .permissions()
            .mode()
            & 0o7777;
        let mut next: PathBuf = real.as_os_str().to_owned().into();
        next.as_mut_os_string().push(".new");
        let written = (|| {
            let _ = std::fs::remove_file(&next);
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode)
                .open(&next)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            // The creation mode is cut by the umask.
            std::fs::set_permissions(&next, std::fs::Permissions::from_mode(mode))
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_file(&next);
            return err(format!(
                "Could not write {}: {e}. Is the folder writable?",
                next.display()
            ));
        }
        let ran = self.probe.version(&next);
        let printed = match ran {
            Ok(text) => text,
            Err(e) => {
                let _ = std::fs::remove_file(&next);
                return err(format!(
                    "The downloaded binary would not run ({e}); nothing was replaced."
                ));
            }
        };
        if printed.trim().trim_start_matches('v') != expect {
            let _ = std::fs::remove_file(&next);
            return err(format!(
                "The downloaded binary says it is version {printed}, not {expect}; nothing was replaced."
            ));
        }
        if let Err(e) = std::fs::rename(&next, real) {
            let _ = std::fs::remove_file(&next);
            return err(format!("Could not replace {}: {e}.", real.display()));
        }
        Ok(())
    }
}

struct Release {
    tag: String,
    assets: Vec<Asset>,
}

/// The newest release in a listing of releases, by semantic versioning's
/// order, leaving out drafts.
fn newest_release(bytes: &[u8]) -> Result<Release, Error> {
    let json: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| Error(format!("The release listing is not JSON: {e}.")))?;
    let Some(list) = json.as_array() else {
        return err("The release listing is not a list of releases.");
    };
    let newest = list
        .iter()
        .filter(|release| release["draft"] != true)
        .filter(|release| release["tag_name"].is_string())
        .max_by(|a, b| {
            compare(
                a["tag_name"].as_str().unwrap_or_default(),
                b["tag_name"].as_str().unwrap_or_default(),
            )
        });
    match newest {
        Some(release) => release_from(release),
        None => err("The release listing holds no release."),
    }
}

fn parse_release(bytes: &[u8]) -> Result<Release, Error> {
    let json: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| Error(format!("The release listing is not JSON: {e}.")))?;
    release_from(&json)
}

fn release_from(json: &serde_json::Value) -> Result<Release, Error> {
    let Some(tag) = json["tag_name"].as_str() else {
        return err("The release listing names no version.");
    };
    let assets = json["assets"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some(Asset {
                        name: a["name"].as_str()?.to_string(),
                        url: a["browser_download_url"].as_str()?.to_string(),
                        size: a["size"].as_u64(),
                        digest: a["digest"].as_str().map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Release {
        tag: tag.to_string(),
        assets,
    })
}

/// Orders two versions the way semver does: the numbers first, a version
/// with a pre-release below the same without one.
pub fn compare(a: &str, b: &str) -> Ordering {
    fn split(v: &str) -> (Vec<u64>, Option<&str>) {
        let v = v.trim_start_matches('v');
        let v = v.split('+').next().unwrap_or(v);
        let (core, pre) = match v.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (v, None),
        };
        (
            core.split('.').map(|n| n.parse().unwrap_or(0)).collect(),
            pre,
        )
    }
    let (an, ap) = split(a);
    let (bn, bp) = split(b);
    let len = an.len().max(bn.len());
    for i in 0..len {
        let order = an.get(i).unwrap_or(&0).cmp(bn.get(i).unwrap_or(&0));
        if order != Ordering::Equal {
            return order;
        }
    }
    match (ap, bp) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            let (mut x, mut y) = (x.split('.'), y.split('.'));
            loop {
                match (x.next(), y.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(p), Some(q)) => {
                        let order = match (p.parse::<u64>(), q.parse::<u64>()) {
                            (Ok(p), Ok(q)) => p.cmp(&q),
                            (Ok(_), Err(_)) => Ordering::Less,
                            (Err(_), Ok(_)) => Ordering::Greater,
                            (Err(_), Err(_)) => p.cmp(q),
                        };
                        if order != Ordering::Equal {
                            return order;
                        }
                    }
                }
            }
        }
    }
}

/// [`Fetch`] over ureq and rustls, trusting the certificates the operating
/// system trusts, following up to five redirects and only to HTTPS.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub struct Https {
    agent: ureq::Agent,
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
impl Https {
    pub fn new() -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(std::time::Duration::from_secs(10)))
            .timeout_global(Some(std::time::Duration::from_secs(600)))
            .max_redirects(5)
            .https_only(true)
            .http_status_as_error(false)
            .tls_config(tls)
            .user_agent("Chord")
            .build();
        Https {
            agent: ureq::Agent::new_with_config(config),
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
impl Default for Https {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
impl Fetch for Https {
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
        let mut answer = self
            .agent
            .get(url)
            .header(
                "Accept",
                "application/octet-stream, application/vnd.github+json",
            )
            .call()
            .map_err(|e| e.to_string())?;
        let status = answer.status().as_u16();
        if status != 200 {
            return Err(format!("the server answered {status}"));
        }
        answer
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "remote_update_tests.rs"]
mod tests;
