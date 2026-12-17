use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::account_api::fake::machine::{id, World};
use crate::account_api::fake::server::Server;
use crate::account_crypto::device::certify;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring;
use crate::account_crypto::removals::RemovalLog;
use crate::account_crypto::wire::{
    AccountKeys, CloseReason, Device, DeviceList, RelayConfig, RemovalPage, SigningPublicKey,
};
use crate::account_devices;
use crate::account_signin::{http::Method, UnkeptKey};
use crate::relay_client::{
    read_peers, removals_path, save_removals, ClientAccount, HostAccount, Identity, KeptRemovals,
    Peers, Token, Unready,
};

/// The account of `w` with this machine, device 2, and devices 3 and 4
/// registered, and the keys device 4 signs with.
fn account(w: &World) -> (Server, Signer) {
    let server = Server::default();
    server.serve(&w.fake);
    let record = w.record();
    let secrets = record.key().unwrap().derive(&id(1));
    let keys = DeviceKeys::generate();
    let mut fourth = w.device(4, "fourth");
    fourth.certificate = certify(
        &secrets.ask,
        &id(1),
        &id(4),
        &keys.dsk_public(),
        &keys.dxk_public(),
        15,
    );
    let mut state = server.state();
    state.keys = Some(AccountKeys {
        aspk: secrets.aspk(),
        keyring: keyring::seal(&secrets.kek, &id(1), record.epoch_keys().unwrap()),
        rotations: Vec::new(),
    });
    for device in [w.device(2, "second"), w.device(3, "third"), fourth] {
        state.devices.insert(device.id, device);
    }
    drop(state);
    let signer = Signer {
        keys,
        reader: Reader {
            account: id(1),
            device: id(4),
            aspk: secrets.aspk(),
            removed_here: Default::default(),
            own: None,
        },
        folder: w.store.folder().to_path_buf(),
    };
    (server, signer)
}

/// Puts `device` back in the list, as a server that hides its removal.
fn list_again(server: &Server, device: Device) {
    let mut state = server.state();
    state.removed.remove(&device.id);
    state.devices.insert(device.id, device);
}

/// The account as a device that removed nothing itself reads it.
struct Other(ClientAccount);

impl HostAccount for Other {
    fn identity(&self) -> Result<Identity, Unready> {
        self.0.identity()
    }
    fn token(&self, stale: Option<&str>) -> Result<Token, Unready> {
        self.0.token(stale)
    }
    fn relay(&self) -> Result<RelayConfig, Unready> {
        self.0.relay()
    }
    fn devices(&self) -> Result<DeviceList, Unready> {
        self.0.devices()
    }
    fn removals(&self, after: u32) -> Result<RemovalPage, Unready> {
        self.0.removals(after)
    }
    fn removed_here(&self) -> Vec<Id> {
        Vec::new()
    }
    fn follow_keys(
        &self,
        from: &SigningPublicKey,
    ) -> Result<Option<Vec<SigningPublicKey>>, Unready> {
        self.0.follow_keys(from)
    }
}

/// Who may open a session, as another device of the account reads it.
fn peers(w: &World) -> Peers {
    let other = Other(ClientAccount::new(w.client.clone()));
    let me = other.identity().unwrap();
    let (peers, withheld) =
        read_peers(&other, &me, RemovalLog::default(), &mut Default::default()).unwrap();
    assert!(!withheld);
    peers
}

/// Who removed whom, once every statement of the log verifies.
fn verified(w: &World, server: &Server) -> Vec<(Id, Id)> {
    let aspk = w.record().trusted().unwrap().aspk.clone();
    let statements = server.state().removals.clone();
    let mut log = RemovalLog::default();
    let taken = log.take(&id(1), &[aspk], &statements);
    assert_eq!((taken.added, taken.refused), (statements.len(), None));
    statements.iter().map(|s| (s.by, s.removed)).collect()
}

fn asked(server: &Server, method: Method, path: &str) -> usize {
    let state = server.state();
    let calls = state.calls.iter();
    calls
        .filter(|(m, p)| (*m, p.as_str()) == (method, path))
        .count()
}

#[test]
fn a_removed_device_is_refused_by_another_that_is_still_shown_it() {
    let w = World::new();
    let (server, _) = account(&w);
    let third = server.state().devices[&id(3)].clone();
    assert!(peers(&w).allowed(&id(3)).is_ok());

    account_devices::remove(&w.client, &id(3)).unwrap();

    assert_eq!(verified(&w, &server), [(id(2), id(3))]);
    list_again(&server, third);
    let peers = peers(&w);
    assert_eq!(peers.allowed(&id(3)).unwrap_err(), CloseReason::Removed);
    assert!(peers.allowed(&id(4)).is_ok());
}

#[test]
fn removals_one_after_another_continue_the_log() {
    let w = World::new();
    let (server, _) = account(&w);
    account_devices::remove(&w.client, &id(3)).unwrap();
    account_devices::remove(&w.client, &id(4)).unwrap();
    assert_eq!(verified(&w, &server), [(id(2), id(3)), (id(2), id(4))]);
}

#[test]
fn a_removal_is_signed_again_when_another_came_in_between() {
    let w = World::new();
    let (server, fourth) = account(&w);
    let (hooked, left) = (server.clone(), AtomicBool::new(true));
    server.hook(move |sent| {
        if sent.method == Method::Delete && left.swap(false, Ordering::SeqCst) {
            remove_by(&hooked, &fourth, &id(9));
        }
    });

    account_devices::remove(&w.client, &id(3)).unwrap();

    assert_eq!(verified(&w, &server), [(id(4), id(9)), (id(2), id(3))]);
    let path = format!("devices/{}", id(3));
    assert_eq!(asked(&server, Method::Delete, &path), 2);
}

/// Adds a removal `by` makes of `device` to the server's log.
fn remove_by(server: &Server, by: &Signer, device: &Id) {
    let mut state = server.state();
    let mut statement = by.sign(&state.removal_head(), device);
    statement.by_certificate = Some(state.devices[&by.reader.device].certificate.clone());
    state.removals.push(statement);
}

#[test]
fn a_log_that_never_stands_still_fails_the_removal_and_removes_nothing() {
    let w = World::new();
    let (server, fourth) = account(&w);
    let hooked = server.clone();
    server.hook(move |sent| {
        if sent.method == Method::Delete {
            remove_by(&hooked, &fourth, &id(9));
        }
    });

    assert_eq!(
        account_devices::remove(&w.client, &id(3)),
        Err(account_devices::Error::Api(Error::DevicesChanged))
    );

    assert!(server.state().devices.contains_key(&id(3)));
    let path = format!("devices/{}", id(3));
    assert_eq!(asked(&server, Method::Delete, &path), ATTEMPTS as usize);
    assert!(w.record().removed().contains(&id(3)), "the intent is kept");
}

#[test]
fn a_machine_that_signs_out_signs_its_own_removal() {
    let w = World::new();
    let (server, _) = account(&w);
    let aspk = w.record().trusted().unwrap().aspk.clone();
    assert!(w.client.sign_out(UnkeptKey::Refuse).unwrap().removed);
    let statements = server.state().removals.clone();
    let mut log = RemovalLog::default();
    assert_eq!(log.take(&id(1), &[aspk], &statements).added, 1);
    assert_eq!((statements[0].by, statements[0].removed), (id(2), id(2)));
    assert!(log.removes(&id(2)));
}

#[test]
fn a_sign_out_whose_statement_is_refused_still_removes_the_machine() {
    let w = World::new();
    let (server, _) = account(&w);
    // Registered with other keys than the machine holds.
    let mut other = w.device(3, "second");
    other.id = id(2);
    server.state().devices.insert(id(2), other);
    assert!(w.client.sign_out(UnkeptKey::Refuse).unwrap().removed);
    let state = server.state();
    assert!(!state.devices.contains_key(&id(2)));
    assert!(state.removals.is_empty());
}

#[test]
fn signing_out_everywhere_signs_a_removal_of_each_device_its_own_last() {
    let w = World::new();
    let (server, _) = account(&w);
    let signer = Signer::of(&w.record(), &id(2), w.store.folder()).unwrap();
    sign_out_everywhere(&w.api(), Some(&signer), &(&w.store, id(1))).unwrap();
    assert_eq!(
        verified(&w, &server),
        [(id(2), id(3)), (id(2), id(4)), (id(2), id(2))]
    );
    assert!(server.state().signed_out);
}

#[test]
fn signing_out_everywhere_signs_no_second_set_when_a_device_came_in_between() {
    let w = World::new();
    let (server, _) = account(&w);
    let (hooked, fifth) = (server.clone(), w.device(5, "fifth"));
    server.hook(move |sent| {
        if sent.method == Method::Post {
            hooked.state().devices.insert(id(5), fifth.clone());
        }
    });
    let signer = Signer::of(&w.record(), &id(2), w.store.folder()).unwrap();
    sign_out_everywhere(&w.api(), Some(&signer), &(&w.store, id(1))).unwrap();
    // The statement of this machine's own removal has the last place, which
    // the fifth device's would need.
    assert!(server.state().signed_out);
    assert!(server.state().removals.is_empty());
    let path = "account/sign-out-everywhere";
    assert_eq!(asked(&server, Method::Post, path), 2);
}

#[test]
fn what_a_device_says_it_holds_does_not_count_once_all_are_signed_out() {
    let w = World::new();
    let (server, fourth) = account(&w);
    let theirs = by_fourth(&server, &fourth, &RemovalHead::EMPTY, &id(9));
    keep(&w, &[], &[(id(4), head_after(&id(1), &theirs))]);
    let signer = Signer::of(&w.record(), &id(2), w.store.folder()).unwrap();
    sign_out_everywhere(&w.api(), Some(&signer), &(&w.store, id(1))).unwrap();
    assert_eq!(server.state().removals.len(), 3);
}

#[test]
fn only_the_device_the_token_is_for_signs() {
    let w = World::new();
    assert!(Signer::of(&w.record(), &id(2), w.store.folder()).is_some());
    assert!(Signer::of(&w.record(), &id(3), w.store.folder()).is_none());
}

#[test]
fn a_head_at_the_last_seq_is_signed_after_without_a_panic() {
    let w = World::new();
    let signer = Signer::of(&w.record(), &id(2), w.store.folder()).unwrap();
    let head = RemovalHead {
        seq: u32::MAX,
        ..RemovalHead::EMPTY
    };
    assert!(!signer.sign(&head, &id(3)).follows(&head));
}

/// Keeps `log`, and the heads `wanted` other devices said they hold, as the
/// relay's client does for this machine.
fn keep(w: &World, log: &[RemovalStatement], wanted: &[(Id, RemovalHead)]) {
    let aspk = w.record().trusted().unwrap().aspk.clone();
    let mut held = RemovalLog::default();
    let taken = held.take(&id(1), std::slice::from_ref(&aspk), log);
    assert_eq!(taken.added, log.len());
    let kept = KeptRemovals {
        log: held,
        device: id(2),
        aspks: vec![aspk],
        wanted: wanted.iter().copied().collect(),
    };
    save_removals(&removals_path(w.store.folder()), &id(1), &kept).unwrap();
}

/// A statement of the fourth device's that removes `device` after `head`.
fn by_fourth(
    server: &Server,
    fourth: &Signer,
    head: &RemovalHead,
    device: &Id,
) -> RemovalStatement {
    let mut statement = fourth.sign(head, device);
    statement.by_certificate = Some(server.state().devices[&id(4)].certificate.clone());
    statement
}

/// A removal of `device` the server made up under a key no one holds.
fn forged(device: &Id) -> RemovalStatement {
    let keys = DeviceKeys::generate();
    let other = AccountKey::generate().derive(&id(1));
    let (dsk, dxk) = (keys.dsk_public(), keys.dxk_public());
    let head = RemovalHead::EMPTY;
    let mut statement = sign_removal(&keys, &id(1), &head, device, &id(8), 1);
    statement.by_certificate = Some(certify(&other.ask, &id(1), &id(8), &dsk, &dxk, 1));
    statement
}

#[test]
fn a_removal_continues_the_log_held_and_what_the_server_added_to_it() {
    let w = World::new();
    let (server, fourth) = account(&w);
    remove_by(&server, &fourth, &id(8));
    keep(&w, &server.state().removals.clone(), &[]);
    remove_by(&server, &fourth, &id(9));
    account_devices::remove(&w.client, &id(3)).unwrap();
    assert_eq!(
        verified(&w, &server),
        [(id(4), id(8)), (id(4), id(9)), (id(2), id(3))]
    );
}

#[test]
fn a_removal_continues_a_log_whose_start_does_not_verify_here() {
    let w = World::new();
    let (server, _) = account(&w);
    server.state().removals = vec![forged(&id(9))];
    account_devices::remove(&w.client, &id(3)).unwrap();
    let peers = peers(&w);
    assert_eq!(peers.removals().head().seq, 2);
    assert!(peers.removals().removes_verified(&id(3)));
    assert!(!peers.removals().removes_verified(&id(9)));
}

#[test]
fn no_second_statement_is_signed_where_the_server_dropped_the_first() {
    let w = World::new();
    let (server, fourth) = account(&w);
    let third = server.state().devices[&id(3)].clone();
    assert!(account_devices::remove(&w.client, &id(3)).unwrap());
    let first = server.state().removals.clone();

    // The server shows a log without it, and then one that forks from it.
    server.state().removals.clear();
    assert!(!account_devices::remove(&w.client, &id(4)).unwrap());
    assert!(server.state().removals.is_empty());
    assert!(!server.state().devices.contains_key(&id(4)));
    list_again(&server, third.clone());
    list_again(&server, w.device(5, "fifth"));
    let mut forked = fourth.sign(&RemovalHead::EMPTY, &id(8));
    forked.by_certificate = Some(third.certificate.clone());
    server.state().removals = vec![forked];
    assert!(!account_devices::remove(&w.client, &id(5)).unwrap());
    assert_eq!(server.state().removals.len(), 1);

    // Given again, it is signed after.
    server.state().removals = first;
    list_again(&server, w.device(6, "sixth"));
    assert!(account_devices::remove(&w.client, &id(6)).unwrap());
    assert_eq!(verified(&w, &server), [(id(2), id(3)), (id(2), id(6))]);
}

/// What this machine reads, with nothing kept and no word of its own
/// record's removed devices, so that only its log speaks.
fn own_peers(w: &World) -> (Peers, bool) {
    struct Own(ClientAccount, Other);
    impl HostAccount for Own {
        fn identity(&self) -> Result<Identity, Unready> {
            self.1.identity()
        }
        fn token(&self, stale: Option<&str>) -> Result<Token, Unready> {
            self.1.token(stale)
        }
        fn relay(&self) -> Result<RelayConfig, Unready> {
            self.1.relay()
        }
        fn devices(&self) -> Result<DeviceList, Unready> {
            self.1.devices()
        }
        fn removals(&self, after: u32) -> Result<RemovalPage, Unready> {
            self.1.removals(after)
        }
        fn removed_here(&self) -> Vec<Id> {
            Vec::new()
        }
        fn signed_here(&self, device: &Id) -> Option<RemovalStatement> {
            self.0.signed_here(device)
        }
        fn follow_keys(
            &self,
            from: &SigningPublicKey,
        ) -> Result<Option<Vec<SigningPublicKey>>, Unready> {
            self.1.follow_keys(from)
        }
    }
    let account = || ClientAccount::new(w.client.clone());
    let own = Own(account(), Other(account()));
    let me = own.identity().unwrap();
    read_peers(&own, &me, RemovalLog::default(), &mut Default::default()).unwrap()
}

#[test]
fn the_relay_holds_a_removal_signed_here_though_the_server_drops_it() {
    let w = World::new();
    let (server, fourth) = account(&w);
    let third = server.state().devices[&id(3)].clone();
    account_devices::remove(&w.client, &id(3)).unwrap();
    let first = server.state().removals.remove(0);
    list_again(&server, third);

    // This machine's log holds it, so the head it tells the others is the
    // one they then find withheld.
    let (peers, withheld) = own_peers(&w);
    assert!(!withheld);
    assert_eq!(peers.removals().head(), head_after(&id(1), &first));
    assert_eq!(peers.allowed(&id(3)).unwrap_err(), CloseReason::Removed);

    // Where an earlier one is missing too, it is waited for.
    let mut later = fourth.sign(&head_after(&id(1), &first), &id(9));
    later.by = id(2);
    w.store
        .update(&id(1), |record| {
            record.signed_removals_mut().took(&[later]);
            Ok(())
        })
        .unwrap();
    let (_, withheld) = own_peers(&w);
    assert!(withheld);

    // Another device's, as before a new sign-in, is not.
    w.store
        .update(&id(1), |record| {
            let other = fourth.sign(&RemovalHead::EMPTY, &id(9));
            record.signed_removals_mut().took(&[other]);
            Ok(())
        })
        .unwrap();
    let (peers, withheld) = own_peers(&w);
    assert!(!withheld);
    assert_eq!(peers.removals().head(), RemovalHead::EMPTY);
}

#[test]
fn a_removal_whose_answer_was_lost_is_sent_again_as_it_was() {
    let w = World::new();
    let (server, _) = account(&w);
    let sent: Arc<Mutex<Vec<serde_json::Value>>> = Arc::default();
    let seen = sent.clone();
    server.hook(move |request| {
        if request.method == Method::Delete {
            seen.lock().unwrap().push(request.json());
        }
    });
    let third = format!("devices/{}", id(3));
    server.state().unreachable.insert(third.clone());
    assert!(account_devices::remove(&w.client, &id(3)).is_err());
    assert_eq!(w.record().signed_removals().sent(&id(2)).len(), 1);
    assert!(account_devices::remove(&w.client, &id(3)).is_err());
    // Another device's removal does not take its place either: the first is
    // asked for again before it, and it goes unsigned while that fails.
    assert!(!account_devices::remove(&w.client, &id(4)).unwrap());
    {
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 4);
        assert!(sent[0]["removal"].is_object());
        assert!(sent[1] == sent[0] && sent[2] == sent[0]);
        assert!(sent[3]["removal"].is_null());
    }

    server.state().unreachable.remove(&third);
    list_again(&server, w.device(5, "fifth"));
    assert!(account_devices::remove(&w.client, &id(5)).unwrap());
    assert_eq!(verified(&w, &server), [(id(2), id(3)), (id(2), id(5))]);
    assert!(w.record().signed_removals().sent(&id(2)).is_empty());
}

/// Leaves a statement of the third device's removal kept and not sent, and
/// the device gone from the list, as after a declined pairing that expired.
fn keep_for_a_gone_device(w: &World, server: &Server) {
    let third = format!("devices/{}", id(3));
    server.state().unreachable.insert(third.clone());
    assert!(account_devices::remove(&w.client, &id(3)).is_err());
    let mut state = server.state();
    state.unreachable.remove(&third);
    state.devices.remove(&id(3));
}

#[test]
fn a_kept_statement_for_a_device_that_is_not_listed_is_sent_and_taken() {
    let w = World::new();
    let (server, _) = account(&w);
    keep_for_a_gone_device(&w, &server);

    assert!(account_devices::remove(&w.client, &id(4)).unwrap());

    assert_eq!(verified(&w, &server), [(id(2), id(3)), (id(2), id(4))]);
    assert!(w.record().signed_removals().sent(&id(2)).is_empty());
}

#[test]
fn a_kept_statement_the_account_answers_404_leaves_the_removal_unsigned() {
    let w = World::new();
    let (server, fourth) = account(&w);
    server.state().refuses_gone_removals = true;
    keep_for_a_gone_device(&w, &server);
    let path = format!("devices/{}", id(3));
    let before = asked(&server, Method::Delete, &path);
    list_again(&server, w.device(5, "fifth"));

    assert!(!account_devices::remove(&w.client, &id(5)).unwrap());

    assert_eq!(asked(&server, Method::Delete, &path), before + 1);
    assert!(!server.state().devices.contains_key(&id(5)));
    assert!(server.state().removals.is_empty());
    assert_eq!(w.record().signed_removals().sent(&id(2)).len(), 1);

    // Another machine's removal moves the log past the kept statement, and
    // this one signs again.
    remove_by(&server, &fourth, &id(9));
    list_again(&server, w.device(6, "sixth"));
    assert!(account_devices::remove(&w.client, &id(6)).unwrap());
    assert_eq!(verified(&w, &server), [(id(4), id(9)), (id(2), id(6))]);
}

#[test]
fn a_removal_the_account_took_with_its_answer_lost_is_settled_from_the_log() {
    let w = World::new();
    let (server, _) = account(&w);
    let third = format!("devices/{}", id(3));
    server.state().unreachable.insert(third.clone());
    assert!(account_devices::remove(&w.client, &id(3)).is_err());
    server.state().unreachable.remove(&third);
    // It went through, and only its answer was lost.
    let mut taken = w.record().signed_removals().sent(&id(2))[0].clone();
    taken.by_certificate = Some(server.state().devices[&id(2)].certificate.clone());
    server.state().removals.push(taken.clone());
    server.state().devices.remove(&id(3));
    assert!(account_devices::remove(&w.client, &id(3)).unwrap());
    let record = w.record();
    assert!(record.signed_removals().sent(&id(2)).is_empty());
    assert_eq!(
        record.signed_removals().taken(&id(2)).map(|s| s.removed),
        Some(id(3))
    );

    // Dropped again by the server, the removal is not called signed.
    server.state().removals.clear();
    assert!(!account_devices::remove(&w.client, &id(4)).unwrap());
}

#[test]
fn a_machine_that_took_a_forged_removal_still_removes_a_device() {
    let w = World::new();
    let (server, fourth) = account(&w);
    keep(&w, &[forged(&id(9))], &[]);
    remove_by(&server, &fourth, &id(8));
    account_devices::remove(&w.client, &id(3)).unwrap();
    assert!(!server.state().devices.contains_key(&id(3)));
    assert_eq!(verified(&w, &server), [(id(4), id(8))]);
}

#[test]
fn a_removal_another_device_holds_is_waited_for_unless_that_device_is_removed() {
    let w = World::new();
    let (server, fourth) = account(&w);
    let theirs = by_fourth(&server, &fourth, &RemovalHead::EMPTY, &id(9));
    let head = head_after(&id(1), &theirs);
    keep(&w, &[], &[(id(4), head)]);
    account_devices::remove(&w.client, &id(3)).unwrap();
    assert!(!server.state().devices.contains_key(&id(3)));
    assert!(server.state().removals.is_empty());

    // What the device being removed says it holds does not count.
    account_devices::remove(&w.client, &id(4)).unwrap();
    assert_eq!(verified(&w, &server), [(id(2), id(4))]);
}

#[test]
fn a_machine_a_removal_names_signs_nothing() {
    let w = World::new();
    let (server, fourth) = account(&w);
    remove_by(&server, &fourth, &id(2));
    account_devices::remove(&w.client, &id(3)).unwrap();
    assert!(!server.state().devices.contains_key(&id(3)));
    assert_eq!(verified(&w, &server), [(id(4), id(2))]);
}

#[test]
fn removing_a_device_another_machine_removed_adds_nothing() {
    let w = World::new();
    let (server, fourth) = account(&w);
    remove_by(&server, &fourth, &id(3));
    let third = server.state().devices.remove(&id(3)).unwrap();
    assert!(account_devices::remove(&w.client, &id(3)).unwrap());
    assert_eq!(verified(&w, &server), [(id(4), id(3))]);

    // Listed again by the server, it is removed again and the log still
    // verifies whole.
    list_again(&server, third);
    account_devices::remove(&w.client, &id(3)).unwrap();
    assert_eq!(verified(&w, &server), [(id(4), id(3)), (id(2), id(3))]);
}

#[test]
fn a_device_gone_with_no_verified_removal_is_not_called_signed() {
    let w = World::new();
    let (server, fourth) = account(&w);
    // Removed unsigned with the answer lost, or hidden by the server.
    server.state().devices.remove(&id(3));
    assert!(!account_devices::remove(&w.client, &id(3)).unwrap());
    assert!(server.state().removals.is_empty());

    // A removal that does not verify here does not count either.
    server.state().removals = vec![forged(&id(3))];
    assert!(!account_devices::remove(&w.client, &id(3)).unwrap());

    server.state().removals.clear();
    remove_by(&server, &fourth, &id(3));
    assert!(account_devices::remove(&w.client, &id(3)).unwrap());
}
