use std::collections::HashMap;

use serde_json::json;

use super::*;
use crate::adapter::Registry;
use crate::scratch::Scratch;

const DAY: &str = "2026-12-10";

/// The keys of a harness that runs in Chord and in a terminal.
fn kestrel() -> Json {
    json!({
        "models": [{ "label": "Kestrel 2", "id": "kestrel-2" }],
        "id": "kestrel",
        "product": "Kestrel Code",
        "binary": "kestrel",
        "docs": "https://example.test/docs",
        "terminal": { "mode": ["--approval", "{mode}"], "model": ["--model", "{model}"], "resume": ["--resume", "{session}"], "new": [] },
        "conversation": { "protocol": "acp", "args": ["acp"], "env": { "KESTREL_NO_UPDATE": "1" } },
        "modes": [
            { "id": "ask", "label": "Ask", "standing": 1, "asks_first": true },
            { "id": "auto", "label": "Auto", "standing": 4 }
        ],
        "records": { "from": "acp" }
    })
}

fn listed(home: &Path) -> Vec<manifest::Listed> {
    manifest::list(home, &Registry::default(), &HashMap::new())
}

fn added(home: &Path, fields: &Json) -> Checked {
    let checked = check(home, &Registry::default(), fields, None, DAY).unwrap();
    write(home, &checked.file, &checked.text, &checked.hash, None).unwrap();
    checked
}

#[test]
fn the_keys_become_one_text_in_the_docs_order_that_the_loader_reads() {
    let text = render(&kestrel(), "# heading").unwrap();
    assert_eq!(
        text,
        r#"# heading
id = "kestrel"
product = "Kestrel Code"
binary = "kestrel"
docs = "https://example.test/docs"

[terminal]
new = []
resume = ["--resume", "{session}"]
model = ["--model", "{model}"]
mode = ["--approval", "{mode}"]

[conversation]
protocol = "acp"
args = ["acp"]
env = { KESTREL_NO_UPDATE = "1" }

[records]
from = "acp"

[[modes]]
id = "ask"
label = "Ask"
standing = 1
asks_first = true

[[modes]]
id = "auto"
label = "Auto"
standing = 4

[[models]]
id = "kestrel-2"
label = "Kestrel 2"
"#
    );
    let manifest = manifest::parse(&text, "kestrel").unwrap();
    assert_eq!(
        manifest.conversation_command().as_deref(),
        Some("kestrel acp")
    );
    assert_eq!(manifest.modes.len(), 2);
}

#[test]
fn a_null_or_a_key_the_loader_does_not_know_is_refused_in_its_words() {
    let home = Scratch::new("manifest-save-keys");
    let mut fields = kestrel();
    fields["install"] = Json::Null;
    let error = check(&home, &Registry::default(), &fields, None, DAY).unwrap_err();
    assert!(error.contains("`install` is null"), "{error}");

    let mut fields = kestrel();
    fields["on"] = json!(true);
    let error = check(&home, &Registry::default(), &fields, None, DAY).unwrap_err();
    let loader = manifest::parse(&render(&fields, "#").unwrap(), "kestrel").unwrap_err();
    assert_eq!(error, loader);

    let error = check(&home, &Registry::default(), &json!(["kestrel"]), None, DAY).unwrap_err();
    assert!(error.contains("an object of its keys"), "{error}");
    let error = check(&home, &Registry::default(), &kestrel(), None, "today").unwrap_err();
    assert!(error.contains("not a day"), "{error}");
}

#[test]
fn a_new_file_is_written_off_under_a_line_saying_an_agent_added_it() {
    let home = Scratch::new("manifest-save-new");
    let checked = added(&home, &kestrel());
    assert_eq!(checked.file, "kestrel.toml");
    assert_eq!(
        Path::new(&checked.path),
        manifest::folder(&home).join("kestrel.toml")
    );
    assert_eq!(
        checked.commands.conversation.as_deref(),
        Some("kestrel acp")
    );
    assert_eq!(
        checked.commands.resume.as_deref(),
        Some("kestrel --resume {session}")
    );
    assert!(checked.previous.is_none());
    let on_disk = std::fs::read_to_string(manifest::folder(&home).join("kestrel.toml")).unwrap();
    assert_eq!(on_disk, checked.text);
    assert!(on_disk.starts_with("# Added by an agent in Chord on 2026-12-10, allowed by you.\n"));
    let row = &listed(&home)[0];
    assert!(!row.on && !row.changed && row.error.is_none());
    assert_eq!(row.hash.as_deref(), Some(checked.hash.as_str()));
    assert!(manifest::switches(&home).on.is_empty());
}

#[test]
fn an_old_switch_for_the_id_is_cleared_so_the_same_bytes_do_not_come_back_on() {
    let home = Scratch::new("manifest-save-old-switch");
    let checked = check(&home, &Registry::default(), &kestrel(), None, DAY).unwrap();
    let mut switches = manifest::switches(&home);
    switches.on.insert("kestrel".into(), checked.hash.clone());
    manifest::save_switches(&home, &switches).unwrap();
    write(&home, &checked.file, &checked.text, &checked.hash, None).unwrap();
    assert!(!listed(&home)[0].on);
    assert!(manifest::switches(&home).on.is_empty());
}

#[test]
fn a_file_already_there_is_changed_only_when_the_call_names_it() {
    let home = Scratch::new("manifest-save-there");
    added(&home, &kestrel());
    let error = check(&home, &Registry::default(), &kestrel(), None, DAY).unwrap_err();
    assert!(error.starts_with("kestrel.toml is already in "), "{error}");
    assert!(error.contains("Name it in replaces"), "{error}");

    let error = check(
        &home,
        &Registry::default(),
        &kestrel(),
        Some("wren.toml"),
        DAY,
    )
    .unwrap_err();
    assert!(error.contains("a change keeps the file's id"), "{error}");

    let mut wren = kestrel();
    wren["id"] = json!("wren");
    let error = check(&home, &Registry::default(), &wren, Some("wren.toml"), DAY).unwrap_err();
    assert!(error.contains("nothing to change"), "{error}");

    let error = check(
        &home,
        &Registry::default(),
        &kestrel(),
        Some("kestrel.toml"),
        DAY,
    )
    .unwrap_err();
    assert_eq!(error, "Nothing to change: kestrel.toml is already so.");
}

#[test]
fn a_change_shows_the_old_file_and_goes_off_as_any_change_does() {
    let home = Scratch::new("manifest-save-change");
    let first = added(&home, &kestrel());
    manifest::set(
        &home,
        "kestrel.toml",
        true,
        Some(&first.hash),
        &manifest::tests::programs(&home),
    )
    .unwrap();
    assert!(listed(&home)[0].on);

    let mut fields = kestrel();
    fields["terminal"]["resume"] = json!(["--continue", "{session}"]);
    fields["terminal"]["mode"] = json!(["--mode", "{mode}"]);
    let checked = check(
        &home,
        &Registry::default(),
        &fields,
        Some("kestrel.toml"),
        "2026-12-11",
    )
    .unwrap();
    assert!(checked
        .text
        .starts_with("# Changed by an agent in Chord on 2026-12-11, allowed by you.\n"));
    let previous = checked.previous.clone().unwrap();
    assert_eq!(previous.text, first.text);
    assert_eq!(previous.hash, first.hash);
    assert!(previous.on);
    let before = previous.commands.unwrap();
    assert_eq!(before.resume.as_deref(), Some("kestrel --resume {session}"));
    assert_eq!(before.mode.as_deref(), Some("--approval {mode}"));
    assert_eq!(checked.commands.mode.as_deref(), Some("--mode {mode}"));
    assert_eq!(checked.commands.model, before.model);
    assert_eq!(
        checked.commands.resume.as_deref(),
        Some("kestrel --continue {session}")
    );

    write(
        &home,
        &checked.file,
        &checked.text,
        &checked.hash,
        Some(&previous.hash),
    )
    .unwrap();
    let row = &listed(&home)[0];
    assert!(!row.on && row.changed);
    assert_eq!(
        manifest::switches(&home).on.get("kestrel"),
        Some(&first.hash)
    );

    undo(&home, &checked.file, &checked.hash, Some(&previous.text)).unwrap();
    assert!(listed(&home)[0].on);
}

#[test]
fn a_change_back_to_the_bytes_a_switch_holds_clears_the_switch() {
    let home = Scratch::new("manifest-save-switched-bytes");
    let mut fields = kestrel();
    fields["terminal"]["resume"] = json!(["--continue", "{session}"]);
    added(&home, &kestrel());
    let checked = check(
        &home,
        &Registry::default(),
        &fields,
        Some("kestrel.toml"),
        DAY,
    )
    .unwrap();
    let mut switches = manifest::switches(&home);
    switches.on.insert("kestrel".into(), checked.hash.clone());
    manifest::save_switches(&home, &switches).unwrap();
    let previous = checked.previous.as_ref().unwrap().hash.clone();
    write(
        &home,
        &checked.file,
        &checked.text,
        &checked.hash,
        Some(&previous),
    )
    .unwrap();
    assert!(!listed(&home)[0].on);
}

#[test]
fn a_file_that_moved_since_it_was_checked_is_left_as_it_is() {
    let home = Scratch::new("manifest-save-moved");
    let checked = check(&home, &Registry::default(), &kestrel(), None, DAY).unwrap();
    let path = manifest::folder(&home).join("kestrel.toml");
    std::fs::create_dir_all(manifest::folder(&home)).unwrap();
    std::fs::write(&path, "mine").unwrap();
    let error = write(&home, &checked.file, &checked.text, &checked.hash, None).unwrap_err();
    assert!(error.contains("appeared in"), "{error}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");

    std::fs::remove_file(&path).unwrap();
    added(&home, &kestrel());
    let mut fields = kestrel();
    fields["product"] = json!("Kestrel");
    let change = check(
        &home,
        &Registry::default(),
        &fields,
        Some("kestrel.toml"),
        DAY,
    )
    .unwrap();
    std::fs::write(&path, "edited").unwrap();
    let previous = change.previous.as_ref().unwrap().hash.clone();
    let error = write(
        &home,
        &change.file,
        &change.text,
        &change.hash,
        Some(&previous),
    )
    .unwrap_err();
    assert_eq!(
        error,
        "kestrel.toml changed meanwhile. Nothing was written."
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited");
}

#[test]
fn only_the_text_that_was_checked_is_written() {
    let home = Scratch::new("manifest-save-hash");
    let checked = check(&home, &Registry::default(), &kestrel(), None, DAY).unwrap();
    let other = checked.text.replace("Kestrel Code", "Kestrel Pro");
    let error = write(&home, &checked.file, &other, &checked.hash, None).unwrap_err();
    assert!(error.contains("not the one that was checked"), "{error}");
    let error = write(&home, "../kestrel.toml", &checked.text, &checked.hash, None).unwrap_err();
    assert!(error.contains("not a manifest's file name"), "{error}");
    let error = write(&home, "wren.toml", &checked.text, &checked.hash, None).unwrap_err();
    assert!(error.contains("differs from the file's name"), "{error}");
    assert!(manifest::found(&home).is_empty());
}

#[test]
fn an_id_a_built_in_harness_has_is_refused() {
    let home = Scratch::new("manifest-save-taken");
    let mut codex = kestrel();
    codex["id"] = json!("codex");
    let error = check(&home, &Registry::default(), &codex, None, DAY).unwrap_err();
    assert!(error.contains("which is built in"), "{error}");
}

#[test]
fn a_manifest_over_the_largest_size_is_refused() {
    let home = Scratch::new("manifest-save-large");
    let mut fields = kestrel();
    fields["install"] = json!("x".repeat(70 * 1024));
    let error = check(&home, &Registry::default(), &fields, None, DAY).unwrap_err();
    assert!(error.contains("larger than 64 KB"), "{error}");
}

#[test]
fn undo_removes_an_added_file_only_while_it_is_as_written() {
    let home = Scratch::new("manifest-save-undo");
    let checked = added(&home, &kestrel());
    let path = manifest::folder(&home).join("kestrel.toml");
    std::fs::write(&path, "edited").unwrap();
    let error = undo(&home, &checked.file, &checked.hash, None).unwrap_err();
    assert!(error.contains("left as it is"), "{error}");
    assert!(path.exists());
    std::fs::write(&path, &checked.text).unwrap();
    undo(&home, &checked.file, &checked.hash, None).unwrap();
    assert!(!path.exists());
}

#[test]
fn undo_of_an_added_file_clears_a_switch_turned_on_meanwhile() {
    let home = Scratch::new("manifest-save-undo-switch");
    let checked = added(&home, &kestrel());
    manifest::set(
        &home,
        "kestrel.toml",
        true,
        Some(&checked.hash),
        &manifest::tests::programs(&home),
    )
    .unwrap();
    undo(&home, &checked.file, &checked.hash, None).unwrap();
    assert!(!manifest::switches(&home).on.contains_key("kestrel"));
}

/// The folder with `kestrel.toml` a link to a file outside it, which holds
/// `text`, and that file's path.
#[cfg(unix)]
fn linked(home: &Path, text: &str) -> std::path::PathBuf {
    let outside = home.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let target = outside.join("rcfile");
    std::fs::write(&target, text).unwrap();
    let dir = manifest::folder(home);
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&target, dir.join("kestrel.toml")).unwrap();
    target
}

#[cfg(unix)]
#[test]
fn a_link_in_the_folder_is_never_changed_or_written_through() {
    let home = Scratch::new("manifest-save-link");
    let target = linked(&home, "export SECRET=1\n");
    let error = check(
        &home,
        &Registry::default(),
        &kestrel(),
        Some("kestrel.toml"),
        DAY,
    )
    .unwrap_err();
    assert!(error.contains("is a link or not a plain file"), "{error}");
    let error = check(&home, &Registry::default(), &kestrel(), None, DAY).unwrap_err();
    assert!(error.contains("is already in"), "{error}");

    let text = render(&kestrel(), "# heading").unwrap();
    let hash = manifest::hash(text.as_bytes());
    let old = manifest::hash(b"export SECRET=1\n");
    let error = write(&home, "kestrel.toml", &text, &hash, Some(&old)).unwrap_err();
    assert!(error.contains("Nothing was written"), "{error}");
    let error = write(&home, "kestrel.toml", &text, &hash, None).unwrap_err();
    assert!(error.contains("Nothing was written"), "{error}");
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "export SECRET=1\n"
    );
}

#[cfg(unix)]
#[test]
fn undo_leaves_a_link_and_what_it_points_at_as_they_are() {
    let home = Scratch::new("manifest-save-undo-link");
    let text = render(&kestrel(), "# heading").unwrap();
    let target = linked(&home, &text);
    let hash = manifest::hash(text.as_bytes());
    let error = undo(&home, "kestrel.toml", &hash, Some("old text")).unwrap_err();
    assert!(error.contains("left as it is"), "{error}");
    let error = undo(&home, "kestrel.toml", &hash, None).unwrap_err();
    assert!(error.contains("left as it is"), "{error}");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), text);
    assert!(manifest::folder(&home)
        .join("kestrel.toml")
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());
}
