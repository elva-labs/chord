//! The MCP server and the host run in separate processes. One private
//! file per session holds the latest statement until the turn ends.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chord_link::wait_line::WaitLine;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn pending(home: &Path, token: &str) -> PathBuf {
    let name = URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()));
    crate::home::dir(home).join("needs-user").join(name)
}

pub(crate) fn say(home: &Path, token: &str, text: &str) -> Result<(), String> {
    let line = WaitLine::of(text).ok_or("Give the question or action in one line.")?;
    crate::kept_asks::write_own(&pending(home, token), line.as_str())
}

pub(crate) fn discard(home: &Path, token: &str) {
    let _ = std::fs::remove_file(pending(home, token));
}

pub(crate) fn take(home: &Path, token: &str) -> Option<WaitLine> {
    let path = pending(home, token);
    let text = std::fs::read_to_string(&path).ok()?;
    std::fs::remove_file(path).ok()?;
    WaitLine::of(&text)
}
