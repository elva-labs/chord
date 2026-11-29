use std::collections::BTreeSet;

use zeroize::Zeroizing;

use super::keychain::{service_name, MemoryKeychain};
use super::*;
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{EpochKey, EpochKeys};
use crate::account_crypto::rotation::{ChainEnd, RemovedDevices};
use crate::account_crypto::wire::Key;

/// Windows' limit, and one small enough that any record takes many parts.
const LIMITS: [usize; 3] = [usize::MAX, 2560, 128];

fn id(n: u8) -> Id {
    Id::from([n; 16])
}

fn epoch_keys(latest: u32) -> EpochKeys {
    let keys = (1..=latest)
        .map(|epoch| EpochKey::from_bytes(epoch, &mut [0x40 + epoch as u8; 32]))
        .collect();
    EpochKeys::from_keys(keys).unwrap()
}

fn tokens(mark: char) -> Tokens {
    let long = |kind: &str| Zeroizing::new(format!("{kind}-{}", mark.to_string().repeat(1500)));
    Tokens::new(long("access"), 1_800_000_000, long("refresh"))
}

/// Every part, at epoch `epoch`.
fn fill(account: &mut Account, epoch: u32, mark: char) -> Result<(), Error> {
    account.set_key(AccountKey::from_bytes(&mut [epoch as u8; 16]));
    account.set_device(
        id(9),
        DeviceKeys::from_secret_bytes(&[0x11; 32], [0x22; 32]),
    );
    account.set_trusted(ChainEnd {
        epoch,
        aspk: Key::from([0x33; 32]),
    })?;
    account.set_epoch_keys(epoch_keys(epoch))?;
    let mut removed = RemovedDevices::default();
    removed.insert(id(100 + epoch as u8));
    account.remember_removed(&removed);
    account.set_tokens(tokens(mark));
    Ok(())
}

fn filled(limit: usize) -> (MemoryKeychain, AccountStore) {
    let keychain = MemoryKeychain::with_limit(limit);
    let store = AccountStore::new(keychain.clone());
    store.enter(&id(1)).unwrap();
    store.update(&id(1), |a| fill(a, 2, 'a')).unwrap();
    (keychain, store)
}

/// Everything an account holds, secrets included, to compare two states.
fn state(account: &Account) -> Vec<u8> {
    record::encode_account(account).to_vec()
}

fn reopen(keychain: &MemoryKeychain) -> Result<Option<Account>, Error> {
    AccountStore::new(keychain.clone()).load()
}

#[test]
fn a_machine_in_no_account_loads_nothing() {
    let store = AccountStore::new(MemoryKeychain::default());
    assert!(store.load().unwrap().is_none());
    assert!(store.account(&id(1)).unwrap().is_none());
    assert_eq!(
        store.update(&id(1), |_| Ok(())).unwrap_err(),
        Error::UnknownAccount
    );
}

#[test]
fn everything_comes_back_after_a_restart() {
    for limit in LIMITS {
        let (keychain, _) = filled(limit);
        let account = reopen(&keychain).unwrap().unwrap();
        assert_eq!(account.id(), &id(1));
        assert_eq!(account.key().unwrap().as_bytes(), &[2; 16]);
        assert_eq!(account.device(), Some(&id(9)));
        let (dsk, dxk) = account.device_keys().unwrap().secret_bytes();
        let (want_dsk, want_dxk) =
            DeviceKeys::from_secret_bytes(&[0x11; 32], [0x22; 32]).secret_bytes();
        assert_eq!((*dsk, *dxk), (*want_dsk, *want_dxk));
        assert_eq!(account.trusted().unwrap().epoch, 2);
        assert_eq!(account.trusted().unwrap().aspk, Key::from([0x33; 32]));
        assert_eq!(account.highest_seen(), 2);
        assert!(account.removed().contains(&id(102)));
        let keys = account.epoch_keys().unwrap();
        assert_eq!(keys.latest().epoch(), 2);
        assert_eq!(keys.get(1).unwrap().as_bytes(), &[0x41; 32]);
        let kept = account.tokens().unwrap();
        assert_eq!(kept.access(), tokens('a').access());
        assert_eq!(kept.refresh(), tokens('a').refresh());
        assert_eq!(kept.access_expires(), 1_800_000_000);
    }
}

#[test]
fn a_record_is_one_item_unless_the_keychain_holds_too_little() {
    let (one, _) = filled(usize::MAX);
    assert_eq!(one.items().len(), 2);
    let (many, store) = filled(2560);
    assert!(many.items().len() > 2);
    assert!(many.items().values().all(|value| value.len() <= 2560));
    // A record that fits again leaves no parts behind.
    store
        .update(&id(1), |a| {
            a.drop_session();
            Ok(())
        })
        .unwrap();
    assert_eq!(many.items().len(), 2);
}

#[test]
fn a_save_that_stops_partway_leaves_the_old_state_or_the_new() {
    let shrink = |a: &mut Account| {
        a.drop_session();
        Ok(())
    };
    let grow = |a: &mut Account| fill(a, 3, 'b');
    for limit in LIMITS {
        for from_short in [false, true] {
            let (base, store) = filled(limit);
            if from_short {
                store.update(&id(1), shrink).unwrap();
            }
            let old = state(&reopen(&base).unwrap().unwrap());
            for change in [&grow as &dyn Fn(&mut Account) -> _, &shrink] {
                let done = base.copy();
                let new = state(&AccountStore::new(done).update(&id(1), change).unwrap());
                let mut extra = 0;
                for changes in 0.. {
                    let keychain = base.copy();
                    keychain.stop_after(Some(changes));
                    let saved = AccountStore::new(keychain.clone()).update(&id(1), change);
                    keychain.stop_after(None);
                    let found = state(&reopen(&keychain).unwrap().unwrap());
                    assert!(found == old || found == new, "{limit} {changes}");
                    // The next save works whatever was left behind.
                    let store = AccountStore::new(keychain.clone());
                    store.update(&id(1), grow).unwrap();
                    store.wipe().unwrap();
                    assert!(keychain.items().is_empty());
                    if saved.is_ok() {
                        // Past the last change the record itself needs.
                        extra += 1;
                        if extra > 3 {
                            break;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn an_interrupted_first_sign_in_leaves_the_machine_out_or_in() {
    for changes in 0..4 {
        let keychain = MemoryKeychain::default();
        keychain.stop_after(Some(changes));
        let entered = AccountStore::new(keychain.clone()).enter(&id(1));
        keychain.stop_after(None);
        assert_eq!(reopen(&keychain).unwrap().is_some(), entered.is_ok());
        AccountStore::new(keychain.clone()).enter(&id(1)).unwrap();
        assert!(reopen(&keychain).unwrap().is_some());
    }
}

#[test]
fn a_missing_item_is_not_a_damaged_one() {
    for limit in [usize::MAX, 2560] {
        let (keychain, _) = filled(limit);
        let missing = Error::Missing(Item::Account(id(1)));
        for name in keychain.items().keys().filter(|name| *name != "index") {
            let broken = keychain.copy();
            broken.tamper(name, None);
            assert_eq!(reopen(&broken).unwrap_err(), missing);
            // Entering the account does not replace what was lost.
            let store = AccountStore::new(broken);
            assert_eq!(store.enter(&id(1)).unwrap_err(), missing);
        }
    }
}

#[test]
fn truncated_and_altered_items_are_refused() {
    for limit in [usize::MAX, 2560] {
        let (keychain, _) = filled(limit);
        for (name, value) in keychain.items() {
            let item = if name == "index" {
                Item::Index
            } else {
                Item::Account(id(1))
            };
            let mut damaged: Vec<Vec<u8>> =
                (0..value.len()).map(|len| value[..len].to_vec()).collect();
            damaged.push([value.clone(), vec![0]].concat());
            damaged.push(b"not a record".to_vec());
            for bytes in damaged {
                let broken = keychain.copy();
                broken.tamper(&name, Some(bytes));
                assert_eq!(reopen(&broken).unwrap_err(), Error::Corrupt(item), "{name}");
            }
        }
    }
}

#[test]
fn a_record_for_another_account_is_refused() {
    let (keychain, store) = filled(usize::MAX);
    store.enter(&id(2)).unwrap();
    let other = keychain.items()[&head_name(&id(1))].clone();
    keychain.tamper(&head_name(&id(2)), Some(other));
    assert_eq!(
        reopen(&keychain).unwrap_err(),
        Error::Corrupt(Item::Account(id(2)))
    );
}

#[test]
fn a_version_from_the_future_is_told_apart() {
    for limit in [usize::MAX, 2560] {
        let (keychain, _) = filled(limit);
        for name in ["index".to_string(), head_name(&id(1))] {
            let item = if name == "index" {
                Item::Index
            } else {
                Item::Account(id(1))
            };
            let later = keychain.copy();
            let mut bytes = later.items()[&name].clone();
            bytes[4] = record::VERSION + 1;
            later.tamper(&name, Some(bytes));
            assert_eq!(reopen(&later).unwrap_err(), Error::Newer(item, 2));
        }
    }
}

#[test]
fn a_field_from_a_later_version_is_kept() {
    let (keychain, store) = filled(usize::MAX);
    let name = head_name(&id(1));
    let mut bytes = keychain.items()[&name].clone();
    let field = [200, 0, 0, 0, 2, 7, 8];
    bytes.extend_from_slice(&field);
    let body = u32::try_from(bytes.len() - 9).unwrap();
    bytes[5..9].copy_from_slice(&body.to_be_bytes());
    keychain.tamper(&name, Some(bytes));
    store.update(&id(1), |a| a.see_epoch(5)).unwrap();
    assert!(keychain.items()[&name].ends_with(&field));
}

#[test]
fn a_keychain_that_cannot_be_used_is_its_own_error() {
    let (keychain, store) = filled(usize::MAX);
    let refusal = KeychainError::Locked("dismissed".into());
    keychain.refuse(Some(refusal.clone()));
    assert_eq!(store.load().unwrap_err(), Error::Keychain(refusal.clone()));
    assert_eq!(store.wipe().unwrap_err(), Error::Keychain(refusal));
    keychain.refuse(None);
    assert!(store.load().unwrap().is_some());
}

#[test]
fn the_highest_epoch_seen_never_goes_down() {
    let (keychain, store) = filled(usize::MAX);
    store.update(&id(1), |a| a.see_epoch(4)).unwrap();
    let before = keychain.items();
    let refused = Error::Rollback { epoch: 3, seen: 4 };
    let end = ChainEnd {
        epoch: 3,
        aspk: Key::from([0x55; 32]),
    };
    for result in [
        store.update(&id(1), |a| a.see_epoch(3)),
        store.update(&id(1), |a| a.set_trusted(end)),
        store.update(&id(1), |a| a.set_epoch_keys(epoch_keys(3))),
        store.update(&id(1), |a| fill(a, 3, 'c')),
        // Even a record put in place of the one being changed.
        store.update(&id(1), |a| {
            *a = Account::empty(id(1));
            a.see_epoch(3)
        }),
    ] {
        assert_eq!(result.unwrap_err(), refused);
    }
    assert_eq!(keychain.items(), before);
    // The same epoch again is fine, and so is leaving and coming back.
    store.update(&id(1), |a| a.see_epoch(4)).unwrap();
    store.enter(&id(2)).unwrap();
    assert_eq!(store.enter(&id(1)).unwrap().highest_seen(), 4);
}

#[test]
fn removed_devices_are_never_forgotten() {
    let (_, store) = filled(usize::MAX);
    let account = store
        .update(&id(1), |a| {
            a.remember_removed(&RemovedDevices::default());
            Ok(())
        })
        .unwrap();
    assert!(account.removed().contains(&id(102)));
}

#[test]
fn a_removed_machine_keeps_all_but_its_session() {
    let (keychain, store) = filled(usize::MAX);
    store
        .update(&id(1), |a| {
            a.drop_session();
            Ok(())
        })
        .unwrap();
    let account = reopen(&keychain).unwrap().unwrap();
    assert!(account.tokens().is_none());
    assert!(account.device_keys().is_none());
    assert_eq!(account.device(), Some(&id(9)));
    assert!(account.key().is_some());
    assert!(account.trusted().is_some());
    assert!(account.epoch_keys().is_some());
    assert_eq!(account.highest_seen(), 2);
}

#[test]
fn another_accounts_material_stays_until_a_wipe() {
    for limit in LIMITS {
        let (keychain, store) = filled(limit);
        store.enter(&id(2)).unwrap();
        store.update(&id(2), |a| fill(a, 1, 'b')).unwrap();
        assert_eq!(store.load().unwrap().unwrap().id(), &id(2));
        assert_eq!(store.account(&id(1)).unwrap().unwrap().highest_seen(), 2);
        store.wipe().unwrap();
        assert!(keychain.items().is_empty());
        assert!(store.load().unwrap().is_none());
        store.wipe().unwrap();
    }
}

#[test]
fn a_wipe_that_stops_partway_signs_out_and_can_be_finished() {
    for limit in LIMITS {
        let (base, store) = filled(limit);
        store.enter(&id(2)).unwrap();
        store.update(&id(2), |a| fill(a, 1, 'b')).unwrap();
        for changes in 0.. {
            let keychain = base.copy();
            keychain.stop_after(Some(changes));
            let store = AccountStore::new(keychain.clone());
            let wiped = store.wipe();
            keychain.stop_after(None);
            if changes > 0 {
                assert!(store.load().unwrap().is_none());
            }
            store.wipe().unwrap();
            assert!(keychain.items().is_empty());
            if wiped.is_ok() {
                break;
            }
        }
    }
}

#[test]
fn a_wipe_deletes_records_it_cannot_read() {
    let (keychain, store) = filled(usize::MAX);
    keychain.tamper(&head_name(&id(1)), Some(b"damaged".to_vec()));
    store.wipe().unwrap();
    assert!(keychain.items().is_empty());
}

#[test]
fn a_wipe_reports_a_damaged_list_and_removes_it() {
    let (keychain, store) = filled(usize::MAX);
    keychain.tamper("index", Some(b"damaged".to_vec()));
    assert_eq!(store.wipe().unwrap_err(), Error::Corrupt(Item::Index));
    assert!(!keychain.items().contains_key("index"));
    assert!(store.load().unwrap().is_none());
}

#[test]
fn debug_and_display_show_no_secret() {
    let (keychain, store) = filled(usize::MAX);
    let account = store.load().unwrap().unwrap();
    let shown = format!(
        "{store:?} {account:?} {account:#?} {:?}",
        account.tokens().unwrap()
    );
    for leak in ["aaaa", "access-", "refresh-"] {
        assert!(!shown.contains(leak), "{leak}");
    }
    // Account key, device secrets and epoch keys, as bytes or as hex.
    for byte in [0x02u8, 0x11, 0x22, 0x41, 0x42] {
        let listed = vec![byte.to_string(); 4].join(", ");
        let hex = format!("{byte:02x}").repeat(8);
        assert!(!shown.contains(&listed), "{byte}");
        assert!(!shown.to_lowercase().contains(&hex), "{byte}");
    }
    keychain.tamper(&head_name(&id(1)), Some(b"access-aaaa".to_vec()));
    let error = store.load().unwrap_err();
    assert!(!format!("{error} {error:?}").contains("aaaa"));
}

#[test]
fn item_names_are_the_apps_own_and_a_debug_builds_apart() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../../../tauri.conf.json")).unwrap();
    let identifier = config["identifier"].as_str().unwrap();
    let suffix = if cfg!(debug_assertions) { ".dev" } else { "" };
    assert_eq!(service_name(), format!("{identifier}.account{suffix}"));
    let names: BTreeSet<_> = filled(2560).0.items().into_keys().collect();
    assert!(names.contains("index") && names.contains(&head_name(&id(1))));
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
#[test]
#[ignore = "writes to this machine's real keychain"]
fn the_system_keychain_keeps_an_account() {
    let service = format!("{}.test-{}", service_name(), std::process::id());
    let open =
        || AccountStore::new(keychain::SystemKeychain::for_service(service.clone()).unwrap());
    let store = open();
    store.enter(&id(1)).unwrap();
    store.update(&id(1), |a| fill(a, 2, 'a')).unwrap();
    let loaded = open().load();
    store.wipe().unwrap();
    assert_eq!(loaded.unwrap().unwrap().highest_seen(), 2);
    assert!(open().load().unwrap().is_none());
}
