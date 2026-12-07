//! Profiles a harness offers under an account's configuration directory.

use std::path::Path;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub provider: Option<String>,
    /// Keys the profile lists but a session is not given.
    pub left_out: Vec<String>,
}

pub trait Profiles: Send + Sync {
    fn list(&self, dir: &Path) -> Vec<Profile>;
}
