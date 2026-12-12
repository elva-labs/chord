use super::*;
use crate::manifest::tests::TERMINAL_ONLY;
use crate::scratch::Scratch;

fn put(home: &Path, file: &str, bytes: &[u8]) {
    let folder = manifest::folder(home);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(file), bytes).unwrap();
}

#[test]
fn reads_each_file_named_by_an_id_and_sends_only_those_that_read() {
    let home = Scratch::new("manifest-sync-read");
    assert_eq!(read(&home), Some(Harnesses::default()), "no folder");
    let mut bom = "\u{feff}".as_bytes().to_vec();
    bom.extend_from_slice(TERMINAL_ONLY.as_bytes());
    put(&home, "wren.toml", &bom);
    put(&home, "kestrel.toml", b"id = ");
    put(&home, "Upper.toml", TERMINAL_ONLY.as_bytes());
    put(&home, "notes.txt", b"x");
    let read = read(&home).unwrap();
    assert!(read.folder);
    let ids: Vec<&String> = read.files.keys().collect();
    assert_eq!(ids, ["kestrel", "wren"]);
    assert_eq!(
        read.files["wren"].text.as_deref(),
        Some(TERMINAL_ONLY),
        "no byte order mark"
    );
    assert_eq!(read.files["wren"].hash, Some(manifest::hash(&bom)));
    assert_eq!(
        read.files["kestrel"].text, None,
        "a file that does not read"
    );
    assert!(read.files["kestrel"].hash.is_some());
}

#[test]
fn writes_only_over_the_bytes_it_read_and_never_a_switch() {
    let home = Scratch::new("manifest-sync-write");
    write(&home, "wren", Some(TERMINAL_ONLY), None).unwrap();
    let path = manifest::folder(&home).join("wren.toml");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), TERMINAL_ONLY);
    assert_eq!(
        write(&home, "wren", Some("id = \"wren\""), None),
        Err(manifest::CHANGED.to_string()),
        "a file that came meanwhile"
    );
    let was = manifest::hash(TERMINAL_ONLY.as_bytes());
    assert_eq!(
        write(&home, "wren", Some("x"), Some("0")),
        Err(manifest::CHANGED.to_string())
    );
    write(&home, "wren", Some("x"), Some(&was)).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "x");
    assert!(!crate::home::dir(&home).join(manifest::SWITCHES).exists());
    for id in ["../evil", "a/b", "con", "Wren", ""] {
        assert!(write(&home, id, Some("x"), None).is_err(), "{id}");
    }
    let large = "x".repeat(manifest::LARGEST as usize + 1);
    assert!(write(&home, "big", Some(&large), None).is_err());
    assert!(!manifest::folder(&home).join("big.toml").exists());
}

#[test]
fn a_removal_deletes_the_file_and_its_switch() {
    let home = Scratch::new("manifest-sync-remove");
    write(&home, "wren", Some(TERMINAL_ONLY), None).unwrap();
    let hash = manifest::hash(TERMINAL_ONLY.as_bytes());
    let mut switches = manifest::switches(&home);
    switches.on.insert("wren".into(), hash.clone());
    manifest::save_switches(&home, &switches).unwrap();
    assert_eq!(
        write(&home, "wren", None, None),
        Err(manifest::CHANGED.to_string())
    );
    write(&home, "wren", None, Some(&hash)).unwrap();
    assert!(!manifest::folder(&home).join("wren.toml").exists());
    assert!(manifest::switches(&home).on.is_empty());
}

#[test]
fn a_switch_for_the_bytes_that_arrive_is_dropped_first() {
    let home = Scratch::new("manifest-sync-stale-switch");
    let hash = manifest::hash(TERMINAL_ONLY.as_bytes());
    let mut switches = manifest::switches(&home);
    switches.on.insert("wren".into(), hash.clone());
    switches.on.insert("kestrel".into(), "1".into());
    manifest::save_switches(&home, &switches).unwrap();
    write(&home, "wren", Some(TERMINAL_ONLY), None).unwrap();
    let left = manifest::switches(&home);
    assert_eq!(left.on.get("wren"), None, "what arrives is never on");
    assert_eq!(left.on.get("kestrel").map(String::as_str), Some("1"));
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_listed_is_not_read_as_empty() {
    use std::os::unix::fs::PermissionsExt;
    let home = Scratch::new("manifest-sync-unreadable");
    put(&home, "wren.toml", TERMINAL_ONLY.as_bytes());
    let folder = manifest::folder(&home);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
    let listed = std::fs::read_dir(&folder).is_ok();
    let read = read(&home);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    // One who may read anything, such as root, lists it still.
    if !listed {
        assert_eq!(read, None);
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_the_folder_is_never_written_through() {
    let home = Scratch::new("manifest-sync-link");
    let outside = home.join("outside.toml");
    std::fs::write(&outside, TERMINAL_ONLY).unwrap();
    std::fs::create_dir_all(manifest::folder(&home)).unwrap();
    std::os::unix::fs::symlink(&outside, manifest::folder(&home).join("wren.toml")).unwrap();
    let hash = manifest::hash(TERMINAL_ONLY.as_bytes());
    assert!(write(&home, "wren", Some("x"), Some(&hash)).is_err());
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), TERMINAL_ONLY);
}
