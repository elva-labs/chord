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
    assert_eq!(
        started_with(&settings),
        (json!({}), json!({ "web_search": "live" }))
    );
}

/// What a thread is started with: the request's own settings, and those of
/// the thread's configuration.
fn started_with(settings: &CodexSettings) -> (Value, Value) {
    let (mut params, mut config) = (json!({}), Map::new());
    settings.start(&mut params, &mut config);
    (params, Value::Object(config))
}

#[test]
fn a_default_chosen_is_sent_so_a_resumed_thread_leaves_the_earlier_one() {
    let mut settings = CodexSettings::new(&values(&[("speed", "default"), ("summary", "none")]));
    settings.read_models(&models());
    assert_eq!(
        started_with(&settings),
        (
            json!({ "serviceTier": "default" }),
            json!({ "model_reasoning_summary": "none" })
        )
    );
    let mut params = json!({});
    settings.put(&mut params, Some("sol"), true);
    assert_eq!(
        params,
        json!({ "serviceTier": "default", "summary": "none" })
    );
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
    // The configuration's is not a choice of the session's, so nothing
    // keeps Fast on once the configuration no longer has it.
    assert!(crate::integrated::chosen_values(&listed).is_empty());

    // The standard speed chosen over it is.
    settings.choose("speed", "default");
    let listed = settings.listed(Some("sol"), "Sol", true, None);
    let speed = of(&listed, "speed");
    assert_eq!(
        (speed.value.as_str(), speed.unchosen.as_str()),
        ("default", "priority")
    );
    assert_eq!(
        crate::integrated::chosen_values(&listed),
        values(&[("speed", "default")])
    );
}

#[test]
fn fast_comes_back_with_the_model_that_has_it() {
    let mut settings = CodexSettings::new(&values(&[("speed", "priority")]));
    settings.read_models(&models());
    for (model, tier, held) in [
        ("sol", "priority", false),
        ("terra", "default", true),
        ("sol", "priority", false),
    ] {
        let mut params = json!({});
        settings.put(&mut params, Some(model), true);
        assert_eq!(params["serviceTier"], tier);
        let listed = settings.listed(Some(model), model, true, None);
        assert_eq!(of(&listed, "speed").held.is_some(), held, "{model}");
    }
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
        ("concise", "none")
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
fn a_search_chosen_under_full_access_is_kept_as_chosen() {
    let mut settings = CodexSettings::new(&values(&[("search", "live")]));
    settings.started(&json!({}));
    let listed = settings.listed(None, "Sol", true, Some("full-access"));
    let search = of(&listed, "search");
    assert_eq!(search.value, search.default);
    assert_eq!(search.chosen.as_deref(), Some("live"));
    // Cached runs as live there too, so nothing waits for the next start.
    settings.choose("search", "cached");
    let full = settings.listed(None, "Sol", true, Some("full-access"));
    assert_eq!(of(&full, "search").later, None);
    let auto = settings.listed(None, "Sol", true, Some("auto"));
    assert!(of(&auto, "search").later.is_some());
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
    assert_eq!(
        of(&listed, "search").later.as_deref(),
        Some("Applies from the session's next start, Live until then")
    );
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
    // The standard speed stands above a configuration that says Fast, and
    // what does not read is left out.
    assert_eq!(
        super::config(&values(&[
            ("speed", "default"),
            ("summary", "verbose"),
            ("search", "everywhere")
        ])),
        ["service_tier=\"default\""]
    );
}
