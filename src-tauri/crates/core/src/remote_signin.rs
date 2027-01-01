//! Signing `chord-remote` in to a Chord account from a terminal, on a
//! machine that may have no browser and no screen, as the account design's
//! "A machine without a browser" sets it out.
//!
//! [`sign_in`] runs the whole of it:
//!
//! 1. A sign-in with a device code: it prints the link and the code, says
//!    the code works for ten minutes and to enter it only on a page the
//!    person opened themselves, and waits for the person to answer.
//! 2. It prints the GitHub login of the account it signed in to and asks
//!    the person to confirm it. On no it signs out, keeping nothing, and
//!    stops. This catches an approval made with another GitHub account
//!    than meant, and a code someone else approved first.
//! 3. It reads the account's keys. An account without keys is not set up
//!    here, since the key shown once would stay in the terminal's
//!    scrollback: it says to set the account up in Chord on a computer,
//!    signs out and stops.
//! 4. It gets the account key: by default through a pairing, printing the
//!    six-digit code to type in Chord on a machine that is signed in and
//!    polling every three seconds, or, when asked, from a prompt that does
//!    not show what is typed. The key never comes from an argument, which
//!    would stay in the shell's history. A machine that still holds the
//!    account's key from an earlier sign-in needs neither.
//! 5. It registers the device under the name it last had in the account,
//!    kept on the disk, or else the machine's host name, and keeps it.
//!
//! [`sign_out`] signs the machine out, and [`status`] says where it stands
//! from what the store holds, without the network.
//!
//! Everything the person sees and types goes through a [`Terminal`], and
//! all waiting through a [`Clock`], so that a test scripts both. The
//! `run_` functions are what the `chord-remote` command calls, on the
//! process's own terminal and clock.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::account_api::{self, TokenSource};
use crate::account_crypto::envelope::open_label;
use crate::account_crypto::wire::{
    Device, DeviceList, Id, Platform, RelayConfig, RemovalPage, RemovalStatement, SigningPublicKey,
};
use crate::account_devices;
use crate::account_join::{self, Status as Pairing};
use crate::account_keys::{self, Keys};
use crate::account_signin::device::{Clock, DeviceCode, SystemClock};
use crate::account_signin::http::{Failure, Http, Request, Response, Ureq};
use crate::account_signin::{self as signin, Cancel, Client, SignedOut, UnkeptKey};
use crate::account_store::{self, AccountStore};
use crate::kept_name;
use crate::relay_host::{ClientAccount, HostAccount, Identity as HostIdentity, Token, Unready};

/// How often a pairing is read while it waits for an answer.
pub const PAIRING_POLL: Duration = Duration::from_secs(3);

/// How many times a typed account key may be wrong before the sign-in
/// stops.
pub const KEY_TRIES: u32 = 3;

/// What the person sees and types.
pub trait Terminal {
    /// Writes a line.
    fn say(&mut self, line: &str);

    /// Asks a question whose answer is yes or no. Anything but yes is no.
    fn confirm(&mut self, question: &str) -> bool;

    /// Reads a line without showing what is typed.
    fn secret(&mut self, prompt: &str) -> Result<Zeroizing<String>, Error>;
}

/// How a sign-in gets the account key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// Read the account key from a prompt instead of pairing.
    pub key: bool,
}

/// How a sign-in ended, when it ended as the person chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The machine is signed in and registered.
    Registered {
        account: Id,
        device: Id,
        login: Option<String>,
    },
    /// The person said the account was not theirs, and the machine was
    /// signed out.
    NotConfirmed(SignedOut),
    /// The account has no keys yet, and the machine was signed out.
    NoKeys(SignedOut),
}

/// Why a sign-in, a sign-out or a status did not go through. Its text is a
/// sentence for a terminal, and holds no token, key or code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    SignIn(signin::Error),
    Api(account_api::Error),
    Store(account_store::Error),
    Keys(account_keys::Error),
    Join(account_join::Error),
    Devices(account_devices::Error),
    /// The code typed on the other machine did not match.
    PairingMismatch,
    /// The pairing was declined on another machine.
    PairingDeclined,
    /// Nobody answered the pairing within its ten minutes.
    PairingExpired,
    /// The account key was typed wrong too many times.
    WrongKey,
    /// The terminal could not be read.
    Terminal(String),
    /// The sign-in was cancelled.
    Cancelled,
    /// The machine is signed in already, so a sign-in that the person then
    /// declined would sign it out of that account too.
    SignedInAlready,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Error::SignIn(error) => sentence(error),
            Error::Api(error) => sentence(error),
            Error::Store(error) => sentence(error),
            Error::Keys(error) => sentence(error),
            Error::Join(account_join::Error::TooManyPairings { .. }) => {
                "Three pairings in the last hour did not go through. \
                 Sign in again with --key to type the account key instead."
                    .into()
            }
            Error::Join(account_join::Error::Reset) => {
                "The account's keys are not the ones this machine trusts: the account may \
                 have been reset on another machine. Sign this machine out and in again."
                    .into()
            }
            Error::Join(error) => sentence(error),
            Error::Devices(error) => sentence(error),
            Error::PairingMismatch => "The code did not match. Sign in again for a new one.".into(),
            Error::PairingDeclined => "The pairing was declined on another machine.".into(),
            Error::PairingExpired => {
                "Nobody typed the code in time. Sign in again for a new one.".into()
            }
            Error::WrongKey => "That is not the account key. Sign in again to retry.".into(),
            Error::Terminal(why) => format!("The terminal could not be read: {why}."),
            Error::Cancelled => "The sign-in was cancelled.".into(),
            Error::SignedInAlready => {
                "This machine is signed in already. Run chord-remote sign-out first to sign it \
                 in again."
                    .into()
            }
        };
        f.write_str(&text)
    }
}

impl std::error::Error for Error {}

impl From<signin::Error> for Error {
    fn from(error: signin::Error) -> Self {
        match error {
            signin::Error::Cancelled => Error::Cancelled,
            error => Error::SignIn(error),
        }
    }
}

impl From<account_api::Error> for Error {
    fn from(error: account_api::Error) -> Self {
        Error::Api(error)
    }
}

impl From<account_store::Error> for Error {
    fn from(error: account_store::Error) -> Self {
        Error::Store(error)
    }
}

impl From<account_keys::Error> for Error {
    fn from(error: account_keys::Error) -> Self {
        Error::Keys(error)
    }
}

impl From<account_join::Error> for Error {
    fn from(error: account_join::Error) -> Self {
        Error::Join(error)
    }
}

impl From<account_devices::Error> for Error {
    fn from(error: account_devices::Error) -> Self {
        Error::Devices(error)
    }
}

/// An error's text as a sentence: a capital first and a full stop last.
fn sentence(error: &impl fmt::Display) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    let mut sentence: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => return text,
    };
    if !sentence.ends_with(['.', '?', '!']) {
        sentence.push('.');
    }
    sentence
}

/// Signs this machine in, confirms the account, gets the account key and
/// registers the device under the name `name` gives for the account,
/// which it keeps. See the module's documentation for the steps.
pub fn sign_in(
    client: &Client,
    clock: &dyn Clock,
    cancel: &Cancel,
    terminal: &mut dyn Terminal,
    options: Options,
    name: &dyn Fn(&Id) -> String,
) -> Result<Outcome, Error> {
    let platform = account_keys::this_platform();
    let (account, device, login) = if let Some(record) =
        client.store().load()?.filter(|r| r.tokens().is_some())
    {
        if !record.needs_setup() {
            return Err(Error::SignedInAlready);
        }
        let (_, _, device) = client.account_snapshot()?;
        (
            *record.id(),
            device,
            record.profile().and_then(|p| p.login.clone()),
        )
    } else {
        let signed = client.sign_in_with_code(clock, cancel, |code| show_code(terminal, code))?;
        let login = signed.profile.login.clone();
        let who = match &login {
            Some(login) => format!("GitHub user {login}"),
            None => "a GitHub user whose login the account did not give".into(),
        };
        let question = format!("Signed in to the Chord account of {who}. Is that you? [y/N]");
        if !terminal.confirm(&question) {
            let out = client.sign_out(UnkeptKey::Refuse)?;
            terminal.say("Signed out. Nothing of that account is kept on this machine.");
            return Ok(Outcome::NotConfirmed(out));
        }

        (signed.account, signed.device, login)
    };
    let name = &name(&account);
    let (_, api, _) = client.account_snapshot()?;
    let keys = account_keys::ask(&api, client.store(), &account)?;
    match keys {
        Keys::None | Keys::Gone => {
            terminal.say(if keys == Keys::Gone {
                "This account was reset and has no keys yet. Set it up again in Chord on a \
                 computer first, then sign this machine in again."
            } else {
                "This account has not been set up yet. Set it up in Chord on a computer first, \
                 then sign this machine in again."
            });
            let out = client.sign_out(UnkeptKey::Refuse)?;
            return Ok(Outcome::NoKeys(out));
        }
        Keys::Held | Keys::Made => {
            account_devices::register_again(client, &keys, name, platform)?;
        }
        Keys::NotHeld(keys) if options.key => {
            type_key(client, terminal, &keys, name, platform)?;
        }
        Keys::NotHeld(keys) => pair(client, clock, cancel, terminal, &keys, name, platform)?,
    }
    if let Err(error) = kept_name::keep(
        client.store().folder(),
        kept_name::Of::Remote,
        &account,
        name,
    ) {
        terminal.say(&format!("This machine's name was not kept: {error}"));
    }
    terminal.say(&format!(
        "This machine is signed in to the account and registered as \"{name}\"."
    ));
    Ok(Outcome::Registered {
        account,
        device,
        login,
    })
}

fn show_code(terminal: &mut dyn Terminal, code: &DeviceCode) {
    let minutes = code.expires_in.div_ceil(60);
    terminal.say("To sign this machine in, open this page in a browser on any computer:");
    terminal.say(&format!("    {}", code.verification_uri));
    terminal.say("and enter this code:");
    terminal.say(&format!("    {}", code.user_code));
    terminal.say(&format!(
        "The code works for {} minutes. Enter it only on a page you opened yourself, \
         never on one someone sent you.",
        minutes
    ));
    terminal.say("Waiting for the code to be entered...");
}

/// Gets the account key through a pairing, and registers.
fn pair(
    client: &Client,
    clock: &dyn Clock,
    cancel: &Cancel,
    terminal: &mut dyn Terminal,
    keys: &crate::account_crypto::wire::AccountKeys,
    name: &str,
    platform: Platform,
) -> Result<(), Error> {
    let mut joining = account_join::start_pairing(client, keys, platform, clock.now())?;
    terminal.say("To let this machine into the account, type this code in Chord on a computer that is signed in to it:");
    terminal.say(&format!("    {}", joining.code().as_str()));
    terminal.say("The code works for ten minutes. Waiting for it to be typed...");
    loop {
        clock.wait(PAIRING_POLL, cancel);
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        match account_join::poll_pairing(client, &mut joining, name, platform, clock.now()) {
            Ok(Pairing::Waiting) => {}
            Ok(Pairing::Joined) => return Ok(()),
            Ok(Pairing::Mismatch) => return Err(Error::PairingMismatch),
            Ok(Pairing::Declined) => return Err(Error::PairingDeclined),
            Ok(Pairing::Expired) => return Err(Error::PairingExpired),
            // A read that got no answer is made again at the next poll.
            Err(account_join::Error::Api(
                account_api::Error::Unreachable(_) | account_api::Error::Server(_),
            )) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

/// Gets the account key from the person, typed where it is not shown, and
/// registers.
fn type_key(
    client: &Client,
    terminal: &mut dyn Terminal,
    keys: &crate::account_crypto::wire::AccountKeys,
    name: &str,
    platform: Platform,
) -> Result<(), Error> {
    for attempt in 1..=KEY_TRIES {
        let typed = terminal.secret("Account key (not shown as you type): ")?;
        match account_join::join_with_key(client, &typed, keys, name, platform) {
            Ok(()) => return Ok(()),
            Err(error @ (account_join::Error::Malformed(_) | account_join::Error::WrongKey)) => {
                if attempt == KEY_TRIES {
                    return Err(Error::WrongKey);
                }
                terminal.say(&format!("{} Try again.", sentence(&error)));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(Error::WrongKey)
}

/// Signs this machine out: removes its device, revokes its refresh token
/// and deletes what the store holds. It refuses, changing nothing, while
/// an account key may exist only here, which `chord-remote` never makes.
pub fn sign_out(client: &Client) -> Result<SignedOut, Error> {
    Ok(client.sign_out(UnkeptKey::Refuse)?)
}

/// What [`sign_out`] did, as a sentence.
pub fn describe_sign_out(out: &SignedOut) -> String {
    let removed = if out.removed {
        "removed from the account"
    } else {
        "not removed from the account, since it could not be reached; remove it in Chord"
    };
    let revoked = if out.revoked {
        "its sign-in was revoked"
    } else {
        "its sign-in could not be revoked and lapses within 30 days"
    };
    format!("Signed out. This machine was {removed}, and {revoked}.")
}

/// Where this machine stands, from what the store holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub account: Id,
    /// The device id of the sign-in's tokens.
    pub device: Option<Id>,
    /// The GitHub login of the sign-in.
    pub login: Option<String>,
    /// Whether the machine holds tokens.
    pub signed_in: bool,
    /// Whether the device of the tokens is the one registered with keys.
    pub registered: bool,
    pub needs_setup: bool,
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Account: {}", self.account)?;
        if let Some(login) = &self.login {
            writeln!(f, "GitHub user: {login}")?;
        }
        match &self.device {
            Some(device) => writeln!(f, "Device: {device}")?,
            None => writeln!(f, "Device: none")?,
        }
        if self.needs_setup {
            return write!(f,"State: cannot verify the new account key. Run chord-remote sign-in to set up again.");
        }
        let state = match (self.signed_in, self.registered) {
            (false, _) => "signed out; sign in again",
            (true, false) => "signed in, not registered; sign in again to finish",
            (true, true) => "signed in and registered",
        };
        write!(f, "State: {state}")
    }
}

/// Where this machine stands, read from the store without the network, or
/// `None` when it is in no account.
pub fn status(client: &Client) -> Result<Option<Status>, Error> {
    let Some(record) = client.store().load()? else {
        return Ok(None);
    };
    let device = client.device().ok();
    let registered =
        device.is_some() && record.device() == device.as_ref() && record.device_keys().is_some();
    Ok(Some(Status {
        account: *record.id(),
        device,
        login: record.profile().and_then(|profile| profile.login.clone()),
        needs_setup: record.needs_setup(),
        signed_in: record.tokens().is_some(),
        registered,
    }))
}

/// `chord-remote`'s client of the configured issuer, over its own store in
/// the app's folder under `home`.
pub fn client(home: &Path) -> Result<Client, Error> {
    client_over(AccountStore::remote(&crate::home::dir(home))?)
}

/// [`client`] for a sign-in, over a store it can write to now.
pub fn client_to_sign_in(home: &Path) -> Result<Client, Error> {
    client_over(AccountStore::remote_to_sign_in(&crate::home::dir(home))?)
}

fn client_over(store: AccountStore) -> Result<Client, Error> {
    Ok(Client::remote(
        &signin::configured_issuer(),
        Ureq::new(),
        store,
    )?)
}

/// The machine's host name, which names its device; `chord-remote` when it
/// has none.
pub fn host_name() -> String {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer is valid for its length, and gethostname writes
    // at most that many bytes.
    let written = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } == 0;
    let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
    let name = String::from_utf8_lossy(&buffer[..end]).trim().to_string();
    if written && !name.is_empty() {
        name
    } else {
        "chord-remote".into()
    }
}

/// `chord-remote sign-in`, with `--key` as `key`: whether the machine
/// ended signed in and registered. It did not when the person said the
/// account was not theirs or the account has no keys yet, and was signed
/// out again.
pub fn run_sign_in(home: &Path, key: bool) -> Result<bool, Error> {
    let client = client_to_sign_in(home)?;
    let folder = crate::home::dir(home);
    let mut terminal = StdTerminal;
    let outcome = sign_in(
        &client,
        &SystemClock,
        &Cancel::new(),
        &mut terminal,
        Options { key },
        &|account| name_to_register(&folder, account),
    )?;
    Ok(matches!(outcome, Outcome::Registered { .. }))
}

/// The name a sign-in to `account` registers this machine under: the one
/// it last had in that account, kept in `folder`, the app's folder, else
/// its host name.
pub fn name_to_register(folder: &Path, account: &Id) -> String {
    kept_name::read(folder, kept_name::Of::Remote, account).unwrap_or_else(host_name)
}

/// Keeps this machine's name from `devices`, the account's devices as
/// `client` read them, in `folder`, the app's folder, so that a later
/// sign-in to the account registers it under that name again. A name
/// another machine gave it reaches it this way. Answers the name kept,
/// where this machine is listed and its label opens.
pub fn keep_listed_name(client: &Client, folder: &Path, devices: &[Device]) -> Option<String> {
    let record = client.store().load().ok()??;
    let this = client.device().ok()?;
    let keys = record.epoch_keys()?;
    let held = devices.iter().find(|device| device.id == this)?;
    let label = open_label(keys, record.id(), &this, held.label.as_slice()).ok()?;
    if let Err(error) = kept_name::keep(folder, kept_name::Of::Remote, record.id(), &label) {
        eprintln!("This machine's name was not kept: {error}");
        return None;
    }
    Some(label)
}

/// [`keep_listed_name`] with the devices read from the account over
/// `http` now, before a sign-out. The read leaves the session as it is
/// whatever the account answers, so that the sign-out after it finds what
/// it would have found without, and is made once, given up once
/// [`OWN_NAME_WAIT`] has passed.
pub fn keep_own_name(client: &Client, http: impl Http + 'static, folder: &Path) -> Option<String> {
    let record = client.store().load().ok()??;
    let access = Zeroizing::new(record.tokens()?.access().to_string());
    let bounded = Bounded {
        http,
        until: Instant::now() + OWN_NAME_WAIT,
    };
    let api = account_api::ApiClient::new(client.issuer(), bounded, AsHeld(access))
        .ok()?
        .asking_once();
    let listed = api.devices().ok()?;
    keep_listed_name(client, folder, &listed.devices)
}

/// The account as `chord-remote`'s host reads it, keeping this machine's
/// name each time the host reads the devices.
pub struct NamingAccount {
    pub(crate) notifications: Option<std::sync::Weak<crate::notifications::Host>>,
    /// Told when something may wait in the account's mailbox.
    pub(crate) mailbox: Option<Arc<crate::mailbox::Mailbox>>,
    inner: ClientAccount,
    client: Client,
    folder: PathBuf,
}

impl NamingAccount {
    /// Over `client`, keeping the name in `folder`, the app's folder.
    pub fn new(client: Client, folder: PathBuf) -> Self {
        NamingAccount {
            notifications: None,
            mailbox: None,
            inner: ClientAccount::new(client.clone()),
            client,
            folder,
        }
    }
}

impl HostAccount for NamingAccount {
    fn identity(&self) -> Result<HostIdentity, Unready> {
        let result = self.inner.identity();
        if let Some(host) = self.notifications.as_ref().and_then(|w| w.upgrade()) {
            match &result {
                Ok(me) => host.relay_sync(Some((me.account, me.device)), None),
                Err(Unready::SignedOut) => host.relay_sync(None, None),
                _ => (),
            }
        }
        result
    }

    fn token(&self, stale: Option<&str>) -> Result<Token, Unready> {
        self.inner.token(stale)
    }

    fn relay(&self) -> Result<RelayConfig, Unready> {
        self.inner.relay()
    }

    fn devices(&self) -> Result<DeviceList, Unready> {
        let list = self.inner.devices()?;
        if let Some(host) = self.notifications.as_ref().and_then(|w| w.upgrade()) {
            host.relay_devices(&list);
        }
        keep_listed_name(&self.client, &self.folder, &list.devices);
        Ok(list)
    }

    fn removals(&self, after: u32) -> Result<RemovalPage, Unready> {
        self.inner.removals(after)
    }

    fn mail(&self) {
        if let Some(mailbox) = &self.mailbox {
            mailbox.hint();
        }
    }

    fn watch_access(&self, access: &Arc<chord_link::account_store::Access>) {
        self.inner.watch_access(access);
    }

    fn local_removals(
        &self,
        me: &HostIdentity,
    ) -> Result<(Option<RemovalStatement>, Vec<Id>), Unready> {
        self.inner.local_removals(me)
    }

    fn removed_here(&self) -> Vec<Id> {
        self.inner.removed_here()
    }

    fn signed_here(&self, device: &Id) -> Option<RemovalStatement> {
        self.inner.signed_here(device)
    }

    fn follow_keys(
        &self,
        from: &SigningPublicKey,
    ) -> Result<Option<Vec<SigningPublicKey>>, Unready> {
        self.inner.follow_keys(from)
    }
}

/// How long a sign-out waits for the account's devices, to keep this
/// machine's name, before it signs out without.
pub const OWN_NAME_WAIT: Duration = Duration::from_secs(3);

/// The access token held, as it is: never renewed, and kept whatever the
/// account says of it.
struct AsHeld(Zeroizing<String>);

impl TokenSource for AsHeld {
    fn access_token(&self) -> Result<Zeroizing<String>, signin::Error> {
        Ok(self.0.clone())
    }

    fn renew_access_token(&self, _stale: &str) -> Result<Zeroizing<String>, signin::Error> {
        Err(signin::Error::NotSignedIn)
    }

    fn refused_session(
        &self,
        _token: &str,
        _refusal: &account_api::Error,
    ) -> Result<bool, signin::Error> {
        Ok(false)
    }
}

/// `http` with every request ended by `until`.
struct Bounded<H> {
    http: H,
    until: Instant,
}

impl<H: Http> Http for Bounded<H> {
    fn send(&self, request: &Request) -> Result<Response, Failure> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Failure("no time is left for the request".into()));
        }
        self.http.send(&Request {
            method: request.method,
            url: request.url.clone(),
            headers: request.headers.clone(),
            body: request.body.clone(),
            limit: request.limit,
            timeout: request.timeout.min(left),
        })
    }
}

/// `chord-remote sign-out`.
pub fn run_sign_out(home: &Path) -> Result<(), Error> {
    let client = client(home)?;
    let out = sign_out_keeping_name(&client, Ureq::new(), &crate::home::dir(home))?;
    println!("{}", describe_sign_out(&out));
    Ok(())
}

/// Signs this machine out, keeping its name in the account in `folder`,
/// the app's folder, as read over `http` first, for a later sign-in to it.
pub fn sign_out_keeping_name(
    client: &Client,
    http: impl Http + 'static,
    folder: &Path,
) -> Result<SignedOut, Error> {
    keep_own_name(client, http, folder);
    sign_out(client)
}

/// The process's own terminal: standard output, and standard input, whose
/// echo is turned off while a secret is typed when it is a terminal.
pub struct StdTerminal;

impl StdTerminal {
    fn read_line(&self) -> Result<Zeroizing<String>, Error> {
        use std::io::BufRead;
        let mut line = Zeroizing::new(String::new());
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|error| Error::Terminal(error.to_string()))?;
        Ok(Zeroizing::new(line.trim().to_string()))
    }

    fn prompt(&self, text: &str) {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = write!(out, "{text}");
        let _ = out.flush();
    }
}

impl Terminal for StdTerminal {
    fn say(&mut self, line: &str) {
        println!("{line}");
    }

    fn confirm(&mut self, question: &str) -> bool {
        self.prompt(&format!("{question} "));
        self.read_line()
            .is_ok_and(|answer| matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes"))
    }

    fn secret(&mut self, prompt: &str) -> Result<Zeroizing<String>, Error> {
        self.prompt(prompt);
        let fd = libc::STDIN_FILENO;
        // SAFETY: termios is plain data that tcgetattr fills in.
        let mut saved: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: fd is the process's standard input, and saved is valid.
        let tty = unsafe { libc::tcgetattr(fd, &mut saved) } == 0;
        if tty {
            let mut quiet = saved;
            quiet.c_lflag &= !libc::ECHO;
            quiet.c_lflag |= libc::ECHONL;
            let _ = ECHOED.set(saved);
            let mut previous = [0 as libc::sighandler_t; ENDING_SIGNALS.len()];
            for (signal, previous) in ENDING_SIGNALS.iter().zip(previous.iter_mut()) {
                // SAFETY: restore_and_end is async-signal-safe: it reads a
                // set OnceLock and calls tcsetattr, signal and raise.
                *previous = unsafe {
                    libc::signal(
                        *signal,
                        restore_and_end as extern "C" fn(libc::c_int) as *const ()
                            as libc::sighandler_t,
                    )
                };
            }
            // SAFETY: quiet is a copy of the terminal's own settings.
            unsafe { libc::tcsetattr(fd, libc::TCSANOW, &quiet) };
            let line = self.read_line();
            // SAFETY: saved holds the settings read above, and each of
            // previous is the handler signal returned for its signal.
            unsafe {
                libc::tcsetattr(fd, libc::TCSANOW, &saved);
                for (signal, previous) in ENDING_SIGNALS.iter().zip(previous) {
                    libc::signal(*signal, previous);
                }
            }
            return line;
        }
        self.read_line()
    }
}

/// The terminal's settings while a secret is typed, put back by a signal
/// that ends the process.
static ECHOED: std::sync::OnceLock<libc::termios> = std::sync::OnceLock::new();

/// The signals that end the process by default and can be caught: Ctrl+C,
/// Ctrl+\, a terminal that hangs up, and a request to end.
const ENDING_SIGNALS: [libc::c_int; 4] = [libc::SIGINT, libc::SIGQUIT, libc::SIGHUP, libc::SIGTERM];

/// A signal that ends the process while a secret is typed: turns echo back
/// on, and ends the process by the same signal, as it would have ended.
extern "C" fn restore_and_end(signal: libc::c_int) {
    if let Some(saved) = ECHOED.get() {
        // SAFETY: saved holds settings tcgetattr filled in.
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, saved) };
    }
    // SAFETY: signal and raise are async-signal-safe, and the default
    // action of each of ENDING_SIGNALS ends the process.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

#[cfg(test)]
#[path = "remote_signin_tests.rs"]
mod tests;
