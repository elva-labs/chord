//! Following over the account a paired phone's client is in: the relay
//! client with no hosting, the account's machines, and the record reader.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use chord_link::account_api::CHORD_VERSION;
use chord_link::account_crypto::phone_pairing;
use chord_link::account_crypto::wire::{Id, Platform};
use chord_link::account_devices;
use chord_link::account_records::Reader;
use chord_link::account_signin::Client;
use chord_link::connection::Carried;
use chord_link::relay::mqtt::Carrier;
use chord_link::relay_client::{
    map_path, removals_path, ClientAccount, Listed, NoHost, RelayClient, Row, Standing,
};

use crate::mail::Mail;

use super::follow::{wait_after, Changed, Records, Relay};

/// How often the account's machines are listed again, besides when the
/// records say they changed and when asked to look.
const LIST_EVERY: Duration = Duration::from_secs(5 * 60);

/// The account's machines as last listed, kept for as long as the phone
/// follows the account, across the relay clients it closes in the
/// background and starts again.
///
/// The listing goes to the network on a thread of its own, so asking for
/// the machines never waits on it: it answers the last listing, and starts
/// a new one when that is old, when asked to look, or when there is none.
/// A listing that fails keeps the last one and is tried again after a wait
/// that doubles, up to a minute; a look tries it at once.
#[derive(Default)]
pub struct Listing {
    listed: Mutex<Kept>,
    /// Asked to look: the next ask lists again, whatever the wait.
    stale: AtomicBool,
    /// A listing is under way.
    listing: AtomicBool,
}

#[derive(Default)]
struct Kept {
    machines: Vec<Listed>,
    /// When the machines were last listed, none before they were.
    at: Option<Instant>,
    /// The listings that failed since the last one that did not.
    failed: u32,
    /// When a listing failed last.
    failed_at: Option<Instant>,
}

impl Listing {
    /// Marks the listing old, so the next ask lists again.
    pub fn look(&self) {
        self.stale.store(true, Ordering::SeqCst);
    }

    /// The machines as last listed. Starts listing them with `list` on a
    /// thread of its own when that is due, calling `changed` once it is
    /// done.
    pub fn ask(
        self: &Arc<Self>,
        list: impl FnOnce() -> Result<Vec<Listed>, String> + Send + 'static,
        changed: Changed,
    ) -> Vec<Listed> {
        let (machines, due) = {
            let listed = lock(&self.listed);
            let old = listed.at.is_none_or(|at| at.elapsed() >= LIST_EVERY);
            let waited = listed
                .failed_at
                .is_none_or(|at| at.elapsed() >= wait_after(listed.failed.saturating_sub(1)));
            let due = self.stale.load(Ordering::SeqCst) || (old && waited);
            (clone_listed(&listed.machines), due)
        };
        if due && !self.listing.swap(true, Ordering::SeqCst) {
            self.stale.store(false, Ordering::SeqCst);
            let listing = Arc::clone(self);
            thread::spawn(move || {
                let listed = list();
                {
                    let mut kept = lock(&listing.listed);
                    match listed {
                        Ok(machines) => {
                            *kept = Kept {
                                machines,
                                at: Some(Instant::now()),
                                failed: 0,
                                failed_at: None,
                            };
                        }
                        Err(_) => {
                            kept.failed += 1;
                            kept.failed_at = Some(Instant::now());
                        }
                    }
                }
                listing.listing.store(false, Ordering::SeqCst);
                changed();
            });
        }
        machines
    }
}

/// The relay client of a phone, which hosts nothing, and the account's
/// machines it lists.
pub struct AccountRelay {
    client: Client,
    relay: RelayClient<NoHost>,
    journal: chord_link::relay::journal::Journal,
    listing: Arc<Listing>,
    changed: Changed,
    mail: Arc<Mail>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl AccountRelay {
    /// Starts the relay client of `client`, keeping its machine map and
    /// removals in `folder`, answering other devices' checks of record
    /// versions from `reader`, listing the account's machines into
    /// `listing`, and telling `mail` which of them collect messages.
    pub fn start(
        client: Client,
        reader: Arc<Reader>,
        listing: Arc<Listing>,
        folder: &Path,
        changed: Changed,
        journal: chord_link::relay::journal::Journal,
        mail: Arc<Mail>,
    ) -> Self {
        let relay = RelayClient::start_recording(
            Arc::new(ClientAccount::new(client.clone())),
            NoHost,
            vec![Carrier::Tls, Carrier::WebSocket],
            map_path(folder),
            removals_path(folder),
            reader,
            Arc::clone(&changed),
            journal.clone(),
        );
        #[cfg(target_os = "android")]
        if let Some(setup) = crate::android::direct(journal.clone()) {
            relay.tell(chord_link::relay_client::Event::EnableDirect(setup));
        } else {
            journal.direct(chord_link::relay::journal::Direct::Bridge);
        }
        AccountRelay {
            journal,
            client,
            relay,
            listing,
            changed,
            mail,
        }
    }

    /// The account's machines as last listed, listed again on a thread of
    /// its own when due.
    fn listed(&self) -> Vec<Listed> {
        let client = self.client.clone();
        let mail = Arc::clone(&self.mail);
        let life = mail.life();
        self.listing.ask(
            move || {
                let machines = account_devices::list(&client).map_err(|error| error.to_string())?;
                if holds_another_version(&machines.devices) {
                    // A report that fails is made again with the next listing.
                    let _ = account_devices::announce_version(&client);
                }
                let collect = machines.devices.iter();
                let collect = collect.filter(|machine| machine.collects_messages);
                let images = collect.clone().filter(|machine| machine.collects_parts);
                let images = images.map(|machine| machine.id).collect();
                let collect = collect.map(|machine| machine.id).collect();
                let (asking, now) = (client.clone(), crate::mail::now_millis() / 1000);
                // It may ask the account, which the list does not wait for.
                thread::spawn(move || mail.learn(&asking, life, collect, images, now));
                Ok(machines
                    .devices
                    .into_iter()
                    .filter(|machine| phone_pairing::platform_name(machine.platform).is_none())
                    .map(|machine| Listed {
                        device: machine.id,
                        name: machine.label.ok().map(|label| label.to_string()),
                        platform: platform_name(machine.platform),
                        chord_version: machine.chord_version,
                        last_seen: machine.last_seen,
                        current: machine.current,
                        collects: machine.collects_messages,
                    })
                    .collect())
            },
            Arc::clone(&self.changed),
        )
    }
}

/// Whether the account holds, for this phone, another version than the one
/// running, as after an update of the app.
fn holds_another_version(machines: &[account_devices::Machine]) -> bool {
    machines
        .iter()
        .any(|machine| machine.current && machine.chord_version != CHORD_VERSION)
}

fn clone_listed(listed: &[Listed]) -> Vec<Listed> {
    listed
        .iter()
        .map(|machine| Listed {
            device: machine.device,
            name: machine.name.clone(),
            platform: machine.platform.clone(),
            chord_version: machine.chord_version.clone(),
            last_seen: machine.last_seen,
            current: machine.current,
            collects: machine.collects,
        })
        .collect()
}

/// A platform as the account names it.
fn platform_name(platform: Platform) -> String {
    serde_json::to_value(platform)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}

impl Relay for AccountRelay {
    fn listed_devices(&self) -> Option<Vec<String>> {
        let kept = lock(&self.listing.listed);
        kept.at
            .map(|_| kept.machines.iter().map(|m| m.device.to_string()).collect())
    }
    fn standing(&self) -> Standing {
        self.relay.standing()
    }

    /// While the relay is not connected nothing is heard of any machine,
    /// so each is offline.
    fn rows(&self) -> Vec<Row> {
        let connected = self.relay.standing() == Standing::Connected;
        let mut rows = self.relay.rows(&self.listed());
        if !connected {
            for row in &mut rows {
                row.state = "offline";
                row.choosable = false;
            }
        }
        rows
    }

    fn open(&self, device: &str, wait: Duration) -> Result<Carried, String> {
        let device: Id = device
            .parse()
            .map_err(|_| format!("{device} is not a machine's id"))?;
        self.relay.open_within(device, wait)
    }

    fn follow_attempt(&self, device: &str) -> Option<chord_link::relay_client::follow::Attempt> {
        Some(self.relay.follow_attempt(device.parse().ok()?))
    }

    fn journal(&self) -> Option<chord_link::relay::journal::Journal> {
        Some(self.journal.clone())
    }

    fn look(&self) {
        self.listing.look();
        self.relay.look();
    }

    #[cfg(target_os = "android")]
    fn direct(&self, event: chord_link::relay_client::Event<NoHost>) {
        self.relay.tell(event);
    }

    fn metered(&self) {
        self.relay.tell(chord_link::relay_client::Event::Metered);
    }

    fn check(&self) {
        self.relay.tell(chord_link::relay_client::Event::Resume);
    }

    fn refresh_listing(&self) {
        self.listing.look();
    }

    fn reconnect(&self) {
        self.relay.network_changed();
    }

    fn stop(&self) {
        self.relay.stop();
    }

    fn stop_waiting(&self, within: std::time::Duration) -> bool {
        self.relay.quit(within)
    }
}

/// The synced records, from the reader.
pub struct AccountRecords {
    /// Tells the page after the sealed record cache changes.
    pub changed: Changed,
    pub reader: Arc<Reader>,
    /// Called when a refresh finds the phone removed from the account, or
    /// left out of a new key, which has deleted its keys.
    pub gone: Gone,
}

/// Called when the phone finds itself out of its account.
pub type Gone = crate::pairing::Gone;

impl Records for AccountRecords {
    fn refresh(&self) -> bool {
        match self.reader.refresh() {
            Ok(refreshed) => {
                #[cfg(target_os = "android")]
                if self.reader.inbox_enabled() {
                    crate::background_android::sync(false);
                }
                // What does not reach the account waits for the next refresh.
                let _ = chord_link::account_hints::send(&self.reader);
                if refreshed.records {
                    (self.changed)();
                }
                refreshed.devices
            }
            Err(error) => {
                if out_of_the_account(&error) {
                    (self.gone)(crate::pairing::Interruption::Removed);
                } else if matches!(
                    error,
                    chord_link::account_records::Error::Keys(
                        chord_link::account_phone::keys::Error::SetupNeeded
                    )
                ) {
                    (self.gone)(crate::pairing::Interruption::KeyChanged);
                }
                false
            }
        }
    }
}

/// Whether a refresh failed because the phone is no longer in the account:
/// removed, left out of a new key, or with nothing left of its pairing.
pub fn out_of_the_account(error: &chord_link::account_records::Error) -> bool {
    use chord_link::account_phone::keys::Error as Keys;
    use chord_link::account_records::Error as Records;
    matches!(error, Records::Keys(Keys::Removed | Keys::NotPaired))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn held(current: bool, version: &str) -> account_devices::Machine {
        account_devices::Machine {
            id: Id::from([7; 16]),
            label: Ok(String::from("phone").into()),
            platform: Platform::Android,
            chord_version: version.into(),
            registered: 0,
            last_seen: 0,
            current,
            added_by: None,
            collects_messages: false,
            collects_parts: false,
        }
    }

    #[test]
    fn only_this_phone_s_own_stale_version_asks_for_a_report() {
        assert!(holds_another_version(&[held(true, "0.0.1")]));
        assert!(!holds_another_version(&[held(true, CHORD_VERSION)]));
        // Another device's version is its own to report.
        assert!(!holds_another_version(&[
            held(false, "0.0.1"),
            held(true, CHORD_VERSION),
        ]));
        // A phone the account does not list has nothing to correct.
        assert!(!holds_another_version(&[held(false, "0.0.1")]));
    }

    fn machine(n: u8) -> Listed {
        Listed {
            device: Id::from([n; 16]),
            name: Some(format!("m{n}")),
            platform: "linux".into(),
            chord_version: "1.0.0".into(),
            last_seen: 0,
            current: false,
            collects: false,
        }
    }

    /// Asks `listing`, listing with `answer` and counting into `asked`,
    /// and waits for the listing to be done when one started.
    fn ask(
        listing: &Arc<Listing>,
        asked: &Arc<Mutex<usize>>,
        answer: Result<Vec<Listed>, String>,
    ) -> Vec<Listed> {
        let (done, wait) = mpsc::channel();
        let counted = Arc::clone(asked);
        let machines = listing.ask(
            move || {
                *lock(&counted) += 1;
                answer
            },
            Arc::new(move || {
                let _ = done.send(());
            }),
        );
        let _ = wait.recv_timeout(Duration::from_millis(200));
        machines
    }

    fn devices(machines: &[Listed]) -> Vec<Id> {
        machines.iter().map(|m| m.device).collect()
    }

    #[test]
    fn asking_never_waits_on_the_network() {
        let listing = Arc::new(Listing::default());
        let at = Instant::now();
        let machines = listing.ask(
            || {
                thread::sleep(Duration::from_millis(500));
                Ok(vec![machine(1)])
            },
            Arc::new(|| {}),
        );
        assert!(machines.is_empty());
        assert!(at.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn a_listing_is_kept_and_listed_again_only_when_due_or_asked_to_look() {
        let listing = Arc::new(Listing::default());
        let asked = Arc::new(Mutex::new(0));
        ask(&listing, &asked, Ok(vec![machine(1)]));
        let kept = ask(&listing, &asked, Ok(vec![machine(2)]));
        assert_eq!(devices(&kept), [Id::from([1; 16])]);
        assert_eq!(*lock(&asked), 1);
        listing.look();
        ask(&listing, &asked, Ok(vec![machine(2)]));
        assert_eq!(*lock(&asked), 2);
        assert_eq!(
            devices(&ask(&listing, &asked, Ok(vec![]))),
            [Id::from([2; 16])]
        );
    }

    #[test]
    fn a_failed_listing_keeps_the_last_and_waits_before_it_is_tried_again() {
        let listing = Arc::new(Listing::default());
        let asked = Arc::new(Mutex::new(0));
        ask(&listing, &asked, Ok(vec![machine(1)]));
        listing.look();
        let kept = ask(&listing, &asked, Err("offline".into()));
        assert_eq!(devices(&kept), [Id::from([1; 16])]);
        lock(&listing.listed).at = None;
        for _ in 0..5 {
            ask(&listing, &asked, Err("offline".into()));
        }
        assert_eq!(*lock(&asked), 2, "a failure is not tried again at once");
        assert_eq!(
            devices(&ask(&listing, &asked, Ok(vec![]))),
            [Id::from([1; 16])]
        );
        listing.look();
        ask(&listing, &asked, Err("offline".into()));
        assert_eq!(*lock(&asked), 3, "a look tries it at once");
    }
}
