//! What a desktop that lets the account's other machines open it keeps
//! for itself: whether it does, and whether it keeps the machine awake
//! while one is attached.
//!
//! Both are this machine's alone, kept in `remote/hosting.json` under the
//! app's folder, apart from `settings.json`, so settings sync never
//! carries them to another machine and an older build never reads them.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Whether this desktop may be opened, and whether it keeps the machine
/// awake while it is. Both are off until the person turns them on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HostingSettings {
    pub open: bool,
    pub keep_awake: bool,
}

/// Where the hosting settings are kept, under the app's folder.
pub fn settings_path(app: &Path) -> PathBuf {
    app.join("remote").join("hosting.json")
}

impl HostingSettings {
    /// The settings kept at `path`; off where none are kept or what is
    /// there does not read.
    pub fn read(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Keeps the settings at `path`, whole or not at all.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let partial = path.with_extension("json.partial");
        let kept = crate::newer_keys::kept(path, &[&[]], self)?;
        std::fs::write(&partial, serde_json::to_vec_pretty(&kept)?)?;
        std::fs::rename(partial, path)
    }
}

/// The system's way of keeping the machine from sleeping on its own.
pub trait PowerHold: Send {
    /// Holds the machine awake. Returns whether the hold was taken.
    fn hold(&mut self) -> bool;
    /// Lets the machine sleep again.
    fn release(&mut self);
}

/// Holds the machine awake while keeping it awake is wanted and a machine
/// is attached, and lets it go as soon as either stops.
pub struct KeepAwake {
    power: Box<dyn PowerHold>,
    wanted: bool,
    attached: bool,
    held: bool,
}

impl KeepAwake {
    pub fn new(power: Box<dyn PowerHold>, wanted: bool) -> Self {
        KeepAwake {
            power,
            wanted,
            attached: false,
            held: false,
        }
    }

    /// Whether keeping the machine awake is wanted.
    pub fn want(&mut self, wanted: bool) {
        self.wanted = wanted;
        self.settle();
    }

    /// Whether any machine is attached.
    pub fn attached(&mut self, attached: bool) {
        self.attached = attached;
        self.settle();
    }

    /// Whether the machine is held awake now.
    pub fn held(&self) -> bool {
        self.held
    }

    /// Lets the machine go, as the app quits.
    pub fn end(&mut self) {
        self.wanted = false;
        self.settle();
    }

    /// Takes or lets go of the hold to match. A hold that could not be
    /// taken is tried again at the next change.
    fn settle(&mut self) {
        let should = self.wanted && self.attached;
        if should && !self.held {
            self.held = self.power.hold();
        } else if !should && self.held {
            self.power.release();
            self.held = false;
        }
    }
}

/// Holds nothing, where the system has no way to keep itself awake.
pub struct NoHold;

impl PowerHold for NoHold {
    fn hold(&mut self) -> bool {
        false
    }

    fn release(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// The holds taken and let go, in order: true for a hold.
    #[derive(Clone, Default)]
    struct Recorded {
        calls: Arc<Mutex<Vec<bool>>>,
        refuse: Arc<Mutex<bool>>,
    }

    impl PowerHold for Recorded {
        fn hold(&mut self) -> bool {
            self.calls.lock().unwrap().push(true);
            !*self.refuse.lock().unwrap()
        }

        fn release(&mut self) {
            self.calls.lock().unwrap().push(false);
        }
    }

    impl Recorded {
        fn calls(&self) -> Vec<bool> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[test]
    fn holds_only_while_wanted_and_attached_and_lets_go_when_the_last_leaves() {
        let power = Recorded::default();
        let mut awake = KeepAwake::new(Box::new(power.clone()), true);
        assert!(!awake.held());
        assert!(power.calls().is_empty());

        awake.attached(true);
        assert!(awake.held());
        // A second machine attaching takes no second hold.
        awake.attached(true);
        assert_eq!(power.calls(), vec![true]);

        awake.attached(false);
        assert!(!awake.held());
        assert_eq!(power.calls(), vec![true, false]);
    }

    #[test]
    fn off_by_default_holds_nothing_and_turning_it_off_lets_go() {
        let power = Recorded::default();
        let mut awake = KeepAwake::new(Box::new(power.clone()), false);
        awake.attached(true);
        assert!(power.calls().is_empty());

        awake.want(true);
        assert!(awake.held());
        awake.want(false);
        assert!(!awake.held());
        assert_eq!(power.calls(), vec![true, false]);

        awake.want(true);
        awake.end();
        assert!(!awake.held());
        assert_eq!(power.calls(), vec![true, false, true, false]);
    }

    #[test]
    fn a_hold_refused_is_tried_again_and_never_let_go() {
        let power = Recorded::default();
        *power.refuse.lock().unwrap() = true;
        let mut awake = KeepAwake::new(Box::new(power.clone()), true);
        awake.attached(true);
        assert!(!awake.held());

        *power.refuse.lock().unwrap() = false;
        awake.attached(true);
        assert!(awake.held());
        awake.attached(false);
        assert_eq!(power.calls(), vec![true, true, false]);
    }

    #[test]
    fn settings_are_off_until_kept_and_read_back_as_kept() {
        let dir = crate::scratch::Scratch::new("hosting-settings");
        let path = settings_path(dir.path());
        assert_eq!(HostingSettings::read(&path), HostingSettings::default());

        let kept = HostingSettings {
            open: true,
            keep_awake: true,
        };
        kept.write(&path).unwrap();
        assert_eq!(HostingSettings::read(&path), kept);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"keepAwake\": true"), "{text}");

        std::fs::write(&path, "not json").unwrap();
        assert_eq!(HostingSettings::read(&path), HostingSettings::default());
    }

    #[test]
    fn settings_a_newer_version_wrote_keep_the_keys_not_known_here() {
        let dir = crate::scratch::Scratch::new("hosting-newer");
        let path = settings_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"open":true,"keepAwake":true,"hours":[9,17]}"#).unwrap();
        let mut settings = HostingSettings::read(&path);
        settings.open = false;
        settings.write(&path).unwrap();
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            kept,
            serde_json::json!({ "open": false, "keepAwake": true, "hours": [9, 17] })
        );
    }
}
