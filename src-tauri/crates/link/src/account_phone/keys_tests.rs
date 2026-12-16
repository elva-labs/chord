use super::*;
use crate::account_api::fake::machine::id;
use crate::account_crypto::envelope::{epoch_of, open_label};
use crate::account_keys::new_key::{make, plan};
use crate::account_phone::tests::{paired_phone, Desk};

/// The desktop makes a new account key, leaving out `take_out`.
fn rotate(desk: &Desk, take_out: &[crate::account_crypto::wire::Id]) {
    let plan = plan(&desk.world.client).unwrap();
    make(&desk.world.client, &plan, take_out, 2_000).unwrap();
}

#[test]
fn a_phone_opens_the_epoch_keys_at_its_first_read() {
    let (_desk, phone, client, _) = paired_phone();
    assert!(phone.store.load().unwrap().unwrap().epoch_keys().is_none());
    take_up(&client).unwrap();
    let record = phone.store.load().unwrap().unwrap();
    assert_eq!(record.epoch_keys().unwrap().latest().epoch(), 1);
}

#[test]
fn a_phone_takes_up_a_new_key_and_writes_its_name_again() {
    for read_before in [true, false] {
        let (desk, phone, client, device) = paired_phone();
        if read_before {
            take_up(&client).unwrap();
        }
        rotate(&desk, &[]);
        take_up(&client).unwrap();

        let record = phone.store.load().unwrap().unwrap();
        let desktop = desk.world.record();
        assert_eq!(
            record.key().unwrap().as_bytes(),
            desktop.key().unwrap().as_bytes()
        );
        assert_eq!(record.trusted(), desktop.trusted());
        let keys = record.epoch_keys().unwrap();
        assert_eq!(keys.iter().count(), 2, "the older epoch still opens");
        let label = desk.server.state().devices[&device].label.clone();
        assert_eq!(epoch_of(label.as_slice()).unwrap(), 2);
        let name = open_label(keys, &id(1), &device, label.as_slice()).unwrap();
        assert_eq!(name, "Pixel 9");
    }
}

#[test]
fn a_phone_left_out_of_a_new_key_deletes_its_keys() {
    // The server refuses the phone, or goes on answering it.
    for refused in [true, false] {
        let (desk, phone, client, device) = paired_phone();
        take_up(&client).unwrap();
        rotate(&desk, &[]);
        let listed = desk.server.state().devices[&device].clone();
        rotate(&desk, &[device]);
        if !refused {
            let mut state = desk.server.state();
            state.removed.remove(&device);
            state.devices.insert(device, listed);
        }
        assert_eq!(take_up(&client), Err(Error::Removed));
        let record = phone.store.load().unwrap().unwrap();
        assert!(record.key().is_none() && record.epoch_keys().is_none());
        assert!(record.device_keys().is_none() && record.tokens().is_none());
        assert_eq!(take_up(&client), Err(Error::Removed), "and stays removed");
    }
}

#[test]
fn a_key_no_chain_leads_to_is_not_taken_and_nothing_is_deleted() {
    let (desk, phone, client, _) = paired_phone();
    take_up(&client).unwrap();
    let before = phone.store.load().unwrap().unwrap();
    rotate(&desk, &[]);
    desk.server.state().keys.as_mut().unwrap().rotations[0].created += 1;
    assert_eq!(take_up(&client), Err(Error::OtherKeys));
    let after = phone.store.load().unwrap().unwrap();
    assert_eq!(after.trusted(), before.trusted());
    assert_eq!(
        after.key().unwrap().as_bytes(),
        before.key().unwrap().as_bytes()
    );
}

#[test]
fn an_account_out_of_reach_changes_nothing() {
    let (desk, phone, client, _) = paired_phone();
    take_up(&client).unwrap();
    rotate(&desk, &[]);
    desk.server.state().offline = true;
    assert!(matches!(take_up(&client), Err(Error::Keys(_))));
    assert!(phone.store.load().unwrap().unwrap().key().is_some());
    desk.server.state().offline = false;
    take_up(&client).unwrap();
}
