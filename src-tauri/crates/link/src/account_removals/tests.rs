use std::sync::atomic::{AtomicBool, Ordering};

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
    sign_out_everywhere(&w.api(), Some(&signer)).unwrap();
    assert_eq!(
        verified(&w, &server),
        [(id(2), id(3)), (id(2), id(4)), (id(2), id(2))]
    );
    assert!(server.state().signed_out);
}

#[test]
fn signing_out_everywhere_reads_the_devices_again_when_one_came_in_between() {
    let w = World::new();
    let (server, _) = account(&w);
    let (hooked, fifth) = (server.clone(), w.device(5, "fifth"));
    server.hook(move |sent| {
        if sent.method == Method::Post {
            hooked.state().devices.insert(id(5), fifth.clone());
        }
    });
    let signer = Signer::of(&w.record(), &id(2), w.store.folder()).unwrap();
    sign_out_everywhere(&w.api(), Some(&signer)).unwrap();
    assert!(verified(&w, &server).contains(&(id(2), id(5))));
    let path = "account/sign-out-everywhere";
    assert_eq!(asked(&server, Method::Post, path), 2);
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
fn no_second_statement_is_signed_where_the_server_leaves_out_one_held() {
    let w = World::new();
    let (server, fourth) = account(&w);
    let held = by_fourth(&server, &fourth, &RemovalHead::EMPTY, &id(9));
    keep(&w, &[held], &[]);

    // The server shows a log without it, and then one that forks from it.
    account_devices::remove(&w.client, &id(3)).unwrap();
    assert!(server.state().removals.is_empty());
    assert!(!server.state().devices.contains_key(&id(3)));

    remove_by(&server, &fourth, &id(8));
    account_devices::remove(&w.client, &id(4)).unwrap();
    assert_eq!(server.state().removals.len(), 1);
    assert!(!server.state().devices.contains_key(&id(4)));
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
    let head = theirs.head(statement_hash(&id(1), &theirs));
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
    account_devices::remove(&w.client, &id(3)).unwrap();
    assert_eq!(verified(&w, &server), [(id(4), id(3))]);

    // Listed again by the server, it is removed again and the log still
    // verifies whole.
    list_again(&server, third);
    account_devices::remove(&w.client, &id(3)).unwrap();
    assert_eq!(verified(&w, &server), [(id(4), id(3)), (id(2), id(3))]);
}
