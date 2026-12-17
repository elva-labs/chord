//! The account service a build talks to.
//!
//! A release build talks to production. A debug build talks to the
//! development stage named by `CHORD_ACCOUNT_ISSUER` where it was built,
//! since a phone has no environment of its own to read, and to no service
//! when it was built without one. A debug build never talks to
//! production, so its keys and tokens never land beside a release
//! build's.

use chord_link::account_signin::DEFAULT_ISSUER;
use serde::Serialize;

/// What the page is told of the account service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stage {
    /// The issuer's address, or none for a debug build with no stage.
    pub issuer: Option<String>,
    pub production: bool,
}

/// The stage this build was made for.
pub fn configured() -> Stage {
    stage_for(cfg!(debug_assertions), option_env!("CHORD_ACCOUNT_ISSUER"))
}

fn stage_for(debug: bool, development: Option<&str>) -> Stage {
    if !debug {
        return Stage {
            issuer: Some(DEFAULT_ISSUER.to_string()),
            production: true,
        };
    }
    let issuer = development
        .map(str::trim)
        .filter(|issuer| !issuer.is_empty() && *issuer != DEFAULT_ISSUER)
        .map(str::to_string);
    Stage {
        issuer,
        production: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chord_link::account_signin::ISSUER_VARIABLE;

    #[test]
    fn a_release_build_talks_to_production_whatever_it_was_built_with() {
        let production = Stage {
            issuer: Some(DEFAULT_ISSUER.to_string()),
            production: true,
        };
        assert_eq!(stage_for(false, None), production);
        assert_eq!(stage_for(false, Some("https://dev.example/")), production);
    }

    #[test]
    fn a_debug_build_talks_to_the_stage_it_was_built_for() {
        assert_eq!(
            stage_for(true, Some("https://dev.example/")),
            Stage {
                issuer: Some("https://dev.example/".to_string()),
                production: false
            }
        );
    }

    #[test]
    fn a_debug_build_never_talks_to_production() {
        let nowhere = Stage {
            issuer: None,
            production: false,
        };
        assert_eq!(stage_for(true, None), nowhere);
        assert_eq!(stage_for(true, Some("  ")), nowhere);
        assert_eq!(stage_for(true, Some(DEFAULT_ISSUER)), nowhere);
    }

    #[test]
    fn the_build_reads_the_variable_the_link_names() {
        assert_eq!(ISSUER_VARIABLE, "CHORD_ACCOUNT_ISSUER");
    }

    #[test]
    fn the_page_is_told_the_address_and_nothing_more() {
        let told = serde_json::to_value(stage_for(true, Some("https://dev.example/"))).unwrap();
        assert_eq!(
            told,
            serde_json::json!({ "issuer": "https://dev.example/", "production": false })
        );
    }
}
