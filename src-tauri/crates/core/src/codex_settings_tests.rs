use serde_json::json;

use super::*;

fn values(pairs: &[(&str, &str)]) -> AgentValues {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn models() -> Value {
    json!({ "data": [
        { "id": "sol", "model": "sol", "serviceTiers": [
            { "id": "priority", "name": "Fast", "description": "2x speed, increased usage" },
            { "id": "ultra", "name": "Ultrafast", "description": "3x speed" },
        ] },
        { "id": "terra", "model": "terra", "serviceTiers": [] },
    ] })
}

fn of<'a>(listed: &'a [AgentSetting], key: &str) -> &'a AgentSetting {
    listed.iter().find(|setting| setting.key == key).unwrap()
}

#[test]
fn a_start_keeps_only_what_codex_takes() {
    let settings = CodexSettings::new(&values(&[
        ("speed", "priority"),
        ("summary", "loud"),
        ("search", "live"),
        ("other", "x"),
    ]));
    assert_eq!(
        settings.chosen,
        values(&[("speed", "priority"), ("search", "live")])
    );
    assert_eq!(settings.start_search(), Some("live"));
}

#[test]
fn nothing_is_sent_for_what_was_not_chosen() {
    let mut settings = CodexSettings::new(&AgentValues::new());
    settings.read_models(&models());
    let mut params = json!({});
    settings.put(&mut params, Some("sol"), true);
    assert_eq!(params, json!({}));
}

#[test]
fn a_chosen_tier_goes_only_to_a_model_that_offers_it() {
    let mut settings =
        CodexSettings::new(&values(&[("speed", "priority"), ("summary", "detailed")]));
    settings.read_models(&models());
    let mut params = json!({});
    settings.put(&mut params, Some("sol"), true);
    assert_eq!(
        params,
        json!({ "serviceTier": "priority", "summary": "detailed" })
    );

    let mut params = json!({});
    settings.put(&mut params, Some("terra"), false);
    assert_eq!(params, json!({ "serviceTier": "default" }));

    let listed = settings.listed(Some("terra"), "Terra", false, None);
    let speed = of(&listed, "speed");
    assert_eq!(speed.value, "priority");
    assert_eq!(speed.held.as_deref(), Some("Terra has no Fast"));
    assert!(of(&listed, "summary").held.is_some());
}

#[test]
fn the_speed_offers_the_model_s_tiers_and_compares_against_standard() {
    let mut settings = CodexSettings::new(&AgentValues::new());
    settings.read_models(&models());
    let listed = settings.listed(Some("sol"), "Sol", true, None);
    let speed = of(&listed, "speed");
    let offered: Vec<&str> = speed.choices.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(offered, ["Standard", "Fast", "Ultrafast"]);
    assert_eq!(
        (speed.value.as_str(), speed.default.as_str()),
        ("default", "default")
    );
    assert!(settings.takes("speed", "ultra"));
    assert!(!settings.takes("speed", "warp"));
}

#[test]
fn fast_from_the_configuration_shows_as_set() {
    let mut settings = CodexSettings::new(&AgentValues::new());
    settings.read_models(&models());
    settings.read_config(&json!({ "service_tier": "fast" }));
    let listed = settings.listed(Some("sol"), "Sol", true, None);
    let speed = of(&listed, "speed");
    assert_eq!(speed.value, "priority");
    assert_ne!(speed.value, speed.default);
    assert_eq!(
        crate::integrated::set_values(&listed),
        values(&[("speed", "priority")])
    );
}

#[test]
fn a_thread_that_reports_a_tier_shows_it() {
    let mut settings = CodexSettings::new(&AgentValues::new());
    settings.read_models(&models());
    settings.started(&json!({ "serviceTier": "priority" }));
    assert_eq!(
        of(&settings.listed(Some("sol"), "Sol", true, None), "speed").value,
        "priority"
    );
}

#[test]
fn the_summary_reads_the_configuration() {
    let mut settings = CodexSettings::new(&AgentValues::new());
    settings.read_config(&json!({ "model_reasoning_summary": "concise" }));
    let listed = settings.listed(None, "Sol", true, None);
    let summary = of(&listed, "summary");
    assert_eq!(
        (summary.value.as_str(), summary.default.as_str()),
        ("concise", "auto")
    );
}

#[test]
fn web_search_resolves_as_codex_does() {
    let search = |config: Value| configured_search(&config);
    assert_eq!(
        search(json!({ "web_search": "disabled" })).as_deref(),
        Some("disabled")
    );
    assert_eq!(
        search(json!({ "features": { "web_search_request": true } })).as_deref(),
        Some("live")
    );
    assert_eq!(
        search(json!({ "features": { "web_search_indexed_default": true } })).as_deref(),
        Some("indexed")
    );
    assert_eq!(search(json!({})), None);
}

#[test]
fn live_search_under_full_access_is_its_default() {
    let mut settings = CodexSettings::new(&AgentValues::new());
    settings.started(&json!({}));
    let listed = settings.listed(None, "Sol", true, Some("full-access"));
    let search = of(&listed, "search");
    assert_eq!(
        (search.value.as_str(), search.default.as_str()),
        ("live", "live")
    );
    let listed = settings.listed(None, "Sol", true, Some("auto"));
    let search = of(&listed, "search");
    assert_eq!(
        (search.value.as_str(), search.default.as_str()),
        ("cached", "cached")
    );
}

#[test]
fn a_search_changed_after_the_start_applies_from_the_next() {
    let mut settings = CodexSettings::new(&values(&[("search", "live")]));
    settings.started(&json!({}));
    assert_eq!(
        of(&settings.listed(None, "Sol", true, None), "search").later,
        None
    );
    settings.choose("search", "disabled");
    let listed = settings.listed(None, "Sol", true, None);
    assert_eq!(of(&listed, "search").value, "disabled");
    assert!(of(&listed, "search").later.is_some());
    settings.choose("search", "live");
    assert_eq!(
        of(&settings.listed(None, "Sol", true, None), "search").later,
        None
    );
}

#[test]
fn a_terminal_session_is_given_what_was_chosen_as_configuration() {
    assert_eq!(
        super::config(&values(&[
            ("speed", "priority"),
            ("summary", "detailed"),
            ("search", "live"),
            ("other", "x"),
        ])),
        [
            "service_tier=\"priority\"",
            "model_reasoning_summary=\"detailed\"",
            "web_search=\"live\"",
        ]
    );
    // The standard speed is Codex's own, and what does not read is left out.
    assert!(super::config(&values(&[
        ("speed", "default"),
        ("summary", "verbose"),
        ("search", "everywhere")
    ]))
    .is_empty());
}
