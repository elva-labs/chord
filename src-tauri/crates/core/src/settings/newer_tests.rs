//! A settings file a newer version wrote, read and saved here, and one the
//! last releases wrote. Every file is made up.

use serde_json::json;

use super::*;
use crate::events::testing::Recorder;
use crate::scratch::Scratch;

fn store_with(name: &str, file: &Value) -> (Scratch, Store) {
    let home = Scratch::new(&format!("settings-newer-{name}"));
    let store = Store::new(&home, Arc::new(Recorder::default()));
    std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
    std::fs::write(store.path(), file.to_string()).unwrap();
    (home, store)
}

fn file_of(store: &Store) -> Value {
    serde_json::from_str(&std::fs::read_to_string(store.path()).unwrap()).unwrap()
}

/// A file with a key this version does not know in each place a later one
/// could add one.
fn from_a_newer_version() -> Value {
    json!({
        "weather": { "city": "Delft", "units": ["c", null, 1.5] },
        "keys": {
            "find": { "key": "f", "shift": true, "alt": false, "when": "editor" },
            "jump": {
                "first": { "key": "k", "shift": false, "alt": false, "side": "left" },
                "then": { "key": "j", "shift": false, "alt": false, "hold": 200 },
                "repeat": null
            }
        },
        "hooks": {
            "everywhere": false,
            "overrides": { "/looms": true },
            "quiet": { "from": 22, "to": 7 }
        },
        "accounts": {
            "list": {
                "Day": {
                    "directories": { "claude-code": "~/.claude-day" },
                    "colour": "#4a7",
                    "limits": { "weekly": [1, 2] }
                },
                "Night": { "directories": { "codex": "~/.codex-night" }, "colour": "#124" }
            },
            "everywhere": "Day",
            "overrides": { "/looms": "Night" },
            "groups": [{ "name": "Shifts", "of": ["Day", "Night"] }]
        },
        "workflows": { "list": [], "default": null, "overrides": {}, "pinned": ["Direct"] },
        "agents": [
            { "title": "Weaver", "description": "Weaves.", "voice": { "pitch": 2 } }
        ],
        "teams": [
            { "name": "Looms", "members": [{ "agent": "Weaver", "desk": 4 }], "gates": [], "startOnly": false, "motto": "Warp" }
        ],
        "lastChosen": { "claude-code": { "model": "opus", "speed": "fast" } }
    })
}

/// Where the file holds each key this version does not know.
const UNKNOWN: &[&str] = &[
    "/weather",
    "/keys/find/when",
    "/keys/jump/first/side",
    "/keys/jump/then/hold",
    "/keys/jump/repeat",
    "/hooks/quiet",
    "/accounts/list/Day/colour",
    "/accounts/list/Day/limits",
    "/accounts/list/Night/colour",
    "/accounts/groups",
    "/workflows/pinned",
    "/agents/0/voice",
    "/teams/0/motto",
    "/teams/0/members/0/desk",
    "/lastChosen/claude-code/speed",
];

/// The places whose key the file no longer holds as it was.
fn lost(before: &Value, after: &Value) -> Vec<&'static str> {
    UNKNOWN
        .iter()
        .copied()
        .filter(|place| {
            before.pointer(place).unwrap() != after.pointer(place).unwrap_or(&json!("gone"))
        })
        .collect()
}

#[test]
fn a_save_keeps_every_key_a_newer_version_wrote() {
    let newer = from_a_newer_version();
    let (_home, store) = store_with("save", &newer);
    store.set(&json!({ "appearance": "dark" })).unwrap();
    let file = file_of(&store);
    assert_eq!(lost(&newer, &file), [""; 0]);
    assert_eq!(file["appearance"], "dark");
    // Saved again and again, it stays so.
    store.set(&json!({ "chime": true })).unwrap();
    assert_eq!(lost(&newer, &file_of(&store)), [""; 0]);
}

#[test]
fn a_window_that_sends_the_tables_back_keeps_the_keys_it_was_not_sent() {
    let newer = from_a_newer_version();
    let (_home, store) = store_with("tables", &newer);
    let held = serde_json::to_value(store.load().settings).unwrap();
    let mut accounts = held["accounts"].clone();
    accounts["list"]["Day"]["directories"]["codex"] = json!("~/.codex-day");
    accounts["everywhere"] = json!("Night");
    let mut keys = held["keys"].clone();
    keys["find"] = json!({ "key": "g", "shift": false, "alt": true });
    store
        .set(&json!({
            "accounts": accounts,
            "keys": keys,
            "hooks": { "everywhere": true, "overrides": {} },
            "workflows": { "list": [], "default": null, "overrides": { "/looms": null } },
            "agents": held["agents"],
            "teams": held["teams"],
            "lastChosen": { "claude-code": { "effort": "high" } }
        }))
        .unwrap();
    let file = file_of(&store);
    assert_eq!(lost(&newer, &file), [""; 0]);
    assert_eq!(file["accounts"]["list"]["Day"]["codex"], "~/.codex-day");
    assert_eq!(file["accounts"]["everywhere"], "Night");
    assert_eq!(file["keys"]["find"]["key"], "g");
    assert_eq!(file["hooks"]["overrides"], json!({}));
    // What this version knows and the change leaves out is gone.
    assert_eq!(
        file["lastChosen"]["claude-code"],
        json!({ "effort": "high", "speed": "fast" })
    );
}

#[test]
fn an_entry_taken_away_goes_whole() {
    let (_home, store) = store_with("taken-away", &from_a_newer_version());
    store
        .set(&json!({
            "accounts": { "list": { "Night": { "directories": { "codex": "~/.codex-night" } } } },
            "keys": { "find": { "key": "f", "shift": true, "alt": false } },
            "agents": [],
            "teams": [],
            "lastChosen": {}
        }))
        .unwrap();
    let file = file_of(&store);
    assert!(file["accounts"]["list"].get("Day").is_none(), "{file}");
    assert_eq!(file["accounts"]["list"]["Night"]["colour"], "#124");
    assert!(file["keys"].get("jump").is_none(), "{file}");
    assert_eq!(file["keys"]["find"]["when"], "editor");
    assert_eq!(file["agents"], json!([]));
    assert_eq!(file["teams"], json!([]));
    assert_eq!(file["lastChosen"], json!({}));
    // An account made again under the name starts with nothing of the old.
    let day = json!({ "directories": { "claude-code": "~/.claude-new" } });
    store
        .set(&json!({ "accounts": { "list": { "Day": day } } }))
        .unwrap();
    assert!(file_of(&store)["accounts"]["list"]["Day"]
        .get("colour")
        .is_none());
}

#[test]
fn a_save_goes_through_with_the_file_open_elsewhere() {
    let newer = from_a_newer_version();
    let (_home, store) = store_with("open", &newer);
    let held = std::fs::File::open(store.path()).unwrap();
    store.set(&json!({ "appearance": "dark" })).unwrap();
    drop(held);
    let file = file_of(&store);
    assert_eq!(file["appearance"], "dark");
    assert_eq!(lost(&newer, &file), [""; 0]);
}

#[test]
fn a_window_gets_account_metadata_for_renames_and_keeps_other_unknowns_local() {
    let (_home, store) = store_with("sent", &from_a_newer_version());
    let sent = serde_json::to_string(&store.set(&json!({ "chime": true })).unwrap()).unwrap();
    for key in ["quiet", "groups", "pinned", "side", "hold", "when", "speed"] {
        assert!(!sent.contains(&format!("\"{key}\"")), "{key} in {sent}");
    }
}

#[test]
fn a_hand_over_after_the_file_went_missing_keeps_what_the_window_was_not_sent() {
    let newer = from_a_newer_version();
    let (_home, store) = store_with("hand-over", &newer);
    let held = serde_json::to_value(store.load().settings).unwrap();
    std::fs::remove_file(store.path()).unwrap();
    assert!(store.hand_over(&held).unwrap().stored);
    assert_eq!(lost(&newer, &file_of(&store)), [""; 0]);
}

#[test]
fn a_directories_table_that_does_not_read_costs_its_account_alone() {
    for directories in [
        json!(7),
        json!("~/.a"),
        json!(["~/.a"]),
        json!({ "codex": { "path": "~/.c" } }),
    ] {
        let bad = json!({ "directories": directories, "colour": "#4a7" });
        let (_home, store) = store_with(
            "directories",
            &json!({
                "palette": "rose",
                "accounts": {
                    "list": { "Bad": bad, "Good": { "directories": { "codex": "~/.codex-good" } } },
                    "everywhere": "Good"
                }
            }),
        );
        let stored = store.load();
        assert!(!stored.unreadable, "{bad}");
        assert_eq!(stored.settings.palette, "rose");
        assert_eq!(stored.settings.accounts.everywhere.as_deref(), Some("Good"));
        assert_eq!(
            stored.settings.accounts.list.keys().collect::<Vec<_>>(),
            ["Good"]
        );
        store.set(&json!({ "chime": true })).unwrap();
        assert_eq!(file_of(&store)["accounts"]["list"]["Bad"], bad);
    }
}

#[test]
fn a_harness_s_choices_that_do_not_read_cost_that_harness_alone() {
    let later = json!({ "model": "gemma", "mode": "sideways" });
    let (_home, store) = store_with(
        "last-chosen",
        &json!({ "lastChosen": { "claude-code": { "model": "opus" }, "later": later } }),
    );
    let read = store.load().settings;
    assert_eq!(read.last_chosen.keys().collect::<Vec<_>>(), ["claude-code"]);
    assert_eq!(read.unread_entries.len(), 1);
    assert_eq!(read.unread_entries[0].name, "later");
    // Choosing a model for another harness leaves it as written.
    store
        .set(&json!({ "lastChosen": { "claude-code": { "model": "sonnet" } } }))
        .unwrap();
    let file = file_of(&store);
    assert_eq!(
        file["lastChosen"],
        json!({ "claude-code": { "model": "sonnet" }, "later": later })
    );
    store
        .set(&json!({ "lastChosen": { "later": { "model": "gemma" } } }))
        .unwrap();
    assert_eq!(
        file_of(&store)["lastChosen"],
        json!({ "later": { "model": "gemma" } })
    );
}

#[test]
fn a_harness_not_known_here_costs_no_other_its_place_among_the_integrated() {
    let (_home, store) = store_with(
        "integrated",
        &json!({ "integrated": ["claude-code", "later", "codex"] }),
    );
    let read = store.load().settings;
    assert_eq!(read.integrated, ["claude-code", "codex"]);
    assert_eq!(read.unread_entries.len(), 1);
    assert_eq!(read.unread_entries[0].name, "later");
    store.set(&json!({ "chime": true })).unwrap();
    assert_eq!(
        file_of(&store)["integrated"],
        json!(["claude-code", "later", "codex"])
    );
    store.set(&json!({ "integrated": ["codex"] })).unwrap();
    assert_eq!(file_of(&store)["integrated"], json!(["codex", "later"]));
}

/// A file beta 22 wrote, as beta 20 and beta 21 write it too, with
/// something for every setting. It reads as it did there, nothing is set
/// aside, and a save that changes nothing writes the same file.
#[test]
fn a_file_the_last_releases_wrote_reads_and_writes_as_it_did_there() {
    let text = include_str!("../../fixtures/settings/beta-22.json");
    let (_home, store) = store_with("beta-22", &json!({}));
    std::fs::write(store.path(), text).unwrap();
    let read = store.load().settings;
    assert_eq!(
        serde_json::to_value(&read).unwrap(),
        serde_json::from_str::<Value>(include_str!("../../fixtures/settings/beta-22-read.json"))
            .unwrap()
    );
    assert!(read.unread_entries.is_empty(), "{:?}", read.unread_entries);
    store.set(&json!({})).unwrap();
    assert_eq!(std::fs::read_to_string(store.path()).unwrap(), text);
}

#[test]
fn beta27_round_trip_keeps_the_same_accounts_and_global_choice() {
    let fixture: Value = serde_json::from_str(
        include_str!("../../fixtures/accounts/beta27-settings.txt")
            .split_once("\n\n")
            .unwrap()
            .1,
    )
    .unwrap();
    let mut previous = None;
    for key in ["written", "beta27"] {
        let (_home, store) = store_with("beta27-own", &fixture[key]);
        let read = store.load().settings.accounts;
        assert_eq!(read.everywhere.as_deref(), Some("Work"));
        assert!(read.list["Work"].directories.0.contains_key("codex"));
        assert_eq!(read.list["Work"].directories.of("codex"), None);
        if let Some(previous) = &previous {
            assert_eq!(&read, previous);
        }
        previous = Some(read);
        store.set(&json!({})).unwrap();
        let rewritten = file_of(&store);
        assert_eq!(rewritten["accounts"], fixture["written"]["accounts"]);
        assert_eq!(rewritten["future"], fixture["written"]["future"]);
    }
}

#[test]
fn a_saved_account_needs_a_nondefault_login_and_keeps_unknown_metadata() {
    let (_home, store) = store_with("own-validation", &json!({}));
    assert!(store
        .set(&json!({"accounts":{"list":{"Work":{"directories":{},"own":["codex"]}}}}))
        .unwrap_err()
        .contains("at least one login"));
    store.set(&json!({"accounts":{"list":{"Work":{"directories":{"claude-code":"~/.claude-work"},"own":["codex"],"future":{"keep":true}}},"everywhere":"Work"}})).unwrap();
    let mut renamed = serde_json::to_value(store.load().settings.accounts).unwrap();
    renamed["list"]["Team"] = renamed["list"]["Work"].clone();
    renamed["list"].as_object_mut().unwrap().remove("Work");
    renamed["everywhere"] = json!("Team");
    store.set(&json!({"accounts":renamed})).unwrap();
    assert_eq!(
        file_of(&store)["accounts"]["list"]["Team"]["future"],
        json!({"keep":true})
    );
    assert_eq!(
        store.load().settings.accounts.everywhere.as_deref(),
        Some("Team")
    );
}

#[test]
fn conversation_policy_survives_window_and_previous_version_table_replacements() {
    use crate::conversation_policy::Policy;
    let (_home, store) = store_with(
        "policies",
        &json!({"lastChosen":{
            "added":{"conversationPolicy":"auto"},
            "future":{"model":"a","conversationPolicy":"futureMode"}
        }}),
    );
    store
        .set(&json!({"lastChosen":{"codex":{"model":"b"},"future":{"model":"c"}}}))
        .unwrap();
    let written = file_of(&store);
    assert_eq!(written["lastChosen"]["added"]["conversationPolicy"], "auto");
    assert_eq!(
        written["lastChosen"]["future"]["conversationPolicy"],
        "futureMode"
    );
    assert_eq!(store.load().settings.last_chosen["future"].policy(), None);
    // A previous core puts unknown top-level fields back even when the
    // native picker drops both harnesses.
    let mut earlier = Settings::default();
    unused(
        &mut earlier.unread_entries,
        "conversationPolicies",
        "",
        "",
        "unknown setting".into(),
        &written["conversationPolicies"],
    );
    let next = test_apply(&earlier, &json!({"lastChosen":{"codex":{"model":"d"}}})).unwrap();
    std::fs::write(store.path(), render(&next)).unwrap();
    store
        .remember_policy("another", Policy::AcceptEdits)
        .unwrap();
    let choices = store.load().settings.last_chosen;
    assert_eq!(choices["added"].policy(), Some(Policy::Auto));
    assert_eq!(choices["codex"].model.as_deref(), Some("d"));
    assert_eq!(
        file_of(&store)["lastChosen"]["future"]["conversationPolicy"],
        "futureMode"
    );
}
