//! The system going to sleep and waking, as the account hears it, and the
//! wake as the connections to other machines hear it: one that was lost
//! tries again at once.
//!
//! The account's refresh tokens are spent once, so a refresh whose answer
//! is lost to sleep signs the machine out at the next. The account is told
//! when the system is going to sleep, so no refresh starts and one under
//! way saves before the sleep goes ahead, and when it has woken fully, with
//! a user at it. A wake the system makes on its own, for maintenance with
//! the display off, does not count: the account stays asleep through it.
//!
//! On macOS the root power domain's notifications are heard on a thread
//! with a run loop of its own, so that waiting for the account holds up
//! neither the windows nor the sleep for longer than [`SLEEP_WAIT`]. Every
//! sleep, the lid's and a maintenance sleep's alike, sends "will sleep"
//! first; the sleep waits for the answer. A full wake is the workspace's
//! "did wake" or "screens did wake", which a maintenance wake does not
//! post, or the root domain's "has powered on" with the main display awake.
//! "Has powered on" alone comes with both kinds of wake, and also after a
//! sleep that was called off once "will sleep" was answered. The window
//! gaining focus also counts as a full wake.
//!
//! Other machines attached to this one hear the sleep too, so they can say
//! it is asleep rather than gone. On Linux they hear it from logind's
//! `PrepareForSleep`, which the app holds back with a delay lock until they
//! are told; on Windows from a suspend notification, which the system
//! waits on.
//!
//! On Linux and Windows the account is told of neither, so nothing holds a
//! sleep for a refresh there. The connections hear a wake there all the
//! same, from the clocks: a thread looks every [`CLOCK_LOOK`], and a look
//! that comes [`SLEPT`] or more late on the wall clock (Linux's monotonic
//! clock stops in a sleep) or on the monotonic one (Windows' does not) was
//! held up by a sleep. That hears a wake up to a look late, also hears the
//! wall clock being set forward, and cannot tell a maintenance wake from a
//! full one.

use std::io::Write;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use chord_core::Core;

/// The longest the sleep is held up for a refresh under way to save. The
/// system waits 30 seconds for an answer before it sleeps anyway.
pub const SLEEP_WAIT: Duration = Duration::from_secs(20);

/// The longest the app's end waits for a refresh under way to save.
pub const QUIT_WAIT: Duration = Duration::from_secs(5);

/// What else hears the system going to sleep, besides the account.
static ON_SLEEP: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Runs `heard` each time the system is going to sleep, where the system
/// says so. The first one given is the one kept.
pub fn on_sleep(heard: impl Fn() + Send + Sync + 'static) {
    let _ = ON_SLEEP.set(Box::new(heard));
}

/// The system is going to sleep. Returns once what else hears it is done
/// and the account has nothing left to save, or after [`SLEEP_WAIT`].
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn going_to_sleep(core: &Core) {
    if let Some(heard) = ON_SLEEP.get() {
        heard();
    }
    if let Ok(account) = core.account() {
        if !account.sleeping(SLEEP_WAIT) {
            let _ = writeln!(
                std::io::stderr(),
                "account: a call to the account was still under way at sleep"
            );
        }
    }
}

/// The system is going to sleep, heard where the account is not told of
/// it: only what else hears it is told.
#[cfg(any(target_os = "linux", windows))]
fn going_to_sleep_unheard_by_the_account() {
    if let Some(heard) = ON_SLEEP.get() {
        heard();
    }
}

/// What else hears the system wake fully, besides the account.
static ON_WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Runs `heard` each time the system wakes fully. The first one given is
/// the one kept.
pub fn on_wake(heard: impl Fn() + Send + Sync + 'static) {
    let _ = ON_WAKE.set(Box::new(heard));
}

/// The system woke fully, with a user at it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn woke(core: &Core) {
    if let Ok(account) = core.account() {
        account.woke();
    }
    if let Some(heard) = ON_WAKE.get() {
        heard();
    }
}

/// The system woke as the clocks tell it, where nothing else does: only
/// what else hears the wake is told.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn woke_by_the_clocks() {
    if let Some(heard) = ON_WAKE.get() {
        heard();
    }
}

/// How often the clocks are looked at for a sleep, where the system says
/// nothing of one.
#[cfg_attr(target_os = "macos", allow(dead_code))]
const CLOCK_LOOK: Duration = Duration::from_secs(5);

/// How late a look must come to count as held up by a sleep.
#[cfg_attr(target_os = "macos", allow(dead_code))]
const SLEPT: Duration = Duration::from_secs(10);

/// Whether a look meant to come `meant` after the last came late enough,
/// on the monotonic clock or the wall clock, to have slept between. A
/// wall clock set back says nothing.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn slept(meant: Duration, monotonic: Duration, wall: Option<Duration>) -> bool {
    let late = |gone: Duration| gone.saturating_sub(meant) >= SLEPT;
    late(monotonic) || wall.is_some_and(late)
}

/// Looks at the clocks on a thread of its own for as long as the app runs.
#[cfg(not(target_os = "macos"))]
fn watch_the_clocks() {
    let spawned = std::thread::Builder::new()
        .name("wake-clocks".into())
        .spawn(|| {
            let mut monotonic = std::time::Instant::now();
            let mut wall = std::time::SystemTime::now();
            loop {
                std::thread::sleep(CLOCK_LOOK);
                let (monotonic_now, wall_now) =
                    (std::time::Instant::now(), std::time::SystemTime::now());
                if slept(
                    CLOCK_LOOK,
                    monotonic_now - monotonic,
                    wall_now.duration_since(wall).ok(),
                ) {
                    woke_by_the_clocks();
                }
                (monotonic, wall) = (monotonic_now, wall_now);
            }
        });
    if let Err(error) = spawned {
        eprintln!("wake clocks: {error}");
    }
}

/// The app is ending: a refresh under way is given [`QUIT_WAIT`] to save.
pub fn ending(core: &Core) {
    if let Ok(account) = core.account() {
        if !account.ending(QUIT_WAIT) {
            eprintln!("account: a call to the account was still under way at the end");
        }
    }
}

/// Starts telling the account of the system's sleep and wake. Called once,
/// on the main thread.
pub fn install(core: &Arc<Core>) {
    #[cfg(target_os = "macos")]
    mac::install(core);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = core;
        watch_the_clocks();
    }
    #[cfg(target_os = "linux")]
    linux::hear_sleep();
    #[cfg(windows)]
    windows_sleep::hear_sleep();
}

#[cfg(target_os = "linux")]
mod linux {
    use std::pin::Pin;

    use zbus::export::futures_core::Stream;
    use zbus::{Connection, OwnedFd, Proxy};

    /// Listens to logind on a thread of its own for as long as the app
    /// runs. Where there is no logind, nothing is heard.
    pub fn hear_sleep() {
        let spawned = std::thread::Builder::new()
            .name("sleep-logind".into())
            .spawn(|| {
                if let Err(error) = listen() {
                    eprintln!("sleep: logind: {error}");
                }
            });
        if let Err(error) = spawned {
            eprintln!("sleep: {error}");
        }
    }

    /// A delay lock on sleep, which holds a sleep back until it is let go
    /// or logind's delay runs out.
    async fn delay(manager: &Proxy<'_>) -> Option<OwnedFd> {
        manager
            .call(
                "Inhibit",
                &(
                    "sleep",
                    "Chord",
                    "Telling the machines attached that this one sleeps",
                    "delay",
                ),
            )
            .await
            .ok()
    }

    /// Holds a delay lock while awake; at `PrepareForSleep` tells what
    /// hears the sleep and lets the sleep go ahead, and takes the lock
    /// again on waking.
    fn listen() -> zbus::Result<()> {
        zbus::block_on(async {
            let bus = Connection::system().await?;
            let manager = Proxy::new(
                &bus,
                "org.freedesktop.login1",
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
            )
            .await?;
            let mut signals = manager.receive_signal("PrepareForSleep").await?;
            let mut lock = delay(&manager).await;
            while let Some(signal) =
                std::future::poll_fn(|cx| Pin::new(&mut signals).poll_next(cx)).await
            {
                let Ok(going) = signal.body().deserialize::<bool>() else {
                    continue;
                };
                if going {
                    super::going_to_sleep_unheard_by_the_account();
                    lock = None;
                } else if lock.is_none() {
                    lock = delay(&manager).await;
                }
            }
            drop(lock);
            Ok(())
        })
    }
}

#[cfg(windows)]
mod windows_sleep {
    use std::ffi::c_void;

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Power::{
        PowerRegisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMSUSPEND};

    unsafe extern "system" fn heard(
        _context: *const c_void,
        kind: u32,
        _setting: *const c_void,
    ) -> u32 {
        if kind == PBT_APMSUSPEND {
            super::going_to_sleep_unheard_by_the_account();
        }
        0
    }

    /// Asks the system to say each suspend, for as long as the app runs.
    pub fn hear_sleep() {
        let parameters: &'static mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS =
            Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
                Callback: Some(heard),
                Context: std::ptr::null_mut(),
            }));
        let mut handle: *mut c_void = std::ptr::null_mut();
        let result = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                HANDLE(std::ptr::from_mut(parameters).cast()),
                &mut handle,
            )
        };
        if let Err(error) = result.ok() {
            eprintln!("sleep: the suspend notification: {error}");
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, OnceLock};

    use chord_core::Core;
    use objc2_app_kit::{
        NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceScreensDidWakeNotification,
    };
    use objc2_core_foundation::{kCFRunLoopDefaultMode, CFRunLoop};
    use objc2_core_graphics::{CGDisplayIsAsleep, CGMainDisplayID};
    use objc2_foundation::NSNotification;
    use objc2_io_kit::{
        io_object_t, io_service_t, kIOMessageCanSystemSleep, kIOMessageSystemHasPoweredOn,
        kIOMessageSystemWillSleep, IOAllowPowerChange, IONotificationPort, IONotificationPortRef,
        IORegisterForSystemPower,
    };

    /// The core the notifications are for, set once.
    static CORE: OnceLock<Arc<Core>> = OnceLock::new();
    /// The connection to the root power domain that answers go to.
    static ROOT: AtomicU32 = AtomicU32::new(0);

    pub fn install(core: &Arc<Core>) {
        if CORE.set(core.clone()).is_err() {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("power-events".into())
            .spawn(listen);
        if let Err(error) = spawned {
            eprintln!("power events: {error}");
        }
        let block = block2::RcBlock::new(|_: NonNull<NSNotification>| {
            if let Some(core) = CORE.get() {
                super::woke(core);
            }
        });
        // The workspace's own centre, which is where it posts the wakes. The
        // observations last as long as the app.
        let centre = NSWorkspace::sharedWorkspace().notificationCenter();
        for name in unsafe {
            [
                NSWorkspaceDidWakeNotification,
                NSWorkspaceScreensDidWakeNotification,
            ]
        } {
            let token = unsafe {
                centre.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
            };
            std::mem::forget(token);
        }
    }

    /// Registers for the root domain's notifications and runs this thread's
    /// run loop for them, for the life of the app.
    fn listen() {
        let mut port: IONotificationPortRef = std::ptr::null_mut();
        let mut notifier: io_object_t = 0;
        let root = unsafe {
            IORegisterForSystemPower(std::ptr::null_mut(), &mut port, Some(heard), &mut notifier)
        };
        if root == 0 || port.is_null() {
            eprintln!("power events: the root power domain could not be reached");
            return;
        }
        ROOT.store(root, Ordering::SeqCst);
        let Some(source) = (unsafe { IONotificationPort::run_loop_source(port) }) else {
            eprintln!("power events: the notifications have no run loop source");
            return;
        };
        let Some(run_loop) = CFRunLoop::current() else {
            return;
        };
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
        CFRunLoop::run();
    }

    /// A message from the root power domain. "Can sleep" and "will sleep"
    /// must be answered; the first at once, the second once the account
    /// has nothing left to save. "Has powered on" is not answered. A panic
    /// is caught here, short of IOKit, and the answer is given regardless.
    unsafe extern "C-unwind" fn heard(
        _refcon: *mut c_void,
        _service: io_service_t,
        message: u32,
        argument: *mut c_void,
    ) {
        let _ = std::panic::catch_unwind(|| {
            let Some(core) = CORE.get() else {
                return;
            };
            if message == kIOMessageSystemWillSleep {
                super::going_to_sleep(core);
            } else if message == kIOMessageSystemHasPoweredOn
                && !CGDisplayIsAsleep(CGMainDisplayID())
            {
                super::woke(core);
            }
        });
        if message == kIOMessageCanSystemSleep || message == kIOMessageSystemWillSleep {
            IOAllowPowerChange(ROOT.load(Ordering::SeqCst), argument as isize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_held_up_on_either_clock_slept() {
        let meant = CLOCK_LOOK;
        let on_time = meant + Duration::from_millis(30);
        assert!(!slept(meant, on_time, Some(on_time)));
        // Linux: the monotonic clock stopped, the wall clock went on.
        assert!(slept(
            meant,
            on_time,
            Some(meant + Duration::from_secs(600))
        ));
        // Windows: both went on.
        assert!(slept(
            meant,
            meant + Duration::from_secs(600),
            Some(meant + Duration::from_secs(600))
        ));
        // A wall clock set back says nothing.
        assert!(!slept(meant, on_time, None));
        assert!(!slept(meant, meant + Duration::from_secs(9), None));
    }
}
