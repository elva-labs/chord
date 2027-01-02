use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use zeroize::Zeroizing;

use super::keychain::{service_name, MemoryKeychain};
use super::*;
use crate::account_crypto::device::{DeviceKeys, DeviceSecrets};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{EpochKey, EpochKeys};
use crate::account_crypto::rotation::{ChainEnd, RemovedDevices};
use crate::account_crypto::wire::{DeviceCertificate, Fixed, HybridSignature, SigningPublicKey};
use crate::scratch::Scratch;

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

/// A home directory for one test, removed when its thread ends.
struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

thread_local! {
    static HOME: Home = Home(
        std::env::temp_dir().join(format!("chord-account-{}", uuid::Uuid::new_v4())),
    );
}

/// A store of its own over `keychain`, locking under this test's home.
fn open(keychain: impl Keychain + 'static) -> AccountStore {
    HOME.with(|home| AccountStore::new(keychain, &home.0))
}

fn chain(epoch: u32, aspk: u8) -> ChainEnd {
    ChainEnd {
        epoch,
        aspk: SigningPublicKey {
            ed25519: Fixed::from([aspk; 32]),
            ml_dsa_65: Fixed::from([aspk; 1952]),
        },
    }
}

fn set_epoch(account: &mut Account, epoch: u32) -> Result<(), Error> {
    account.set_chain(chain(epoch, 0x33), epoch_keys(epoch))
}

/// Every part, at epoch `epoch`.
fn fill(account: &mut Account, epoch: u32, mark: char) -> Result<(), Error> {
    account.set_key(AccountKey::from_bytes(&mut [epoch as u8; 16]));
    account.set_device(
        id(9),
        DeviceKeys::from_secrets(&DeviceSecrets::filled(0x11, 0x22, 0x23)),
    );
    set_epoch(account, epoch)?;
    let mut removed = RemovedDevices::default();
    removed.insert(id(100 + epoch as u8));
    account.remember_removed(&removed);
    account.set_tokens(tokens(mark));
    account.set_profile(Profile {
        login: Some(format!("user-{mark}")),
        picture: None,
        name: Some(format!("User {mark}")),
    });
    Ok(())
}

fn filled(limit: usize) -> (MemoryKeychain, AccountStore) {
    let keychain = MemoryKeychain::with_limit(limit);
    let store = open(keychain.clone());
    store.enter(&id(1)).unwrap();
    store.update(&id(1), |a| fill(a, 2, 'a')).unwrap();
    (keychain, store)
}

/// Everything an account holds, secrets included, to compare two states.
fn state(account: &Account) -> Vec<u8> {
    record::encode_account(account).to_vec()
}

fn reopen(keychain: &MemoryKeychain) -> Result<Option<Account>, Error> {
    open(keychain.clone()).load()
}

#[test]
fn a_machine_in_no_account_loads_nothing() {
    let store = open(MemoryKeychain::default());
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
        assert_eq!(
            account.device_keys().unwrap().secrets().seeds(),
            DeviceSecrets::filled(0x11, 0x22, 0x23).seeds()
        );
        assert_eq!(account.trusted().unwrap().epoch, 2);
        assert_eq!(account.trusted().unwrap().aspk, chain(2, 0x33).aspk);
        assert_eq!(account.highest_seen(), 2);
        assert!(account.removed().contains(&id(102)));
        let keys = account.epoch_keys().unwrap();
        assert_eq!(keys.latest().epoch(), 2);
        assert_eq!(keys.get(1).unwrap().as_bytes(), &[0x41; 32]);
        let kept = account.tokens().unwrap();
        assert_eq!(kept.access(), tokens('a').access());
        assert_eq!(kept.refresh(), tokens('a').refresh());
        assert_eq!(kept.access_expires(), 1_800_000_000);
        let profile = account.profile().unwrap();
        assert_eq!(profile.login.as_deref(), Some("user-a"));
        assert_eq!(profile.picture, None);
        assert_eq!(profile.name.as_deref(), Some("User a"));
    }
}

#[test]
fn a_profile_without_a_name_writes_no_name_and_reads_none() {
    let (_, store) = filled(usize::MAX);
    store
        .update(&id(1), |account| {
            account.set_profile(Profile {
                login: Some("ada".into()),
                picture: None,
                name: None,
            });
            Ok(())
        })
        .unwrap();
    let account = store.load().unwrap().unwrap();
    assert!(record::fields(&record::encode_account(&account))
        .iter()
        .all(|(tag, _)| *tag != 18));
    let profile = account.profile().unwrap();
    assert_eq!(profile.login.as_deref(), Some("ada"));
    assert_eq!(profile.name, None);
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
                let new = state(&open(done).update(&id(1), change).unwrap());
                let mut extra = 0;
                for changes in 0.. {
                    let keychain = base.copy();
                    keychain.stop_after(Some(changes));
                    let saved = open(keychain.clone()).update(&id(1), change);
                    keychain.stop_after(None);
                    let found = state(&reopen(&keychain).unwrap().unwrap());
                    assert!(found == old || found == new, "{limit} {changes}");
                    // The next save works whatever was left behind.
                    let store = open(keychain.clone());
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
        let entered = open(keychain.clone()).enter(&id(1));
        keychain.stop_after(None);
        assert_eq!(reopen(&keychain).unwrap().is_some(), entered.is_ok());
        open(keychain.clone()).enter(&id(1)).unwrap();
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
            let store = open(broken);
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
            // A long record's head points to its parts, whose version is
            // the index's.
            let next = if bytes.starts_with(b"CHAC") {
                record::ACCOUNT_VERSION + 1
            } else {
                record::VERSION + 1
            };
            bytes[4] = next;
            later.tamper(&name, Some(bytes));
            assert_eq!(reopen(&later).unwrap_err(), Error::Newer(item, next));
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
    store.update(&id(1), |a| set_epoch(a, 5)).unwrap();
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

/// macOS asks for each item on its own, so the list of accounts may be
/// given and the record refused. Nothing done then writes over the record
/// or deletes it, and once it is given the account is as it was.
#[test]
fn a_record_the_keychain_refuses_to_give_is_never_lost() {
    let (keychain, store) = filled(usize::MAX);
    let before = keychain.items();
    let name = head_name(&id(1));
    let refusal = KeychainError::Locked("refused".into());
    keychain.refuse_item(&name, Some(refusal.clone()));
    let refused = Error::Keychain(refusal);
    assert_eq!(store.load().unwrap_err(), refused);
    assert_eq!(store.enter(&id(1)).unwrap_err(), refused);
    assert_eq!(
        store.update(&id(1), |a| fill(a, 3, 'b')).unwrap_err(),
        refused
    );
    assert_eq!(store.wipe().unwrap_err(), refused);
    assert_eq!(keychain.items(), before);
    keychain.refuse_item(&name, None);
    assert_eq!(store.load().unwrap().unwrap().highest_seen(), 2);
}

/// The account is read in the background for as long as the app runs, and
/// each read of a refused item would have the system ask again.
#[test]
fn a_refusal_stands_until_the_user_asks_for_the_keychain() {
    let (keychain, _) = filled(usize::MAX);
    let folder = Scratch::new("account-refused");
    let store = AccountStore::remembering_a_refusal(keychain.clone(), &folder);
    assert!(!store.ask_again());
    let refusal = KeychainError::Refused("no".into());
    keychain.refuse_item(&head_name(&id(1)), Some(refusal.clone()));
    let refused = Error::Keychain(refusal);
    assert_eq!(store.load().unwrap_err(), refused);
    let asked = keychain.reads();
    let before = keychain.items();
    assert_eq!(store.clone().load().unwrap_err(), refused);
    assert_eq!(store.accounts().unwrap_err(), refused);
    assert_eq!(store.enter(&id(2)).unwrap_err(), refused);
    assert_eq!(store.wipe().unwrap_err(), refused);
    assert_eq!(keychain.reads(), asked);
    assert_eq!(keychain.items(), before);

    assert!(store.ask_again());
    assert_eq!(store.load().unwrap_err(), refused);
    assert!(keychain.reads() > asked);

    keychain.refuse_item(&head_name(&id(1)), None);
    assert_eq!(store.load().unwrap_err(), refused);
    assert!(store.ask_again());
    assert_eq!(store.load().unwrap().unwrap().highest_seen(), 2);
}

/// A locked keychain asks the user nothing, so it is tried again.
#[test]
fn a_locked_keychain_is_read_again() {
    let (keychain, _) = filled(usize::MAX);
    let folder = Scratch::new("account-locked");
    let store = AccountStore::remembering_a_refusal(keychain.clone(), &folder);
    keychain.refuse(Some(KeychainError::Locked("locked".into())));
    assert!(store.load().is_err());
    keychain.refuse(None);
    assert!(store.load().unwrap().is_some());
}

#[test]
fn the_highest_epoch_seen_never_goes_down() {
    let (keychain, store) = filled(usize::MAX);
    store.update(&id(1), |a| set_epoch(a, 4)).unwrap();
    let before = keychain.items();
    for (result, epoch) in [
        (store.update(&id(1), |a| set_epoch(a, 3)), 3),
        (store.update(&id(1), |a| fill(a, 3, 'c')), 3),
        // Even a record put in place of the one being changed.
        (
            store.update(&id(1), |a| {
                *a = Account::empty(id(1));
                Ok(())
            }),
            0,
        ),
    ] {
        assert_eq!(result.unwrap_err(), Error::Rollback { epoch, seen: 4 });
    }
    assert_eq!(keychain.items(), before);
    // The same chain again is fine, and so is leaving and coming back.
    store.update(&id(1), |a| set_epoch(a, 4)).unwrap();
    store.enter(&id(2)).unwrap();
    assert_eq!(store.enter(&id(1)).unwrap().highest_seen(), 4);
}

#[test]
fn a_chain_and_its_keys_are_taken_together_or_not_at_all() {
    let mut account = Account::empty(id(1));
    set_epoch(&mut account, 2).unwrap();
    let before = state(&account);
    for (end, keys, refused) in [
        (
            chain(3, 0x33),
            2,
            Error::Mismatch {
                trusted: 3,
                keys: 2,
            },
        ),
        (
            chain(2, 0x33),
            3,
            Error::Mismatch {
                trusted: 2,
                keys: 3,
            },
        ),
        (chain(1, 0x33), 1, Error::Rollback { epoch: 1, seen: 2 }),
        (chain(2, 0x55), 2, Error::OtherKey { epoch: 2 }),
    ] {
        let result = account.set_chain(end, epoch_keys(keys));
        assert_eq!(result.unwrap_err(), refused);
        assert_eq!(state(&account), before);
    }
    // A later epoch may come with another signing key.
    account.set_chain(chain(3, 0x55), epoch_keys(3)).unwrap();
    assert_eq!(account.highest_seen(), 3);
    assert_eq!(account.epoch_keys().unwrap().latest().epoch(), 3);
    assert_eq!(account.trusted().unwrap().aspk, chain(3, 0x55).aspk);
}

#[test]
fn a_record_whose_epochs_disagree_is_refused() {
    for (trusted, keys, seen) in [(2, 3, 3), (3, 2, 3), (2, 2, 3)] {
        let mut account = Account::empty(id(1));
        account.trusted = Some(Box::new(chain(trusted, 0x33)));
        account.epoch_keys = Some(epoch_keys(keys));
        account.highest_seen = seen;
        let decoded = record::decode_account(&id(1), &state(&account));
        assert_eq!(decoded.unwrap_err(), record::Unreadable::Corrupt);
    }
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
    assert!(account.profile().is_some());
}

#[test]
fn a_waiting_update_saves_only_what_it_is_told_to() {
    let (keychain, store) = filled(usize::MAX);
    let before = state(&reopen(&keychain).unwrap().unwrap());

    let (value, account) = store
        .update_waiting(&id(1), |a| {
            a.drop_session();
            Ok::<_, Error>(Change::Leave(7))
        })
        .unwrap();
    assert_eq!(value, 7);
    assert_eq!(state(&account), before);

    let failed = store.update_waiting(&id(1), |a| {
        a.drop_session();
        Err::<Change<()>, _>(Error::Lock("stopped".into()))
    });
    assert!(failed.is_err());
    assert_eq!(state(&reopen(&keychain).unwrap().unwrap()), before);

    store
        .update_waiting(&id(1), |a| {
            a.drop_session();
            Ok::<_, Error>(Change::Save(()))
        })
        .unwrap();
    assert!(reopen(&keychain).unwrap().unwrap().tokens().is_none());
}

#[test]
fn a_waiting_update_holds_every_other_store_off() {
    let (keychain, store) = filled(usize::MAX);
    let (entered, go) = (
        Arc::new(std::sync::Barrier::new(2)),
        Arc::new(Mutex::new(())),
    );
    let gate = go.lock().unwrap();
    let waiting = {
        let (store, entered, go) = (store.clone(), entered.clone(), go.clone());
        thread::spawn(move || {
            store
                .update_waiting(&id(1), |a| {
                    entered.wait();
                    drop(go.lock().unwrap());
                    a.set_tokens(tokens('b'));
                    Ok::<_, Error>(Change::Save(()))
                })
                .unwrap();
        })
    };
    entered.wait();
    let other = {
        let other = open(keychain.clone());
        thread::spawn(move || other.load().unwrap().unwrap())
    };
    thread::sleep(Duration::from_millis(100));
    assert!(!other.is_finished());
    drop(gate);
    waiting.join().unwrap();
    let seen = other.join().unwrap();
    assert_eq!(seen.tokens().unwrap().access(), tokens('b').access());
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
            let store = open(keychain.clone());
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
    assert_eq!(store.wipe().unwrap_err(), Error::RecordsMayRemain);
    assert!(!keychain.items().contains_key("index"));
    assert!(store.load().unwrap().is_none());
}

#[test]
fn a_wipe_leaves_a_newer_list_and_says_why() {
    let (keychain, store) = filled(usize::MAX);
    let mut bytes = keychain.items()["index"].clone();
    bytes[4] = record::VERSION + 1;
    keychain.tamper("index", Some(bytes));
    let before = keychain.items();
    assert_eq!(store.wipe().unwrap_err(), Error::WipeNeedsNewer(2));
    assert_eq!(keychain.items(), before);
}

#[test]
fn entering_an_account_the_list_does_not_name_starts_empty() {
    for limit in LIMITS {
        for left in [None, Some(b"damaged".to_vec())] {
            let (keychain, store) = filled(limit);
            keychain.tamper("index", None);
            if let Some(bytes) = left {
                keychain.tamper(&head_name(&id(1)), Some(bytes));
            }
            let account = store.enter(&id(1)).unwrap();
            assert!(account.key().is_none() && account.tokens().is_none());
            assert_eq!(account.highest_seen(), 0);
            assert_eq!(keychain.items().len(), 2);
        }
    }
}

/// Device keys from secrets filled from `n`.
fn device_keys(n: u8) -> DeviceKeys {
    DeviceKeys::from_secrets(&DeviceSecrets::filled(n, n + 1, n + 2))
}

/// The device keys [`fill`] gives.
fn first_keys() -> DeviceKeys {
    DeviceKeys::from_secrets(&DeviceSecrets::filled(0x11, 0x22, 0x23))
}

/// How many device keys `during` builds on this thread.
fn built_during<T>(during: impl FnOnce() -> T) -> (usize, T) {
    let before = crate::account_crypto::device::expansions();
    let value = during();
    (crate::account_crypto::device::expansions() - before, value)
}

fn kept(store: &AccountStore) -> std::collections::HashMap<Id, usize> {
    store.shared.built.counts()
}

#[test]
fn reading_a_record_again_builds_its_device_keys_once() {
    for limit in LIMITS {
        let (keychain, store) = filled(limit);
        let (built, ()) = built_during(|| {
            for _ in 0..5 {
                store.load().unwrap().unwrap();
                store.account(&id(1)).unwrap().unwrap();
                store.update(&id(1), |_| Ok(())).unwrap();
            }
        });
        assert_eq!(built, 0, "the keys written are kept");
        let other = open(keychain.clone());
        let (built, ()) = built_during(|| {
            for _ in 0..5 {
                other.load().unwrap().unwrap();
            }
        });
        assert_eq!(built, 1, "a store that has read nothing builds them once");
        assert_eq!(kept(&other), [(id(1), 1)].into());
    }
}

#[test]
fn pending_device_keys_are_kept_beside_the_devices_own() {
    let (keychain, store) = filled(usize::MAX);
    store
        .update(&id(1), |a| {
            a.pending = Some(pending());
            a.pending_device = Some(PendingDevice {
                device: id(3),
                keys: device_keys(0x70),
            });
            Ok(())
        })
        .unwrap();
    assert_eq!(kept(&store), [(id(1), 3)].into());
    let other = open(keychain.clone());
    assert_eq!(built_during(|| other.load().unwrap().unwrap()).0, 3);
    let (built, read) = built_during(|| other.load().unwrap().unwrap());
    assert_eq!(built, 0);
    assert_eq!(
        read.pending.unwrap().device_keys.dsk_public(),
        pending().device_keys.dsk_public()
    );
    assert_eq!(
        read.pending_device.unwrap().keys.dsk_public(),
        device_keys(0x70).dsk_public()
    );
}

#[test]
fn a_secret_changed_by_another_store_builds_anew_and_lets_the_old_keys_go() {
    for limit in LIMITS {
        let (keychain, store) = filled(limit);
        let old = store
            .load()
            .unwrap()
            .unwrap()
            .device_keys()
            .unwrap()
            .clone();
        assert_eq!(old.holders(), 2, "this copy and the store's");
        let new = device_keys(0x60);
        open(keychain.clone())
            .update(&id(1), |a| {
                a.set_device(id(10), new.clone());
                Ok(())
            })
            .unwrap();
        let (built, read) = built_during(|| store.load().unwrap().unwrap());
        assert_eq!(built, 1);
        assert_eq!(read.device_keys().unwrap().dsk_public(), new.dsk_public());
        assert_eq!(read.device_keys().unwrap().dxk_public(), new.dxk_public());
        assert_eq!(old.holders(), 1, "the store let the old keys go");
        assert_eq!(built_during(|| store.load().unwrap().unwrap()).0, 0);
    }
}

#[test]
fn new_device_keys_saved_here_replace_the_kept_ones() {
    let (_keychain, store) = filled(usize::MAX);
    let old = store
        .load()
        .unwrap()
        .unwrap()
        .device_keys()
        .unwrap()
        .clone();
    let new = device_keys(0x60);
    store
        .update(&id(1), |a| {
            a.set_device(id(10), new.clone());
            Ok(())
        })
        .unwrap();
    assert_eq!(old.holders(), 1);
    let (built, read) = built_during(|| store.load().unwrap().unwrap());
    assert_eq!(built, 0);
    assert_eq!(read.device_keys().unwrap().dsk_public(), new.dsk_public());
}

#[test]
fn each_account_keeps_its_own_keys() {
    let (_keychain, store) = filled(usize::MAX);
    store.enter(&id(2)).unwrap();
    store
        .update(&id(2), |a| {
            a.set_device(id(20), device_keys(0x60));
            Ok(())
        })
        .unwrap();
    assert_eq!(kept(&store), [(id(1), 1), (id(2), 1)].into());
    let (built, (second, first)) = built_during(|| {
        let second = store.load().unwrap().unwrap();
        store.enter(&id(1)).unwrap();
        (second, store.load().unwrap().unwrap())
    });
    assert_eq!(built, 0);
    assert_eq!(
        second.device_keys().unwrap().dsk_public(),
        device_keys(0x60).dsk_public()
    );
    assert_eq!(
        first.device_keys().unwrap().dsk_public(),
        first_keys().dsk_public()
    );
}

#[test]
fn retired_keys_are_let_go() {
    let (_keychain, store) = filled(usize::MAX);
    let old = store
        .load()
        .unwrap()
        .unwrap()
        .device_keys()
        .unwrap()
        .clone();
    store.retire_keys(&id(1), &chain(2, 0x33)).unwrap();
    assert!(kept(&store).is_empty());
    assert_eq!(old.holders(), 1);
}

#[test]
fn a_wipe_lets_every_accounts_keys_go() {
    let (_keychain, store) = filled(usize::MAX);
    store.enter(&id(2)).unwrap();
    store
        .update(&id(2), |a| {
            a.set_device(id(20), device_keys(0x60));
            Ok(())
        })
        .unwrap();
    let old = store
        .account(&id(1))
        .unwrap()
        .unwrap()
        .device_keys()
        .unwrap()
        .clone();
    store.wipe().unwrap();
    assert!(kept(&store).is_empty());
    assert_eq!(old.holders(), 1);
}

#[test]
fn a_record_that_cannot_be_read_keeps_no_keys() {
    let (keychain, store) = filled(usize::MAX);
    keychain.tamper(&head_name(&id(1)), Some(b"damaged".to_vec()));
    assert!(store.load().is_err());
    assert!(kept(&store).is_empty());
}

/// The device keys of the record `store` reads for the account it is in.
fn read_keys(store: &AccountStore) -> DeviceKeys {
    store
        .load()
        .unwrap()
        .unwrap()
        .device_keys()
        .unwrap()
        .clone()
}

#[test]
fn a_sign_out_by_another_store_lets_the_kept_keys_go() {
    for limit in LIMITS {
        let (keychain, store) = filled(limit);
        let old = read_keys(&store);
        open(keychain.clone()).wipe().unwrap();
        assert!(store.load().unwrap().is_none());
        assert!(kept(&store).is_empty());
        assert_eq!(old.holders(), 1);
    }
}

#[test]
fn keys_are_kept_only_for_accounts_that_have_a_record() {
    let keychain = MemoryKeychain::with_limit(usize::MAX);
    let store = open(keychain.clone());
    let other = open(keychain.clone());
    for n in 1..=4 {
        other.enter(&id(n)).unwrap();
        other.update(&id(n), |a| fill(a, 2, 'a')).unwrap();
        store.load().unwrap().unwrap();
        assert_eq!(kept(&store), [(id(n), 1)].into());
        other.wipe().unwrap();
    }
    assert!(store.account(&id(4)).unwrap().is_none());
    assert!(kept(&store).is_empty());

    other.enter(&id(5)).unwrap();
    other.update(&id(5), |a| fill(a, 2, 'a')).unwrap();
    store.load().unwrap().unwrap();
    other.wipe().unwrap();
    assert!(store.accounts().unwrap().is_empty());
    assert!(kept(&store).is_empty());
}

#[test]
fn a_record_missing_an_item_keeps_no_keys() {
    enum Damage {
        NoHead,
        NoPart,
        OtherPart,
    }
    let head = head_name(&id(1));
    for (limit, damage) in [
        (usize::MAX, Damage::NoHead),
        (128, Damage::NoHead),
        (128, Damage::NoPart),
        (128, Damage::OtherPart),
    ] {
        let (keychain, store) = filled(limit);
        let old = read_keys(&store);
        let part = keychain
            .items()
            .into_keys()
            .find(|name| name.starts_with(&format!("{head}/")) && name.ends_with("/0"));
        match damage {
            Damage::NoHead => keychain.tamper(&head, None),
            Damage::NoPart => keychain.tamper(&part.unwrap(), None),
            Damage::OtherPart => keychain.tamper(&part.unwrap(), Some(vec![0; limit])),
        }
        assert!(store.load().is_err());
        assert!(kept(&store).is_empty());
        assert_eq!(old.holders(), 1);
    }
}

#[test]
fn an_unreadable_list_of_accounts_keeps_no_keys() {
    let (keychain, store) = filled(usize::MAX);
    let old = read_keys(&store);
    keychain.tamper(INDEX_ITEM, Some(b"damaged".to_vec()));
    assert!(store.load().is_err());
    assert!(kept(&store).is_empty());
    assert_eq!(old.holders(), 1);
}

#[test]
fn readers_get_the_keys_of_the_record_they_read_while_a_writer_changes_them() {
    let (keychain, store) = filled(2560);
    let expected: Arc<Vec<(Id, SigningPublicKey)>> = Arc::new(
        std::iter::once((id(9), first_keys().dsk_public()))
            .chain((0..8).map(|n| (id(10 + n), device_keys(0x60 + 3 * n).dsk_public())))
            .collect(),
    );
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Stores made here share this test's lock; one reads with the writer's
    // kept keys, the other as another process would.
    let readers: Vec<JoinHandle<()>> = [store.clone(), open(keychain.clone())]
        .into_iter()
        .flat_map(|reader| [reader.clone(), reader])
        .map(|reader| {
            let (expected, done) = (expected.clone(), done.clone());
            thread::spawn(move || {
                let mut reads = 0;
                while !done.load(std::sync::atomic::Ordering::SeqCst) || reads < 20 {
                    let account = reader.load().unwrap().unwrap();
                    let device = account.device().unwrap();
                    let (_, public) = expected.iter().find(|(id, _)| id == device).unwrap();
                    assert_eq!(&account.device_keys().unwrap().dsk_public(), public);
                    reads += 1;
                }
            })
        })
        .collect();
    let writers = [store.clone(), open(keychain.clone())];
    for n in 0..8 {
        writers[n as usize % 2]
            .update(&id(1), |a| {
                a.set_device(id(10 + n), device_keys(0x60 + 3 * n));
                Ok(())
            })
            .unwrap();
    }
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    for reader in readers {
        reader.join().unwrap();
    }
}

/// A keychain that runs `meanwhile` on another thread just before one of its
/// writes, and gives it time to finish if nothing holds it back.
struct Interrupted {
    keychain: MemoryKeychain,
    state: Arc<Mutex<Interruption>>,
}

#[derive(Default)]
struct Interruption {
    writes_before: usize,
    meanwhile: Option<Box<dyn FnOnce() + Send>>,
    running: Option<JoinHandle<()>>,
}

impl Keychain for Interrupted {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
        self.keychain.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
        let mut state = self.state.lock().unwrap();
        if state.writes_before > 0 {
            state.writes_before -= 1;
        } else if let Some(meanwhile) = state.meanwhile.take() {
            state.running = Some(thread::spawn(meanwhile));
            thread::sleep(Duration::from_millis(200));
        }
        drop(state);
        self.keychain.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), KeychainError> {
        self.keychain.delete(name)
    }

    fn item_limit(&self) -> usize {
        self.keychain.item_limit()
    }
}

/// Saves through one store while a second store saves another change.
fn save_during_a_save(
    writes_before: usize,
    first: impl FnOnce(&mut Account) -> Result<(), Error>,
    second: fn(&mut Account) -> Result<(), Error>,
) -> Account {
    let (keychain, _) = filled(2560);
    let other = open(keychain.clone());
    let state = Arc::new(Mutex::new(Interruption {
        writes_before,
        meanwhile: Some(Box::new(move || {
            other.update(&id(1), second).unwrap();
        })),
        running: None,
    }));
    let store = open(Interrupted {
        keychain: keychain.clone(),
        state: state.clone(),
    });
    store.update(&id(1), first).unwrap();
    let running = state.lock().unwrap().running.take();
    running.expect("the second save started").join().unwrap();
    reopen(&keychain).unwrap().unwrap()
}

#[test]
fn two_stores_lose_no_save() {
    let account = save_during_a_save(
        0,
        |a| {
            a.set_tokens(tokens('b'));
            Ok(())
        },
        |a| set_epoch(a, 5),
    );
    assert_eq!(account.highest_seen(), 5);
    assert_eq!(account.tokens().unwrap().access(), tokens('b').access());
}

#[test]
fn two_stores_saving_parts_leave_a_whole_record() {
    // Between the first part of one save and its second.
    let account = save_during_a_save(
        1,
        |a| fill(a, 3, 'b'),
        |a| {
            a.set_tokens(tokens('c'));
            Ok(())
        },
    );
    assert_eq!(account.highest_seen(), 3);
    assert_eq!(account.tokens().unwrap().access(), tokens('c').access());
}

#[test]
fn a_store_that_cannot_lock_does_nothing() {
    let keychain = MemoryKeychain::default();
    let not_a_folder = std::env::current_exe().unwrap();
    let store = AccountStore::new(keychain.clone(), &not_a_folder);
    assert!(matches!(store.enter(&id(1)), Err(Error::Lock(_))));
    assert!(keychain.items().is_empty());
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
fn items_keep_their_service_name_and_a_debug_builds_is_apart() {
    let suffix = if cfg!(debug_assertions) { ".dev" } else { "" };
    assert_eq!(
        service_name(),
        format!("com.elva-labs.chord.account{suffix}")
    );
    let names: BTreeSet<_> = filled(2560).0.items().into_keys().collect();
    assert!(names.contains("index") && names.contains(&head_name(&id(1))));
}

#[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
#[test]
#[ignore = "writes to this machine's real keychain"]
fn the_system_keychain_keeps_an_account() {
    let service = format!("{}.test-{}", service_name(), std::process::id());
    let system = || open(keychain::SystemKeychain::for_service(service.clone()).unwrap());
    let store = system();
    store.enter(&id(1)).unwrap();
    store.update(&id(1), |a| fill(a, 2, 'a')).unwrap();
    let loaded = system().load();
    store.wipe().unwrap();
    assert_eq!(loaded.unwrap().unwrap().highest_seen(), 2);
    assert!(system().load().unwrap().is_none());
}

fn pending() -> PendingKeys {
    PendingKeys {
        key: AccountKey::from_bytes(&mut [0x51; 16]),
        epoch_key: EpochKey::from_bytes(1, &mut [0x52; 32]),
        device_keys: DeviceKeys::from_secrets(&DeviceSecrets::filled(0x53, 0x54, 0x55)),
        device: id(55),
    }
}

#[test]
fn pending_keys_and_the_unshown_mark_come_back_after_a_restart() {
    for limit in LIMITS {
        let keychain = MemoryKeychain::with_limit(limit);
        let store = open(keychain.clone());
        store.enter(&id(1)).unwrap();
        store
            .update(&id(1), |a| {
                a.set_pending_keys(pending());
                a.set_key_unshown(true);
                Ok(())
            })
            .unwrap();
        let account = reopen(&keychain).unwrap().unwrap();
        assert!(account.key_unshown());
        let kept = account.pending_keys().unwrap();
        assert_eq!(kept.key.as_bytes(), &[0x51; 16]);
        assert_eq!(kept.epoch_key.epoch(), 1);
        assert_eq!(kept.epoch_key.as_bytes(), &[0x52; 32]);
        assert_eq!(
            kept.device_keys.secrets().seeds(),
            ([0x53; 32], [0x54; 32], [0x55; 32])
        );
        assert_eq!(kept.device, id(55));

        store
            .update(&id(1), |a| {
                a.take_pending_keys();
                a.set_key_unshown(false);
                Ok(())
            })
            .unwrap();
        let account = reopen(&keychain).unwrap().unwrap();
        assert!(!account.key_unshown());
        assert!(account.pending_keys().is_none());
        let items = keychain.items();
        for value in items.values() {
            assert!(!value.windows(16).any(|w| w == [0x51; 16]));
        }
    }
}

#[test]
fn a_record_from_before_the_mark_reads_as_shown_with_nothing_pending() {
    // Every field this version knows apart from the two below.
    let (keychain, _) = filled(usize::MAX);
    let account = reopen(&keychain).unwrap().unwrap();
    assert!(account.key().is_some());
    assert!(!account.key_unshown());
    assert!(account.pending_keys().is_none());
}

/// A record this version writes for account 1 with keys pending and the
/// key unshown, frozen as it was first written.
const PENDING_RECORD: &str =
    "4348414302000000d1010000001001010101010101010101010101010101060000000400\
    00000007000000000b000000000c000000a4515151515151515151515151515151510000\
    000152525252525252525252525252525252525252525252525252525252525252525353\
    535353535353535353535353535353535353535353535353535353535353545454545454\
    545454545454545454545454545454545454545454545454545455555555555555555555\
    555555555555555555555555555555555555555555553737373737373737373737373737\
    3737";

/// A version 1 record for account 1 with keys pending and the key unshown,
/// as the builds before the hybrid keys wrote it.
const VERSION_1_PENDING_RECORD: &str =
    "4348414301000000b10100000010010101010101010101010101010101010600\
    0000040000000007000000000b000000000c0000008451515151515151515151\
    5151515151510000000152525252525252525252525252525252525252525252\
    5252525252525252525253535353535353535353535353535353535353535353\
    5353535353535353535354545454545454545454545454545454545454545454\
    5454545454545454545437373737373737373737373737373737";

/// A record's bytes around these fields, as version 2 frames them.
fn framed(fields: &[(u8, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (tag, value) in fields {
        body.push(*tag);
        body.extend_from_slice(&u32::try_from(value.len()).unwrap().to_be_bytes());
        body.extend_from_slice(value);
    }
    let mut bytes = b"CHAC".to_vec();
    bytes.push(2);
    bytes.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
    bytes.extend_from_slice(&body);
    bytes
}

#[test]
fn a_record_with_keys_pending_keeps_its_bytes() {
    let fixture = hex::decode(PENDING_RECORD).unwrap();
    // The version every build since the hybrid keys reads.
    assert_eq!(fixture[4], 2);
    let account = record::decode_account(&id(1), &fixture).unwrap();
    assert!(account.key_unshown());
    let kept = account.pending_keys().unwrap();
    assert_eq!(kept.key.as_bytes(), &[0x51; 16]);
    assert_eq!(kept.epoch_key.as_bytes(), &[0x52; 32]);
    assert_eq!(kept.device, id(55));
    assert_eq!(state(&account), fixture);
}

#[test]
fn a_version_1_record_reads_as_signed_out() {
    let fixture = hex::decode(VERSION_1_PENDING_RECORD).unwrap();
    let account = record::decode_account(&id(1), &fixture).unwrap();
    assert_eq!(state(&account), state(&Account::empty(id(1))));
    // A version 1 record of any shape, even one that would not parse at
    // version 2, reads the same.
    let mut bytes = state(&Account::empty(id(1)));
    bytes[4] = 1;
    bytes.extend_from_slice(&[12, 0, 0, 0, 1, 0]);
    let body = u32::try_from(bytes.len() - 9).unwrap();
    bytes[5..9].copy_from_slice(&body.to_be_bytes());
    let account = record::decode_account(&id(1), &bytes).unwrap();
    assert_eq!(state(&account), state(&Account::empty(id(1))));
}

#[test]
fn a_machine_with_a_version_1_record_is_signed_out_and_writes_version_2() {
    let (keychain, store) = filled(usize::MAX);
    let name = head_name(&id(1));
    let mut bytes = keychain.items()[&name].clone();
    bytes[4] = 1;
    keychain.tamper(&name, Some(bytes));
    let account = reopen(&keychain).unwrap().unwrap();
    assert_eq!(account.id(), &id(1));
    assert!(account.tokens().is_none());
    assert!(account.key().is_none() && account.device_keys().is_none());
    assert!(account.trusted().is_none());
    store.update(&id(1), |a| fill(a, 2, 'b')).unwrap();
    assert_eq!(keychain.items()[&name][4], record::ACCOUNT_VERSION);
    let account = reopen(&keychain).unwrap().unwrap();
    assert_eq!(account.tokens().unwrap().access(), tokens('b').access());
}

#[test]
fn a_build_before_the_mark_reads_and_keeps_a_record_with_it() {
    // A build that knows tags 1 to 10 reads every other tag as unknown,
    // keeps it, and writes it back after the fields it knows.
    let fixture = hex::decode(PENDING_RECORD).unwrap();
    let fields = record::fields(&fixture);
    let (known, new): (Vec<_>, Vec<_>) = fields.iter().partition(|(tag, _)| *tag <= 10);
    assert_eq!(
        new.iter().map(|(tag, _)| *tag).collect::<Vec<_>>(),
        [11, 12]
    );
    let mut earlier = record::decode_account(&id(1), &framed(&known)).unwrap();
    assert!(!earlier.key_unshown() && earlier.pending_keys().is_none());
    assert_eq!(earlier.highest_seen(), 0);
    earlier.unknown = new
        .iter()
        .map(|(tag, value)| (*tag, Zeroizing::new(value.to_vec())))
        .collect();
    earlier.remember_removed(&{
        let mut removed = RemovedDevices::default();
        removed.insert(id(77));
        removed
    });

    // What it writes back still carries the mark and the pending keys.
    let written = state(&earlier);
    let again = record::decode_account(&id(1), &written).unwrap();
    assert!(again.key_unshown());
    assert_eq!(again.pending_keys().unwrap().key.as_bytes(), &[0x51; 16]);
    assert!(again.removed().contains(&id(77)));
}

#[test]
fn a_malformed_mark_or_pending_field_is_refused() {
    let mut account = Account::empty(id(1));
    account.set_pending_keys(pending());
    let good = state(&account);
    for cut in [1, 16, 100] {
        let mut bytes = good.clone();
        bytes.truncate(bytes.len() - cut);
        let body = u32::try_from(bytes.len() - 9).unwrap();
        bytes[5..9].copy_from_slice(&body.to_be_bytes());
        assert!(record::decode_account(&id(1), &bytes).is_err(), "{cut}");
    }
    let mut bytes = state(&Account::empty(id(1)));
    bytes.extend_from_slice(&[11, 0, 0, 0, 1, 0]);
    let body = u32::try_from(bytes.len() - 9).unwrap();
    bytes[5..9].copy_from_slice(&body.to_be_bytes());
    assert!(record::decode_account(&id(1), &bytes).is_err());

    // Framed well, with a pending field a byte short or a byte long.
    let fields = record::fields(&good);
    for length in [163, 165] {
        let mut value = fields
            .iter()
            .find(|(tag, _)| *tag == 12)
            .unwrap()
            .1
            .to_vec();
        value.resize(length, 0);
        let others = fields.iter().filter(|(tag, _)| *tag != 12).copied();
        let bytes = framed(&others.chain([(12, &value[..])]).collect::<Vec<_>>());
        assert_eq!(
            record::decode_account(&id(1), &bytes).unwrap_err(),
            record::Unreadable::Corrupt,
            "{length}"
        );
    }
}

#[test]
fn debug_shows_no_pending_secret() {
    let mut account = Account::empty(id(1));
    account.set_pending_keys(pending());
    let shown = format!("{account:?} {account:#?}");
    for byte in [0x51u8, 0x52, 0x53, 0x54] {
        let listed = vec![byte.to_string(); 4].join(", ");
        let hex = format!("{byte:02x}").repeat(8);
        assert!(!shown.contains(&listed), "{byte}");
        assert!(!shown.to_lowercase().contains(&hex), "{byte}");
    }
}

/// The removed-device field was part of the first version, including in
/// the build before machine removal. A minimal frozen record names device 3.
const REMOVAL_RECORD: &str = "434841430200000033010000001001010101010101010101010101010101060000000400000000070000001003030303030303030303030303030303";

#[test]
fn removed_ids_read_in_both_record_versions_without_new_fields() {
    let bytes = hex::decode(REMOVAL_RECORD).unwrap();
    let mut record = record::decode_account(&id(1), &bytes).unwrap();
    assert!(record.removed().contains(&id(3)));
    assert_eq!(state(&record), bytes);
    // The preceding build knows all three tags and writes the same frame.
    let fields = record::fields(&bytes);
    assert_eq!(
        fields.iter().map(|(tag, _)| *tag).collect::<Vec<_>>(),
        [1, 6, 7]
    );
    assert_eq!(framed(&fields), bytes);
    let mut removed = RemovedDevices::default();
    removed.insert(id(4));
    record.remember_removed(&removed);
    let written = state(&record);
    let read = record::decode_account(&id(1), &written).unwrap();
    assert!(read.removed().contains(&id(3)) && read.removed().contains(&id(4)));
}

const PENDING_DEVICE_RECORD: &str = "43484143020000009801000000100101010101010101010101010101010106000000040000000007000000000d0000007003030303030303030303030303030303111111111111111111111111111111111111111111111111111111111111111122222222222222222222222222222222222222222222222222222222222222222323232323232323232323232323232323232323232323232323232323232323";

#[test]
fn pending_registration_reads_in_the_build_before_and_survives_its_write() {
    let bytes = hex::decode(PENDING_DEVICE_RECORD).unwrap();
    let record = record::decode_account(&id(1), &bytes).unwrap();
    let pending = record.pending_device.as_ref().unwrap();
    assert_eq!(pending.device, id(3));
    assert_eq!(
        pending.keys.secrets().seeds(),
        ([0x11; 32], [0x22; 32], [0x23; 32])
    );
    assert_eq!(state(&record), bytes);
    let fields = record::fields(&bytes);
    let (known, new): (Vec<_>, Vec<_>) = fields.iter().partition(|(tag, _)| *tag <= 12);
    let mut previous = record::decode_account(&id(1), &framed(&known)).unwrap();
    assert!(previous.pending_device.is_none());
    previous.unknown = new
        .iter()
        .map(|(tag, value)| (*tag, Zeroizing::new(value.to_vec())))
        .collect();
    assert_eq!(state(&previous), bytes);
    let mut read = record::decode_account(&id(1), &state(&previous)).unwrap();
    assert_eq!(read.pending_device.as_ref().unwrap().device, id(3));
    read.drop_session();
    assert!(read.pending_device.is_none());
}

#[cfg(all(
    any(target_os = "macos", target_os = "windows", target_os = "linux"),
    not(target_env = "musl")
))]
#[test]
fn a_fresh_sign_in_can_set_up_after_the_user_retires_a_reset_accounts_keys() {
    use crate::account_api::fake::machine::World;
    use crate::account_crypto::wire::{CreateKeys, Device, Platform};
    use crate::account_keys::{ask, set_up, Keys, ThisDevice};
    let world = World::new();
    let account = *world.record().id();
    let api = world.api();
    world
        .fake
        .answer(404, &serde_json::json!({"error":"no_keys"}));
    assert_eq!(ask(&api, &world.store, &account).unwrap(), Keys::Gone);
    let record = world.record();
    let refresh = Zeroizing::new(record.tokens().unwrap().refresh().to_string());
    world
        .store
        .retire_keys(&account, record.trusted().unwrap())
        .unwrap();
    world.fake.serve(|sent| {
        if sent.method == crate::account_signin::http::Method::Get {
            Ok((
                404,
                serde_json::to_vec(&serde_json::json!({"error":"no_keys"})).unwrap(),
            ))
        } else {
            let request: CreateKeys = serde_json::from_slice(sent.body.as_ref().unwrap()).unwrap();
            Ok((
                201,
                serde_json::to_vec(&Device {
                    id: request.device.certificate.device_id,
                    certificate: request.device.certificate,
                    platform: request.device.platform,
                    chord_version: request.device.chord_version,
                    label: request.device.label,
                    registered: 1,
                    last_seen: 1,
                    current: true,
                    added_by: None,
                    collects_messages: false,
                    collects_parts: false,
                })
                .unwrap(),
            ))
        }
    });
    let device = ThisDevice {
        id: crate::account_api::fake::machine::id(2),
        name: "machine",
        platform: Platform::Macos,
    };
    assert_eq!(
        set_up(&api, &world.store, &account, &device).unwrap(),
        Keys::Made
    );
    assert_eq!(world.record().tokens().unwrap().refresh(), refresh.as_str());
    assert_eq!(world.record().highest_seen(), 1);
}

/// A record noting one pairing started here, device 3's id standing in for
/// its pairing id, at 0x1000, its seal opened.
const STARTED_PAIRINGS_RECORD: &str = "43484143020000004101000000100101010101010101010101010101010106000000040000000007000000000e0000001903030303030303030303030303030303000000000000100001";

#[test]
fn started_pairings_read_in_the_build_before_and_survive_its_write() {
    let bytes = hex::decode(STARTED_PAIRINGS_RECORD).unwrap();
    let record = record::decode_account(&id(1), &bytes).unwrap();
    assert_eq!(record.started_pairings().opened(), vec![id(3)]);
    assert_eq!(state(&record), bytes);
    // The build before knows tags up to 13 and keeps the rest as it read them.
    let fields = record::fields(&bytes);
    let (known, new): (Vec<_>, Vec<_>) = fields.iter().partition(|(tag, _)| *tag <= 13);
    let mut previous = record::decode_account(&id(1), &framed(&known)).unwrap();
    assert!(previous.started_pairings().is_empty());
    previous.unknown = new
        .iter()
        .map(|(tag, value)| (*tag, Zeroizing::new(value.to_vec())))
        .collect();
    assert_eq!(state(&previous), bytes);
    let mut read = record::decode_account(&id(1), &state(&previous)).unwrap();
    read.drop_session();
    assert_eq!(read.started_pairings().opened(), vec![id(3)]);
}

#[test]
fn a_malformed_started_pairing_is_refused() {
    for value in [&[0u8; 24][..], &[[0u8; 24].as_slice(), &[2]].concat()] {
        let bytes = framed(&[(1, id(1).as_bytes()), (6, &[0; 4]), (14, value)]);
        assert!(record::decode_account(&id(1), &bytes).is_err());
    }
}

#[test]
fn three_pairings_that_did_not_join_stop_the_next_for_an_hour() {
    use super::pairings::{StartedPairings, WINDOW};
    let mut notes = StartedPairings::default();
    notes.start(id(3), 100);
    notes.start(id(4), 200);
    assert_eq!(notes.blocked_until(300), None);
    notes.start(id(5), 300);
    notes.forget(&id(5));
    assert_eq!(notes.blocked_until(300), None);
    notes.start(id(6), 400);
    notes.open(&id(6));
    assert_eq!(notes.blocked_until(400), None);
    notes.start(id(7), 500);
    assert_eq!(notes.blocked_until(500), Some(100 + WINDOW));
    assert_eq!(notes.blocked_until(100 + WINDOW - 1), Some(100 + WINDOW));
    assert_eq!(notes.blocked_until(100 + WINDOW), None);
    notes.start(id(8), 100 + WINDOW);
    assert_eq!(notes.blocked_until(100 + WINDOW), Some(200 + WINDOW));
    assert_eq!(notes.opened(), vec![id(6)]);
}

/// A record noting one pairing answered here and not seen to end: pairing
/// 3, joining device 5, answered at 0x2000.
const APPROVALS_RECORD: &str = "43484143020000005101000000100101010101010101010101010101010106000000040000000007000000000f000000290303030303030303030303030303030305050505050505050505050505050505000000000000200000";

#[test]
fn approvals_read_in_the_build_before_and_survive_its_write() {
    let bytes = hex::decode(APPROVALS_RECORD).unwrap();
    let record = record::decode_account(&id(1), &bytes).unwrap();
    let approval = record.approvals().get(&id(3)).unwrap();
    assert_eq!((approval.joiner, approval.answered), (id(5), 0x2000));
    assert_eq!(state(&record), bytes);
    let fields = record::fields(&bytes);
    let (known, new): (Vec<_>, Vec<_>) = fields.iter().partition(|(tag, _)| *tag <= 13);
    let mut previous = record::decode_account(&id(1), &framed(&known)).unwrap();
    assert!(previous.approvals().is_empty());
    previous.unknown = new
        .iter()
        .map(|(tag, value)| (*tag, Zeroizing::new(value.to_vec())))
        .collect();
    assert_eq!(state(&previous), bytes);
    let bad = framed(&[(1, id(1).as_bytes()), (6, &[0; 4]), (15, &[0; 40])]);
    assert!(record::decode_account(&id(1), &bad).is_err());
    let mut flag = [0; 41];
    flag[40] = 2;
    let bad = framed(&[(1, id(1).as_bytes()), (6, &[0; 4]), (15, &flag)]);
    assert!(record::decode_account(&id(1), &bad).is_err());
}

/// A record holding nothing live, with one set of keys retired for a reset:
/// key 0x0a.., unshown, trusted at epoch 1 under an ASPK whose two halves
/// are 0x0b.., highest epoch 1, and the key of epoch 1, 0x0c...
fn retired_record() -> Vec<u8> {
    hex::decode(
        [
            "43484143020000082901000000100101010101010101010101010101010106000000040000000007\
             000000001000000801030a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a00000001",
            &"0b".repeat(32 + 1952),
            "0000000100000001000000010c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c",
        ]
        .concat(),
    )
    .unwrap()
}

#[test]
fn retired_keys_read_in_the_build_before_and_survive_its_write() {
    let bytes = retired_record();
    let record = record::decode_account(&id(1), &bytes).unwrap();
    assert!(record.key().is_none() && record.trusted().is_none());
    assert_eq!(record.highest_seen(), 0);
    let [retired] = record.retired() else {
        panic!("one set of keys retired");
    };
    assert_eq!(retired.key.as_ref().unwrap().as_bytes(), &[0x0a; 16]);
    assert!(retired.unshown);
    assert_eq!(retired.trusted, chain(1, 0x0b));
    assert_eq!(retired.highest_seen, 1);
    let epochs = retired.epoch_keys.as_ref().unwrap();
    assert_eq!(epochs.latest().epoch(), 1);
    assert_eq!(epochs.latest().as_bytes(), &[0x0c; 32]);
    assert!(!format!("{record:?}").contains("0a, 0a"));
    assert_eq!(state(&record), bytes);
    let fields = record::fields(&bytes);
    let (known, new): (Vec<_>, Vec<_>) = fields.iter().partition(|(tag, _)| *tag <= 13);
    let mut previous = record::decode_account(&id(1), &framed(&known)).unwrap();
    assert!(previous.retired().is_empty());
    previous.unknown = new
        .iter()
        .map(|(tag, value)| (*tag, Zeroizing::new(value.to_vec())))
        .collect();
    assert_eq!(state(&previous), bytes);
    let entry = &fields.iter().find(|(tag, _)| *tag == 16).unwrap().1;
    let mut flags = entry.to_vec();
    flags[0] = 4;
    let mut short = entry.to_vec();
    short.pop();
    for bad in [flags, short] {
        let bad = framed(&[(1, id(1).as_bytes()), (6, &[0; 4]), (16, &bad)]);
        assert!(record::decode_account(&id(1), &bad).is_err());
    }
}

/// A record with one replaced registration still to delete: device 3.
const SUPERSEDED_RECORD: &str = "4348414302000000380100000010010101010101010101010101010101010600000004000000070700000000110000001003030303030303030303030303030303";

#[test]
fn superseded_registrations_read_in_the_build_before_and_survive_its_write() {
    let bytes = hex::decode(SUPERSEDED_RECORD).unwrap();
    let record = record::decode_account(&id(1), &bytes).unwrap();
    assert_eq!(record.superseded, vec![id(3)]);
    assert_eq!(state(&record), bytes);
    let fields = record::fields(&bytes);
    let (known, new): (Vec<_>, Vec<_>) = fields.iter().partition(|(tag, _)| *tag <= 13);
    let mut previous = record::decode_account(&id(1), &framed(&known)).unwrap();
    assert!(previous.superseded.is_empty());
    previous.unknown = new
        .iter()
        .map(|(tag, value)| (*tag, Zeroizing::new(value.to_vec())))
        .collect();
    assert_eq!(state(&previous), bytes);
    let bad = framed(&[(1, id(1).as_bytes()), (6, &[0; 4]), (17, &[0; 17])]);
    assert!(record::decode_account(&id(1), &bad).is_err());
}

#[test]
fn a_ticket_time_reads_in_the_build_before_and_survives_its_write() {
    let mut account = Account::empty(id(1));
    account.set_device(id(3), DeviceKeys::generate());
    account.set_ticket_time(Some(0x1122_3344_5566));
    let bytes = record::encode_account(&account).to_vec();
    let record = record::decode_account(&id(1), &bytes).unwrap();
    assert_eq!(record.ticket_time(), Some(0x1122_3344_5566));
    assert_eq!(state(&record), bytes);
    let fields = record::fields(&bytes);
    let (known, new): (Vec<_>, Vec<_>) = fields.iter().partition(|(tag, _)| *tag <= 20);
    let mut previous = record::decode_account(&id(1), &framed(&known)).unwrap();
    assert_eq!(previous.ticket_time(), None);
    previous.unknown = new
        .iter()
        .map(|(tag, value)| (*tag, Zeroizing::new(value.to_vec())))
        .collect();
    assert_eq!(state(&previous), bytes);
    let bad = framed(&[(1, id(1).as_bytes()), (6, &[0; 4]), (21, &[0; 7])]);
    assert!(record::decode_account(&id(1), &bad).is_err());
}

#[test]
fn a_device_has_its_own_ticket_time() {
    let mut account = Account::empty(id(1));
    account.set_device(id(3), DeviceKeys::generate());
    account.set_ticket_time(Some(90));
    account.set_device(id(3), DeviceKeys::generate());
    assert_eq!(account.ticket_time(), Some(90));
    account.set_device(id(4), DeviceKeys::generate());
    assert_eq!(account.ticket_time(), None);
}

#[test]
fn retiring_keys_keeps_a_pending_registration_to_remove() {
    let mut account = Account::empty(id(1));
    set_epoch(&mut account, 1).unwrap();
    account.pending_device = Some(PendingDevice {
        device: id(3),
        keys: DeviceKeys::generate(),
    });
    account.retire_keys();
    assert!(account.pending_device.is_none());
    assert_eq!(account.superseded, vec![id(3)]);
    assert!(account.removed().contains(&id(3)));
    assert_eq!(account.retired().len(), 1);
}

#[test]
fn chord_remote_keeps_its_items_where_they_can_be_kept() {
    let locked = || Probe::Refused(KeychainError::Locked("locked".into()));
    let absent = || Probe::Refused(KeychainError::Unavailable("no service".into()));
    let answered = |holds| Probe::Answered { holds };
    for marked in [false, true] {
        // Files that hold an account are where it is, whatever else answers.
        for probed in [answered(true), answered(false), locked(), absent()] {
            assert_eq!(remote_place(true, marked, Some(&probed)), Place::Files);
        }
        assert_eq!(remote_place(true, marked, None), Place::Files);
    }
    // A machine that has not chosen uses a keychain that can be written,
    // holding an account or not.
    assert_eq!(
        remote_place(false, false, Some(&answered(true))),
        Place::System
    );
    assert_eq!(
        remote_place(false, false, Some(&answered(false))),
        Place::System
    );
    // A locked, refusing or missing keychain, or none in the build, means
    // files.
    assert_eq!(remote_place(false, false, Some(&locked())), Place::Files);
    assert_eq!(remote_place(false, false, Some(&absent())), Place::Files);
    assert_eq!(remote_place(false, false, None), Place::Files);
    // A machine whose sign-in chose the keychain reads it, locked or not.
    for probed in [answered(true), locked()] {
        assert_eq!(remote_place(false, true, Some(&probed)), Place::System);
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_sign_in_writes_to_the_keychain_to_learn_whether_it_can() {
    let keychain = MemoryKeychain::default();
    assert_eq!(
        probe(&keychain, Use::SignIn),
        Probe::Answered { holds: false }
    );
    assert!(
        keychain.items().is_empty(),
        "the probe leaves nothing behind"
    );

    // Reads answer and writes fail, as a locked keychain may do.
    keychain.stop_after(Some(0));
    assert_eq!(
        probe(&keychain, Use::Read),
        Probe::Answered { holds: false }
    );
    assert!(matches!(probe(&keychain, Use::SignIn), Probe::Refused(_)));

    // One that holds an account is not written to.
    keychain.tamper(INDEX_ITEM, Some(b"index".to_vec()));
    assert_eq!(
        probe(&keychain, Use::SignIn),
        Probe::Answered { holds: true }
    );

    keychain.refuse(Some(KeychainError::Locked("locked".into())));
    assert_eq!(
        probe(&keychain, Use::Read),
        Probe::Refused(KeychainError::Locked("locked".into()))
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod remote_choice {
    use super::*;
    use crate::account_store::keychain::FileKeychain;

    fn place(files: &FileKeychain, system: &MemoryKeychain, purpose: Use) -> Place {
        choose_remote_place(files, Ok(system), purpose).unwrap()
    }

    fn locked(system: &MemoryKeychain) {
        system.refuse(Some(KeychainError::Locked("locked".into())));
    }

    #[test]
    fn a_locked_keychain_at_sign_in_means_files_that_stay_the_place() {
        let scratch = crate::scratch::Scratch::new("remote-choice");
        let files = FileKeychain::new(&scratch.path().join("account")).unwrap();
        let system = MemoryKeychain::default();
        locked(&system);
        assert_eq!(place(&files, &system, Use::SignIn), Place::Files);
        files.set(INDEX_ITEM, b"index").unwrap();
        // The keychain unlocks; the machine keeps reading its files.
        system.refuse(None);
        assert_eq!(place(&files, &system, Use::Read), Place::Files);
        assert_eq!(place(&files, &system, Use::SignIn), Place::Files);
        assert!(system.items().is_empty());
    }

    #[test]
    fn a_keychain_that_can_be_written_at_sign_in_stays_the_place_when_it_locks() {
        let scratch = crate::scratch::Scratch::new("remote-choice");
        let files = FileKeychain::new(&scratch.path().join("account")).unwrap();
        let system = MemoryKeychain::default();
        assert_eq!(place(&files, &system, Use::SignIn), Place::System);
        locked(&system);
        assert_eq!(place(&files, &system, Use::Read), Place::System);
        assert!(files.get(INDEX_ITEM).unwrap().is_none());
    }

    #[test]
    fn a_keychain_that_reads_but_cannot_be_written_means_files_at_sign_in() {
        let scratch = crate::scratch::Scratch::new("remote-choice");
        let files = FileKeychain::new(&scratch.path().join("account")).unwrap();
        let system = MemoryKeychain::default();
        system.stop_after(Some(0));
        assert_eq!(place(&files, &system, Use::SignIn), Place::Files);
        assert!(files.get(SYSTEM_MARK).unwrap().is_none());
    }

    #[test]
    fn a_machine_that_has_chosen_nothing_reads_files_while_the_keychain_is_locked() {
        let scratch = crate::scratch::Scratch::new("remote-choice");
        let files = FileKeychain::new(&scratch.path().join("account")).unwrap();
        let system = MemoryKeychain::default();
        locked(&system);
        assert_eq!(place(&files, &system, Use::Read), Place::Files);
        assert!(files.get(SYSTEM_MARK).unwrap().is_none());
        let missing = choose_remote_place(
            &files,
            Err(KeychainError::Unavailable("no service".into())),
            Use::SignIn,
        );
        assert_eq!(missing.unwrap(), Place::Files);
    }
}

fn phone_finish() -> PhoneFinish {
    PhoneFinish {
        pairing: id(61),
        poll_secret: Zeroizing::new([0x62; 32]),
        certificate: DeviceCertificate {
            account_id: id(1),
            device_id: id(63),
            dsk: SigningPublicKey {
                ed25519: Fixed::from([0x64; 32]),
                ml_dsa_65: Fixed::from([0x65; 1952]),
            },
            dxk: Fixed::from([0x66; 1216]),
            created: 0x0102_0304_0506_0708,
            signature: HybridSignature {
                ed25519: Fixed::from([0x67; 64]),
                ml_dsa_65: Fixed::from([0x68; 3309]),
            },
        },
    }
}

#[test]
fn a_phones_unfinished_pairing_comes_back_after_a_restart_and_goes_when_taken() {
    for limit in LIMITS {
        let keychain = MemoryKeychain::with_limit(limit);
        let store = open(keychain.clone());
        store.enter(&id(1)).unwrap();
        store
            .update(&id(1), |a| {
                a.set_phone_finish(phone_finish());
                Ok(())
            })
            .unwrap();
        let account = reopen(&keychain).unwrap().unwrap();
        let kept = account.phone_finish().unwrap();
        let want = phone_finish();
        assert_eq!(kept.pairing, want.pairing);
        assert_eq!(*kept.poll_secret, *want.poll_secret);
        let (got, want) = (&kept.certificate, &want.certificate);
        assert_eq!(got.account_id, want.account_id);
        assert_eq!(got.device_id, want.device_id);
        assert_eq!(got.dsk.ed25519.as_bytes(), want.dsk.ed25519.as_bytes());
        assert_eq!(got.dsk.ml_dsa_65.as_bytes(), want.dsk.ml_dsa_65.as_bytes());
        assert_eq!(got.dxk.as_bytes(), want.dxk.as_bytes());
        assert_eq!(got.created, want.created);
        assert_eq!(
            got.signature.ed25519.as_bytes(),
            want.signature.ed25519.as_bytes()
        );
        assert_eq!(
            got.signature.ml_dsa_65.as_bytes(),
            want.signature.ml_dsa_65.as_bytes()
        );
        let bytes = state(&account);
        let fields = record::fields(&bytes);
        assert_eq!(fields.iter().filter(|(tag, _)| *tag == 22).count(), 1);

        store
            .update(&id(1), |a| {
                a.take_phone_finish();
                Ok(())
            })
            .unwrap();
        let account = reopen(&keychain).unwrap().unwrap();
        assert!(account.phone_finish().is_none());
        assert!(record::fields(&state(&account))
            .iter()
            .all(|(tag, _)| *tag != 22));
        for value in keychain.items().values() {
            assert!(!value.windows(32).any(|w| w == [0x62; 32]));
        }
    }
}

#[test]
fn a_phones_unfinished_pairing_reads_in_the_build_before_and_a_malformed_one_is_refused() {
    let mut account =
        record::decode_account(&id(1), &framed(&[(1, id(1).as_bytes()), (6, &[0; 4])])).unwrap();
    account.set_phone_finish(phone_finish());
    let bytes = state(&account);
    let fields = record::fields(&bytes);
    let (known, new): (Vec<_>, Vec<_>) = fields.iter().partition(|(tag, _)| *tag <= 20);
    let mut previous = record::decode_account(&id(1), &framed(&known)).unwrap();
    assert!(previous.phone_finish().is_none());
    previous.unknown = new
        .iter()
        .map(|(tag, value)| (*tag, Zeroizing::new(value.to_vec())))
        .collect();
    assert_eq!(state(&previous), bytes);
    let read = record::decode_account(&id(1), &state(&previous)).unwrap();
    assert_eq!(read.phone_finish().unwrap().pairing, id(61));

    let value = fields.iter().find(|(tag, _)| *tag == 22).unwrap().1;
    for bad in [&value[..value.len() - 1], &[value, &[0]].concat()[..]] {
        let bytes = framed(&[(1, id(1).as_bytes()), (6, &[0; 4]), (22, bad)]);
        assert!(record::decode_account(&id(1), &bytes).is_err());
    }
}

#[test]
fn trusting_a_chain_end_without_keys_refuses_what_set_chain_refuses() {
    let mut account = Account::empty(id(1));
    assert_eq!(account.trust(chain(0, 0x33)), Err(Error::NoEpoch));
    account.trust(chain(2, 0x33)).unwrap();
    assert_eq!(account.trusted(), Some(&chain(2, 0x33)));
    assert_eq!(account.highest_seen(), 2);
    assert!(account.epoch_keys().is_none());
    assert_eq!(
        account.trust(chain(1, 0x33)),
        Err(Error::Rollback { epoch: 1, seen: 2 })
    );
    assert_eq!(
        account.trust(chain(2, 0x44)),
        Err(Error::OtherKey { epoch: 2 })
    );
    account.trust(chain(2, 0x33)).unwrap();
    // The keys opened at it later go beside it; a later end must match them.
    account.set_chain(chain(2, 0x33), epoch_keys(2)).unwrap();
    assert_eq!(
        account.trust(chain(3, 0x55)),
        Err(Error::Mismatch {
            trusted: 3,
            keys: 2
        })
    );
    assert_eq!(account.trusted(), Some(&chain(2, 0x33)));
    // What is trusted without keys reads back the same after a restart.
    let mut bare = Account::empty(id(1));
    bare.set_device(id(5), DeviceKeys::generate());
    bare.trust(chain(4, 0x66)).unwrap();
    let read = record::decode_account(&id(1), &state(&bare)).unwrap();
    assert_eq!(read.trusted(), Some(&chain(4, 0x66)));
    assert_eq!(read.highest_seen(), 4);
    assert!(read.epoch_keys().is_none());
}

#[test]
fn a_phone_owned_namespace_wipes_records_without_an_index() {
    struct PhoneOwned(MemoryKeychain);
    impl Keychain for PhoneOwned {
        fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
            self.0.get(name)
        }
        fn set(&self, name: &str, value: &[u8]) -> Result<(), KeychainError> {
            self.0.set(name, value)
        }
        fn delete(&self, name: &str) -> Result<(), KeychainError> {
            self.0.delete(name)
        }
        fn item_limit(&self) -> usize {
            self.0.item_limit()
        }
        fn clear_service(&self, retain: &[&str]) -> Option<Result<(), KeychainError>> {
            Some((|| {
                for name in self.0.items().keys() {
                    if !retain.contains(&name.as_str()) {
                        self.0.delete(name)?;
                    }
                }
                Ok(())
            })())
        }
    }
    for limit in LIMITS {
        let (chain, store) = filled(limit);
        chain.tamper(INDEX_ITEM, Some(b"damaged".to_vec()));
        let phone = AccountStore::new(PhoneOwned(chain.clone()), store.folder());
        phone.cancel_phone().unwrap();
        phone.wipe_phone().unwrap();
        assert_eq!(
            chain.items().keys().cloned().collect::<Vec<_>>(),
            ["phone-cancelling"]
        );
        phone.phone_cancelled().unwrap();
        assert!(chain.items().is_empty());
    }
}

#[test]
fn a_missing_index_is_not_proof_that_an_unenumerable_phone_namespace_is_empty() {
    let (chain, store) = filled(usize::MAX);
    let access = Arc::new(Access::new(id(1), id(9), Arc::new(|| {})));
    store.watch_access(&access);
    chain.tamper(INDEX_ITEM, None);
    assert!(matches!(store.wipe_phone(), Err(Error::RecordsMayRemain)));
    assert!(access.removed().is_none());
    assert!(store.phone_unwiped().unwrap());
    assert!(matches!(store.wipe_phone(), Err(Error::RecordsMayRemain)));
    assert!(chain.items().len() > 1);
}

#[test]
fn changing_accounts_ends_access_when_entered_or_seen_in_the_index() {
    for enter_here in [true, false] {
        let (chain, store) = filled(usize::MAX);
        let access = Arc::new(Access::new(id(1), id(9), Arc::new(|| {})));
        store.watch_access(&access);
        if enter_here {
            store.enter(&id(2)).unwrap();
        } else {
            open(chain).enter(&id(2)).unwrap();
            assert!(access.removed().is_some());
            store.load().unwrap();
        }
        assert!(access.removed().is_none());
    }
}

#[test]
fn device_keys_keep_access_while_tokens_are_absent() {
    let store = open(MemoryKeychain::default());
    store.enter(&id(1)).unwrap();
    store
        .update(&id(1), |record| {
            record.set_device(id(9), DeviceKeys::generate());
            Ok(())
        })
        .unwrap();
    let access = Arc::new(Access::new(id(1), id(9), Arc::new(|| {})));
    store.watch_access(&access);
    store.load().unwrap();
    assert!(access.removed().is_some());
}

#[test]
fn a_local_removal_stops_the_next_submission() {
    let (_, store) = filled(usize::MAX);
    let access = Arc::new(Access::new(id(1), id(9), Arc::new(|| {})));
    store.watch_access(&access);
    let peer = id(6);
    assert_eq!(access.submit(Some(peer), || 1), Some(1));
    store
        .update(&id(1), |record| {
            let mut gone = RemovedDevices::default();
            gone.insert(peer);
            record.remember_removed(&gone);
            Ok(())
        })
        .unwrap();
    assert_eq!(access.submit(Some(peer), || 2), None);
    assert_eq!(access.submit(Some(id(7)), || 3), Some(3));
    store.wipe().unwrap();
    assert_eq!(access.submit(Some(id(7)), || 4), None);
}

#[test]
fn phone_background_work_waits_for_confirmation_and_cleanup() {
    let home = Scratch::new("phone-background");
    let chain = MemoryKeychain::default();
    let store = AccountStore::new(chain.clone(), home.path());
    assert!(!store.phone_background_blocked());
    for name in ["phone-confirmation", "phone-cancelling", "phone-unwiped"] {
        chain.tamper(name, Some(vec![1]));
        assert!(store.phone_background_blocked());
        chain.tamper(name, None);
        chain.refuse_item(name, Some(KeychainError::Locked("locked".into())));
        assert!(store.phone_background_blocked());
        chain.refuse_item(name, None);
        assert!(!store.phone_background_blocked());
    }
    std::fs::write(
        store.folder().join(AccountStore::PHONE_LEAVING),
        b"sign-out",
    )
    .unwrap();
    assert!(store.phone_background_blocked());
}
