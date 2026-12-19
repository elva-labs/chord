//! Creates the smallest normal sealed appearance record in an isolated
//! development test account, using a desktop already signed in by the
//! phone_pairing example. It never replaces an existing record.

#[cfg(all(unix, debug_assertions))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use chord_link::{
        account_api::{Api, Error},
        account_crypto::{
            envelope::{seal_record, RecordPlace},
            wire::{Bytes, PutRecord},
        },
        account_signin::{http::Ureq, Client},
        account_store::{keychain::FileKeychain, AccountStore},
        account_sync::body::Body,
    };
    use std::{path::PathBuf, sync::Arc};
    let issuer = chord_phone_lib::stage::configured()
        .issuer
        .ok_or("no development issuer")?;
    let folder = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("expected test desktop folder")?,
    )
    .canonicalize()?;
    if !folder.starts_with(std::env::temp_dir().canonicalize()?) {
        return Err("expected a folder under the system temporary directory".into());
    }
    let store = AccountStore::new(FileKeychain::new(&folder)?, &folder);
    let client = Arc::new(Client::new(&issuer, Ureq::new(), store)?);
    let api = Api::of_sign_in(client.clone(), Ureq::new())?;
    match api.record("look", "main") {
        Ok(_) => {
            return Err(
                "appearance already exists; use a dedicated test account without appearance data"
                    .into(),
            )
        }
        Err(Error::NotFound) => (),
        Err(_) => return Err("fixture lookup failed".into()),
    }
    let account = client
        .store()
        .load()?
        .ok_or("test desktop is not signed in")?;
    let place = RecordPlace {
        account: account.id(),
        kind: "look",
        id: "main",
        version: 1,
        schema: 1,
    };
    let body = seal_record(
        account
            .epoch_keys()
            .ok_or("test desktop has no epoch keys")?,
        &place,
        &Body::default().to_json(),
    )?;
    api.put_record(
        "look",
        "main",
        &PutRecord {
            if_version: 0,
            schema: 1,
            body: Bytes(body),
            deleted: false,
        },
    )?;
    println!("fixture_ready");
    Ok(())
}

#[cfg(not(all(unix, debug_assertions)))]
fn main() {
    eprintln!("fixture requires a Unix debug build");
    std::process::exit(1);
}
