use std::collections::HashMap;

use super::*;
use crate::scratch::Scratch;

/// A manifest that fills in every part a manifest can.
pub(crate) const FULL: &str = r#"
id = "kestrel"
product = "Kestrel Code"
name = "Kestrel"
binary = "kestrel"
oldest = "0.9.0"
dir_var = "KESTREL_HOME"
default_dir = ".kestrel"
install = "curl -fsSL https://example.test/install.sh | sh"
docs = "https://example.test/docs"
efforts = ["low", "high"]

[sign_in]
terminal = "kestrel login"
page = "a Kestrel sign-in page"

[terminal]
new = []
resume = ["--resume", "{session}"]
model = ["--model", "{model}"]
effort = ["--effort={effort}"]
mode = ["--permission-mode", "{mode}"]
prompt = ["{prompt}"]

[conversation]
protocol = "acp"
args = ["agent", "stdio"]
busy = "steers"
compact = "/compact"
reads_only_mode = "plan"
env = { KESTREL_HOOKS = "0" }

[[modes]]
id = "default"
label = "Default"
standing = 1
asks_first = true

[[modes]]
id = "accept-edits"
label = "Accept edits"
standing = 2

[[modes]]
id = "plan"
label = "Plan"
standing = 0

[[models]]
id = "kestrel-large"
label = "Kestrel Large"

[hooks]
shape = "claude"
file = ".kestrel/hooks/chord.json"
events = { prompt = "UserPromptSubmit", stop = "Stop", failed = "StopFailure", asks = "PermissionAsked" }

[records]
from = "acp"

[limits]
from = "none"
"#;

/// A manifest of a harness that runs only in a terminal.
pub(crate) const TERMINAL_ONLY: &str = r#"
id = "wren"
product = "Wren CLI"
binary = "wren"
docs = "https://example.test/wren"

[terminal]
new = ["--session", "{session}"]
resume = ["--resume", "{session}"]
"#;

fn error(text: &str, stem: &str) -> String {
    parse(text, stem).unwrap_err()
}

#[test]
fn a_full_manifest_describes_every_part_it_fills_in() {
    let manifest = parse(FULL, "kestrel").unwrap();
    let described = manifest.describe();
    assert_eq!(described.id, "kestrel");
    assert_eq!(described.product, "Kestrel Code");
    assert_eq!(described.setup.oldest, Some((0, 9, 0)));
    assert_eq!(described.sign_in.terminal, "kestrel login");
    assert_eq!(described.sign_in.page, "a Kestrel sign-in page");
    let caps = described.caps;
    assert!(caps.integrated && caps.acp && caps.resumable && caps.titles);
    assert!(caps.mints_own_id, "a conversation mints its own ids");
    assert_eq!(caps.heard, !cfg!(windows));
    assert!(caps.compacts_when_asked && caps.terminal_effort && caps.commands);
    assert_eq!(caps.send_now, SendNow::Steers);
    assert!(!caps.lists_models && !caps.goes_back && !caps.carries);
    let modes: Vec<(&str, bool)> = described
        .modes
        .iter()
        .map(|mode| (mode.id.as_ref(), mode.kept))
        .collect();
    assert_eq!(
        modes,
        [("default", true), ("accept-edits", true), ("plan", false)]
    );
    assert_eq!(
        manifest.conversation_command().as_deref(),
        Some("kestrel agent stdio")
    );
    assert_eq!(
        manifest.resume_command().as_deref(),
        Some("kestrel --resume {session}")
    );
}

#[test]
fn a_terminal_only_manifest_takes_the_id_chord_chooses_and_is_not_heard() {
    let manifest = parse(TERMINAL_ONLY, "wren").unwrap();
    let described = manifest.describe();
    assert_eq!(
        described.name, "Wren CLI",
        "the name defaults to the product"
    );
    assert_eq!(described.default_dir, ".wren");
    let caps = described.caps;
    assert!(!caps.integrated && !caps.acp && !caps.heard && !caps.mints_own_id);
    assert!(caps.resumable);
    assert_eq!(
        described
            .modes
            .iter()
            .map(|mode| mode.id.as_ref())
            .collect::<Vec<_>>(),
        ["default"]
    );
    assert_eq!(manifest.terminal_command(), "wren --session {session}");
}

#[test]
fn a_manifest_that_does_not_read_says_what_is_wrong() {
    let cases: &[(&str, &str, &str)] = &[
        ("id = \"wren\n", "wren", "not valid TOML on line 1"),
        (TERMINAL_ONLY, "other", "differs from the file's name"),
        (&TERMINAL_ONLY.replace("\"wren\"\nproduct", "\"Wren\"\nproduct"), "Wren", "is not lowercase"),
        (&format!("{TERMINAL_ONLY}\ncolour = \"red\""), "wren", "colour is not a key Chord knows"),
        (&TERMINAL_ONLY.replace("binary = \"wren\"", "binary = \"/bin/wren\""), "wren", "is not a program's name"),
        (&TERMINAL_ONLY.replace("docs = ", "x_docs = "), "wren", "x_docs is not a key"),
        (&TERMINAL_ONLY.replace("[terminal]\nnew = [\"--session\", \"{session}\"]\nresume = [\"--resume\", \"{session}\"]", ""), "wren", "[terminal] is missing"),
        (&TERMINAL_ONLY.replace("\"--resume\", \"{session}\"", "\"--resume\""), "wren", "terminal.resume does not name {session}"),
        (&TERMINAL_ONLY.replace("\"--session\", \"{session}\"", "\"--model\", \"{model}\""), "wren", "terminal.new names {model}"),
        (&FULL.replace("protocol = \"acp\"", "protocol = \"app-server\""), "kestrel", "\"app-server\" is not one Chord speaks"),
        (&FULL.replace("shape = \"claude\"", "shape = \"codex\""), "kestrel", "hooks.shape \"codex\""),
        (&FULL.replace("from = \"acp\"", "from = \"files\""), "kestrel", "records.from \"files\""),
        (&FULL.replace("from = \"none\"", "from = \"usage\""), "kestrel", "limits.from \"usage\""),
        (&FULL.replace("new = []", "new = [\"-s\", \"{session}\"]"), "kestrel", "mints its own ids"),
        (&FULL.replace("reads_only_mode = \"plan\"", "reads_only_mode = \"look\""), "kestrel", "\"look\" is not among the modes"),
        (&FULL.replace("standing = 2", "standing = 7"), "kestrel", "standing 7 is not from 0 to 5"),
        (&FULL.replace("asks_first = true", "asks_first = false"), "kestrel", "0 modes say asks_first"),
        (&FULL.replace("mode = [\"--permission-mode\", \"{mode}\"]\n", ""), "kestrel", "terminal.mode is missing"),
        (&FULL.replace("model = [\"--model\", \"{model}\"]\n", ""), "kestrel", "terminal.model is missing"),
        (&FULL.replace("efforts = [\"low\", \"high\"]", ""), "kestrel", "efforts lists none"),
        (&FULL.replace(".kestrel/hooks/chord.json", "../chord.json"), "kestrel", "is not a path inside a project"),
        (&FULL.replace("[conversation]\nprotocol = \"acp\"\nargs = [\"agent\", \"stdio\"]\nbusy = \"steers\"\ncompact = \"/compact\"\nreads_only_mode = \"plan\"\nenv = { KESTREL_HOOKS = \"0\" }\n", ""), "kestrel", "needs a [conversation]"),
        (&FULL.replace("events = {", "trust = \"own\"\nevents = {"), "kestrel", "hooks.trust \"own\""),
        (&FULL.replace("oldest = \"0.9.0\"", "oldest = \"soon\""), "kestrel", "is not a version"),
        (&FULL.replace("KESTREL_HOME\"\n", "HOME\"\n"), "kestrel", "moves the whole home"),
    ];
    for (text, stem, expected) in cases {
        let said = error(text, stem);
        assert!(said.contains(expected), "{expected:?} not in {said:?}");
    }
}

fn write(home: &Path, file: &str, text: &str) {
    let dir = folder(home);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(file), text).unwrap();
}

#[test]
fn a_manifest_is_off_until_turned_on_and_off_again_once_its_file_changes() {
    let home = Scratch::new("manifest-switches");
    write(&home, "wren.toml", TERMINAL_ONLY);
    assert!(turned_on(&home).is_empty(), "a new file is off");

    set(&home, "wren.toml", true).unwrap();
    let on = turned_on(&home);
    assert_eq!(on.len(), 1);
    assert_eq!(on[0].0, "wren.toml");
    assert!(
        !folder(&home).join(SWITCHES).exists() && crate::home::dir(&home).join(SWITCHES).is_file(),
        "the switches live outside the manifests' folder"
    );

    // The same id in other bytes, as a file arriving from elsewhere would
    // be, is off.
    write(
        &home,
        "wren.toml",
        &TERMINAL_ONLY.replace("Wren CLI", "Wren"),
    );
    assert!(turned_on(&home).is_empty());
    let registry = crate::adapter::Registry::default();
    let listed = list(&home, &registry, &HashMap::new());
    assert!(listed[0].changed && !listed[0].on && !listed[0].running);

    set(&home, "wren.toml", true).unwrap();
    assert_eq!(turned_on(&home).len(), 1);
    set(&home, "wren.toml", false).unwrap();
    assert!(turned_on(&home).is_empty());
}

#[test]
fn a_file_that_does_not_read_cannot_be_turned_on_and_is_listed_with_why() {
    let home = Scratch::new("manifest-broken");
    write(&home, "broken.toml", "id = ");
    write(&home, "notes.txt", "not a manifest");
    let said = set(&home, "broken.toml", true).unwrap_err();
    assert!(
        said.starts_with("broken.toml cannot be turned on: not valid TOML"),
        "{said}"
    );
    assert!(set(&home, "../broken.toml", true).is_err());
    let listed = list(&home, &crate::adapter::Registry::default(), &HashMap::new());
    assert_eq!(listed.len(), 1, "only .toml files are manifests");
    assert!(listed[0]
        .error
        .as_deref()
        .unwrap()
        .starts_with("not valid TOML"));
    assert!(listed[0].id.is_none() && !listed[0].on);
}

#[test]
fn an_id_a_built_in_or_another_file_has_adds_no_harness() {
    let home = Scratch::new("manifest-taken");
    let codex = TERMINAL_ONLY.replace("\"wren\"", "\"codex\"");
    write(&home, "codex.toml", &codex);
    set(&home, "codex.toml", true).unwrap();
    let registry = crate::adapter::Registry::with_manifests(Some(&home));
    assert_eq!(
        registry.agent_ids().len(),
        crate::adapter::Registry::default().agent_ids().len()
    );
    assert!(registry.adapter_for("codex").unwrap().source().is_none());
    let listed = list(&home, &registry, &HashMap::new());
    assert!(listed[0]
        .error
        .as_deref()
        .unwrap()
        .contains("which is built in"));
    assert!(!listed[0].running);
}

#[test]
fn a_registry_offers_a_turned_on_manifest_after_the_built_in_harnesses() {
    let home = Scratch::new("manifest-registry");
    write(&home, "wren.toml", TERMINAL_ONLY);
    write(&home, "kestrel.toml", FULL);
    set(&home, "wren.toml", true).unwrap();
    let registry = crate::adapter::Registry::with_manifests(Some(&home));
    let ids = registry.agent_ids();
    assert_eq!(ids.last(), Some(&"wren"));
    assert!(
        !ids.contains(&"kestrel"),
        "an off manifest is offered nowhere"
    );
    assert_eq!(
        registry.adapter_for("wren").unwrap().source(),
        Some("wren.toml")
    );
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    crate::executable::write(bin.join("wren"), "#!/bin/sh\n").unwrap();
    let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
    let listed = list(&home, &registry, &vars);
    let wren = listed
        .iter()
        .find(|listed| listed.file == "wren.toml")
        .unwrap();
    assert!(wren.on && wren.running && wren.error.is_none());
    assert!(wren.found.is_some());
    let kestrel = listed
        .iter()
        .find(|listed| listed.file == "kestrel.toml")
        .unwrap();
    assert!(!kestrel.on && !kestrel.running && kestrel.found.is_none());
    assert_eq!(kestrel.conversation.as_deref(), Some("kestrel agent stdio"));
}
