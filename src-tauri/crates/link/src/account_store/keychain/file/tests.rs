use std::os::unix::fs::symlink;

use super::*;
use crate::account_crypto::wire::Id;
use crate::account_store::{AccountStore, Tokens};
use crate::scratch::Scratch;

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o777
}

#[test]
fn items_are_kept_in_private_files_and_replaced_whole() {
    let scratch = Scratch::new("file-keychain");
    let folder = scratch.path().join("app").join("remote").join("account");
    let keychain = FileKeychain::new(&folder).unwrap();
    assert_eq!(mode(&folder), 0o700);

    assert_eq!(keychain.get("index").unwrap(), None);
    keychain.set("index", b"first").unwrap();
    keychain.set("index", b"second").unwrap();
    assert_eq!(
        keychain.get("index").unwrap().unwrap().as_slice(),
        b"second"
    );
    assert_eq!(mode(&folder.join("index")), 0o600);

    // Only the item's own file is left: no file being written stays behind.
    let names: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["index"]);

    keychain.delete("index").unwrap();
    keychain.delete("index").unwrap();
    assert_eq!(keychain.get("index").unwrap(), None);
}

#[test]
fn names_stay_inside_the_folder() {
    let scratch = Scratch::new("file-keychain");
    let folder = scratch.path().join("account");
    let keychain = FileKeychain::new(&folder).unwrap();

    for name in ["0a0b/1/2", "../escape", "..", ".hidden", "a b"] {
        keychain.set(name, name.as_bytes()).unwrap();
        assert_eq!(
            keychain.get(name).unwrap().unwrap().as_slice(),
            name.as_bytes()
        );
    }
    assert_eq!(file_name("0a0b/1/2"), "0a0b%2F1%2F2");
    assert_eq!(file_name("../escape"), "%2E%2E%2Fescape");
    assert!(!scratch.path().join("escape").exists());
    for entry in fs::read_dir(&folder).unwrap() {
        let entry = entry.unwrap();
        assert!(entry.file_type().unwrap().is_file());
        assert!(!entry.file_name().to_string_lossy().starts_with('.'));
    }
}

#[test]
fn a_folder_others_can_open_is_made_private_again() {
    let scratch = Scratch::new("file-keychain");
    let folder = scratch.path().join("account");
    fs::create_dir(&folder).unwrap();
    fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();

    let keychain = FileKeychain::new(&folder).unwrap();
    assert_eq!(mode(&folder), 0o700);

    fs::set_permissions(&folder, Permissions::from_mode(0o777)).unwrap();
    keychain.set("index", b"bytes").unwrap();
    assert_eq!(mode(&folder), 0o700);
}

#[test]
fn an_item_others_can_read_is_made_private_again_before_it_is_read() {
    let scratch = Scratch::new("file-keychain");
    let folder = scratch.path().join("account");
    let keychain = FileKeychain::new(&folder).unwrap();
    keychain.set("index", b"bytes").unwrap();
    let item = folder.join("index");
    fs::set_permissions(&item, Permissions::from_mode(0o644)).unwrap();

    assert_eq!(keychain.get("index").unwrap().unwrap().as_slice(), b"bytes");
    assert_eq!(mode(&item), 0o600);
}

#[test]
fn symbolic_links_are_not_followed() {
    let scratch = Scratch::new("file-keychain");
    let elsewhere = scratch.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("secret"), b"not the account's").unwrap();

    // A folder that is a link is refused.
    let linked = scratch.path().join("linked");
    symlink(&elsewhere, &linked).unwrap();
    assert!(matches!(
        FileKeychain::new(&linked),
        Err(KeychainError::Files(_))
    ));

    // An item that is a link is not read through.
    let folder = scratch.path().join("account");
    let keychain = FileKeychain::new(&folder).unwrap();
    symlink(elsewhere.join("secret"), folder.join("index")).unwrap();
    let refused = keychain.get("index").unwrap_err();
    assert!(matches!(refused, KeychainError::Files(_)));
    assert!(!refused.to_string().contains("not the account's"));

    // Writing replaces the link and leaves what it pointed at alone.
    keychain.set("index", b"mine").unwrap();
    assert_eq!(keychain.get("index").unwrap().unwrap().as_slice(), b"mine");
    assert_eq!(
        fs::read(elsewhere.join("secret")).unwrap(),
        b"not the account's"
    );
    assert!(!fs::symlink_metadata(folder.join("index"))
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn an_account_store_keeps_its_record_across_keychains_over_the_folder() {
    let scratch = Scratch::new("file-keychain");
    let folder = crate::account_store::remote_folder(scratch.path());
    let id = Id::from([1; 16]);
    let store = AccountStore::new(FileKeychain::new(&folder).unwrap(), scratch.path());
    store.enter(&id).unwrap();
    store
        .update(&id, |record| {
            record.set_tokens(Tokens::new(
                Zeroizing::new("access".into()),
                5,
                Zeroizing::new("refresh".into()),
            ));
            Ok(())
        })
        .unwrap();

    let again = AccountStore::new(FileKeychain::new(&folder).unwrap(), scratch.path());
    let record = again.load().unwrap().expect("the record is kept");
    assert_eq!(record.id(), &id);
    assert_eq!(record.tokens().unwrap().refresh(), "refresh");

    again.wipe().unwrap();
    assert!(
        AccountStore::new(FileKeychain::new(&folder).unwrap(), scratch.path())
            .load()
            .unwrap()
            .is_none()
    );
}
