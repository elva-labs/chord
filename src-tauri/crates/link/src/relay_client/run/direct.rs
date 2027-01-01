//! Driver configuration outlives connections. Access belongs to one identity.
use super::*;
use crate::relay::direct::driver::{Access, Setup};
use crate::relay::journal::Direct;

pub(super) enum Source {
    Platform(Setup),
    #[cfg(any(test, feature = "test-support"))]
    Test(crate::relay::direct::driver::TestNetwork),
}

#[derive(Default)]
pub(super) struct Drivers {
    sources: [Option<Source>; 2],
    pub(super) installed: [Option<Access>; 2],
    pending: Arc<std::sync::atomic::AtomicBool>,
    viewing: Option<Id>,
    background: bool,
    locked: bool,
}

impl<H: Hosts> Running<H> {
    pub(super) fn configure(&mut self, host: bool, source: Source) {
        self.drivers.sources[usize::from(host)] = Some(source);
        self.install_drivers();
    }

    pub(super) fn install_drivers(&mut self) {
        let Some(me) = &self.me else { return };
        for index in 0..2 {
            let Some(source) = &self.drivers.sources[index] else {
                continue;
            };
            if index == 1 && !self.host.hosting() {
                continue;
            }
            let Some(access) = self.authority.direct_access(self.account.clone(), me) else {
                self.journal.direct(Direct::Authority);
                continue;
            };
            if self.drivers.installed[index]
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(&old.local, &access.local))
            {
                continue;
            }
            lock(&self.shared).direct_epochs[index] = Some(access.epoch.clone());
            self.drivers.installed[index] = Some(access.clone());
            let events = self.events.clone();
            let wake = move || {
                let _ = events.send(Event::Direct);
            };
            let pending = self.drivers.pending.clone();
            let mut driver = match source {
                Source::Platform(setup) => setup.install(access, pending, wake),
                #[cfg(any(test, feature = "test-support"))]
                Source::Test(network) => Driver::testing(network.clone(), access, pending, wake),
            };
            driver.record_in(self.journal.clone());
            driver.note(if index == 1 {
                Direct::Host
            } else {
                Direct::Phone
            });
            if index == 1 {
                self.host.install_direct(driver);
            } else {
                if self.drivers.background || self.drivers.locked {
                    driver.change(Change::Background, Instant::now());
                }
                self.direct = Some(driver);
            }
        }
    }

    pub(super) fn stop_host_driver(&mut self) {
        self.drivers.installed[1] = None;
        lock(&self.shared).direct_epochs[1] = None;
    }

    pub(super) fn select_link(&mut self, peer: Id, session: Id, now: Instant) {
        let Some(driver) = &mut self.direct else {
            return;
        };
        if self.drivers.viewing == Some(peer)
            || self.drivers.sources[0]
                .as_ref()
                .is_some_and(|s| !matches!(s, Source::Platform(_)))
        {
            driver.select(session, now);
        } else {
            driver.note(Direct::Unviewed);
        }
    }

    pub(super) fn direct_event(&mut self, event: &Event<H>) {
        let now = Instant::now();
        match event {
            Event::Direct => self
                .drivers
                .pending
                .store(false, std::sync::atomic::Ordering::Release),
            Event::LocalGrant => {
                if let Some(driver) = &mut self.direct {
                    driver.granted(now);
                }
            }
            Event::Viewing(device) => {
                self.drivers.viewing = *device;
                self.journal.direct(if device.is_some() {
                    Direct::Viewing
                } else {
                    Direct::Unviewed
                });
                if let Some(driver) = &mut self.direct {
                    if let Some((&id, _)) = self.sessions.iter().find(|(_, h)| {
                        Some(h.peer) == *device && matches!(h.session, Owner::Negotiated(_))
                    }) {
                        if self.drivers.locked {
                            driver.note(Direct::Locked);
                        }
                        if self.drivers.background {
                            driver.note(Direct::Background);
                        }
                        driver.select(id, now);
                    } else {
                        if device.is_some() {
                            driver.note(Direct::NoSession);
                        }
                        driver.deselect();
                    }
                }
            }
            Event::Locked(locked) => {
                self.drivers.locked = *locked;
                if let Some(driver) = &mut self.direct {
                    if *locked {
                        driver.stop_for(Direct::Locked);
                        driver.change(Change::Background, now);
                    } else if !self.drivers.background {
                        driver.change(Change::Foreground, now);
                    }
                }
            }
            Event::Background => {
                self.drivers.background = true;
                if let Some(driver) = &mut self.direct {
                    driver.change(Change::Background, now);
                }
            }
            Event::Check | Event::Resume => self.drivers.background = false,
            _ => {}
        }
        if let Some(change) = event.link_change() {
            if let Some(driver) = &mut self.direct {
                if !self.drivers.locked || !matches!(change, Change::Foreground) {
                    driver.change(change, now);
                }
            }
            let out = self.host.drive(Some(change));
            self.apply_host(out);
        }
    }
}
