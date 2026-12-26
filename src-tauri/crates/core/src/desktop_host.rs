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
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub answered: bool,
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
        let kept = crate::newer_keys::kept(path, &[&[]], self)?;
        crate::hook::write_whole(path, &serde_json::to_string_pretty(&kept)?)
            .map_err(std::io::Error::other)
    }
}

/// The top-level switches stay off for readers without account isolation.
#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Accounts {
    open: bool,
    keep_awake: bool,
    #[serde(deserialize_with = "crate::newer_keys::table")]
    accounts: std::collections::BTreeMap<String, HostingSettings>,
}

impl Accounts {
    /// Bind an unscoped file only at the first known sign-in state.
    pub fn load(path: &Path, owner: Option<&str>) -> Result<Self, String> {
        let Ok(raw) = std::fs::read(path) else {
            return Ok(Self::default());
        };
        let Ok(mut book) = serde_json::from_slice::<Self>(&raw) else {
            return Ok(Self::default());
        };
        if book.open || book.keep_awake {
            if let Some(id) = owner {
                book.accounts.entry(id.into()).or_insert(HostingSettings {
                    open: book.open,
                    answered: book.open,
                    keep_awake: book.keep_awake,
                });
            }
            book.open = false;
            book.keep_awake = false;
            book.save(path)?;
        }
        Ok(book)
    }

    pub fn get(&self, owner: Option<&str>) -> HostingSettings {
        owner
            .and_then(|id| self.accounts.get(id))
            .copied()
            .unwrap_or_default()
    }

    pub fn set(
        &mut self,
        path: &Path,
        owner: &str,
        settings: HostingSettings,
    ) -> Result<(), String> {
        let previous = self.get(Some(owner));
        self.accounts.insert(owner.into(), settings);
        if let Err(error) = self.save(path) {
            self.accounts.insert(owner.into(), previous);
            return Err(error);
        }
        Ok(())
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        let kept =
            crate::newer_keys::kept(path, &[&[], &["accounts", crate::newer_keys::EACH]], self)
                .map_err(|error| error.to_string())?;
        crate::hook::write_whole(path, &kept.to_string())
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
    fn legacy_access_and_answers_belong_only_to_their_account() {
        let dir = crate::scratch::Scratch::new("hosting-accounts");
        let path = settings_path(dir.path());
        HostingSettings {
            open: true,
            keep_awake: true,
            ..Default::default()
        }
        .write(&path)
        .unwrap();
        let mut book = Accounts::load(&path, Some("first")).unwrap();
        assert!(book.get(Some("first")).open);
        assert!(!book.get(None).open);
        assert_eq!(book.get(Some("second")), HostingSettings::default());
        book.set(
            &path,
            "second",
            HostingSettings {
                answered: true,
                ..Default::default()
            },
        )
        .unwrap();
        let book = Accounts::load(&path, Some("second")).unwrap();
        assert!(book.get(Some("second")).answered);
        assert!(!book.get(Some("second")).open);
        assert!(book.get(Some("first")).keep_awake);
        assert!(book.get(Some("first")).open);
        assert!(!HostingSettings::read(&path).open);
        HostingSettings {
            open: true,
            ..Default::default()
        }
        .write(&path)
        .unwrap();
        Accounts::load(&path, None).unwrap();
        assert!(
            !Accounts::load(&path, Some("third"))
                .unwrap()
                .get(Some("third"))
                .open
        );
    }

    #[test]
    fn settings_are_off_until_kept_and_read_back_as_kept() {
        let dir = crate::scratch::Scratch::new("hosting-settings");
        let path = settings_path(dir.path());
        assert_eq!(HostingSettings::read(&path), HostingSettings::default());

        let kept = HostingSettings {
            open: true,
            answered: false,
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
