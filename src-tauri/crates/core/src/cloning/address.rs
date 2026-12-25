use crate::project::{canonical_forge_host, normalise_remote_url};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Address {
    pub host: String,
    pub path: String,
    pub remote: String,
    pub ssh: String,
    pub https: String,
    pub first: Option<String>,
}

const INVALID: &str = "Expected an HTTPS or SSH repository address or owner/repo";

fn word(s: &str) -> bool {
    !s.is_empty()
        && !matches!(s, "." | "..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub fn parse(input: &str) -> Result<Address, String> {
    if input.starts_with('-')
        || input.len() > 4096
        || input.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(INVALID.into());
    }
    if let Some((owner, repo)) = input.split_once('/') {
        if word(owner) && word(repo) && !owner.starts_with('.') {
            let mut a = parse(&format!("https://github.com/{input}"))?;
            a.first = None;
            return Ok(a);
        }
    }
    let https = input.starts_with("https://");
    let (authority, path, scp) = if let Some(rest) = input
        .strip_prefix("https://")
        .or_else(|| input.strip_prefix("ssh://"))
    {
        let (a, p) = rest.split_once('/').ok_or(INVALID)?;
        (a, p, false)
    } else {
        let start = input.find(']').map_or(0, |i| i + 1);
        let i = start + input[start..].find(':').ok_or(INVALID)?;
        if i <= 1
            || input[..i].eq_ignore_ascii_case("file")
            || input[i + 1..].starts_with("//")
            || input[i + 1..].starts_with(':')
        {
            return Err(INVALID.into());
        }
        (&input[..i], &input[i + 1..], true)
    };
    let endpoint = match authority.split_once('@') {
        Some((u, h)) if word(u) && !u.starts_with('-') => h,
        Some(_) => return Err(INVALID.into()),
        None => authority,
    };
    let (host, port) = match endpoint.rsplit_once(':') {
        Some((h, p)) if !endpoint.ends_with(']') => {
            if scp || !p.bytes().all(|c| c.is_ascii_digit()) {
                return Err(INVALID.into());
            }
            (
                h,
                Some(p.parse::<u16>().ok().filter(|n| *n != 0).ok_or(INVALID)?),
            )
        }
        _ => (endpoint, None),
    };
    let ip = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .and_then(|h| h.parse::<std::net::Ipv6Addr>().ok());
    if ip.is_none() && (!word(host) || host.starts_with(['-', '.'])) {
        return Err(INVALID.into());
    }
    let path = path.trim_end_matches('/');
    if scp && path.split('/').next().is_some_and(|s| s.contains('@')) {
        return Err(INVALID.into());
    }
    if path.is_empty()
        || path.starts_with('-')
        || path.starts_with('/') && !scp
        || path.contains("//")
        || path.split('/').any(|part| matches!(part, "." | ".."))
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-+~@%".contains(&b))
    {
        return Err(INVALID.into());
    }
    for escape in path.split('%').skip(1) {
        let b = escape
            .get(..2)
            .and_then(|s| u8::from_str_radix(s, 16).ok())
            .ok_or(INVALID)?;
        if b.is_ascii_control() || b"/\\.:@".contains(&b) {
            return Err(INVALID.into());
        }
    }
    let remote = normalise_remote_url(input).ok_or(INVALID)?;
    let host = host.to_ascii_lowercase();
    let other = canonical_forge_host(&host, port, !https).unwrap_or(&host);
    let rel = path.trim_start_matches('/').trim_start_matches("~/");
    if rel.is_empty() {
        return Err(INVALID.into());
    }
    let ssh = if https {
        format!("git@{other}:{rel}")
    } else {
        input.to_owned()
    };
    let https_url = if https {
        input.to_owned()
    } else {
        format!("https://{other}/{rel}")
    };
    Ok(Address {
        host,
        path: rel.into(),
        remote,
        ssh,
        https: https_url,
        first: Some(if https { "https" } else { "ssh" }.into()),
    })
}

/// A synced identity distinguishes an absolute path from a home-relative one.
pub fn known(remote: &str) -> Result<Address, String> {
    let (authority, path) = remote.split_once('/').ok_or(INVALID)?;
    let url = if authority.contains('@') || path.starts_with('~') {
        format!("ssh://{remote}")
    } else {
        format!("https://{remote}")
    };
    let mut address = parse(&url)?;
    if address.remote != remote {
        return Err(INVALID.into());
    }
    address.first = None;
    Ok(address)
}
