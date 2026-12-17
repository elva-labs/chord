//! Pairs a phone with an account on a running account service, with this
//! program as both the desktop and the phone, and checks each step.
//!
//! ```text
//! export CHORD_ACCOUNT_ISSUER=https://chord-dev.example.com/
//! cargo run -p chord-link --example phone_pairing -- sign-in <folder>
//! cargo run -p chord-link --example phone_pairing -- run <folder>
//! ```
//!
//! `sign-in` prints the link a person opens to sign in with GitHub, makes
//! the account's keys when it has none, and registers this program as a
//! desktop. An account whose keys another machine made is joined with its
//! account key, read from the standard input, or with `--reset` emptied and
//! given new keys. `run` needs no person and can be run again: it signs in
//! with what `<folder>` keeps. The folder holds the account's keys and
//! tokens in files, so it is for an account made for testing. The phone's
//! keys are in memory only.
//!
//! A run opens three pairings, and an account may open ten an hour. It
//! never runs against the production service. The folder is kept as
//! `chord-remote` keeps its files, which only Unix has.

#[cfg(unix)]
mod pairing;

#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    pairing::main()
}

#[cfg(not(unix))]
fn main() {
    eprintln!("this program runs on macOS and Linux");
}
