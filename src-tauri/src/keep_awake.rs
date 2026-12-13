//! The system's own way of keeping the machine from sleeping while another
//! machine is attached to this one: a power assertion on macOS, the
//! thread's execution state on Windows, and an inhibitor lock through
//! `systemd-inhibit` on Linux where there is one. None of them stops a
//! sleep the person asks for, such as closing the lid.

use chord_core::desktop_host::PowerHold;

/// The hold this system has.
pub fn power() -> Box<dyn PowerHold> {
    #[cfg(target_os = "macos")]
    return Box::new(mac::Assertion::default());
    #[cfg(windows)]
    return Box::new(win::ExecutionState::default());
    #[cfg(target_os = "linux")]
    return Box::new(linux::Inhibitor::default());
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    return Box::new(chord_core::desktop_host::NoHold);
}

/// What the hold says it is for, where the system shows it.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
const WHY: &str = "Chord: another machine is attached";

#[cfg(target_os = "macos")]
mod mac {
    use chord_core::desktop_host::PowerHold;
    use objc2_core_foundation::CFString;
    use objc2_io_kit::{
        kIOPMAssertionLevelOn, IOPMAssertionCreateWithName, IOPMAssertionID, IOPMAssertionRelease,
    };

    /// An assertion that keeps the system from sleeping when idle. The
    /// display may still sleep.
    #[derive(Default)]
    pub struct Assertion {
        id: Option<IOPMAssertionID>,
    }

    impl PowerHold for Assertion {
        fn hold(&mut self) -> bool {
            if self.id.is_some() {
                return true;
            }
            let kind = CFString::from_static_str("PreventUserIdleSystemSleep");
            let name = CFString::from_str(super::WHY);
            let mut id: IOPMAssertionID = 0;
            let made = unsafe {
                IOPMAssertionCreateWithName(
                    Some(&kind),
                    kIOPMAssertionLevelOn,
                    Some(&name),
                    &mut id,
                )
            };
            if made != 0 {
                eprintln!("keep awake: the power assertion was refused ({made:#x})");
                return false;
            }
            self.id = Some(id);
            true
        }

        fn release(&mut self) {
            if let Some(id) = self.id.take() {
                IOPMAssertionRelease(id);
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use std::sync::mpsc;

    use chord_core::desktop_host::PowerHold;
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
    };

    /// The execution state belongs to the thread that sets it, so it is
    /// set on a thread of its own that lives as long as the hold. The
    /// state ends with the thread.
    #[derive(Default)]
    pub struct ExecutionState {
        held: Option<mpsc::Sender<()>>,
    }

    impl PowerHold for ExecutionState {
        fn hold(&mut self) -> bool {
            if self.held.is_some() {
                return true;
            }
            let (release, released) = mpsc::channel::<()>();
            let (set, was_set) = mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("keep-awake".into())
                .spawn(move || {
                    let before =
                        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
                    let _ = set.send(before.0 != 0);
                    let _ = released.recv();
                    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
                });
            if spawned.is_err() || !was_set.recv().unwrap_or(false) {
                eprintln!("keep awake: the execution state could not be set");
                return false;
            }
            self.held = Some(release);
            true
        }

        fn release(&mut self) {
            if let Some(release) = self.held.take() {
                let _ = release.send(());
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::process::{Child, ChildStdin, Command, Stdio};

    use chord_core::desktop_host::PowerHold;

    /// A `systemd-inhibit` child holding an idle lock for as long as it
    /// runs. What it runs reads the app's end of a pipe, so the lock goes
    /// with the app even where the app is killed. Where there is no
    /// `systemd-inhibit`, nothing is held.
    #[derive(Default)]
    pub struct Inhibitor {
        child: Option<(Child, ChildStdin)>,
    }

    impl PowerHold for Inhibitor {
        fn hold(&mut self) -> bool {
            if self.child.is_some() {
                return true;
            }
            let spawned = Command::new("systemd-inhibit")
                .args([
                    "--what=idle",
                    "--who=Chord",
                    &format!("--why={}", super::WHY),
                    "--mode=block",
                    "cat",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            match spawned {
                Ok(mut child) => match child.stdin.take() {
                    Some(stdin) => {
                        self.child = Some((child, stdin));
                        true
                    }
                    None => {
                        let _ = child.kill();
                        let _ = child.wait();
                        false
                    }
                },
                Err(error) => {
                    eprintln!("keep awake: systemd-inhibit: {error}");
                    false
                }
            }
        }

        fn release(&mut self) {
            if let Some((mut child, stdin)) = self.child.take() {
                drop(stdin);
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    impl Drop for Inhibitor {
        fn drop(&mut self) {
            self.release();
        }
    }
}
