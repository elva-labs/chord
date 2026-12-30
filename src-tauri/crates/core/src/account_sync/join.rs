//! Setting the records up with an account, and the machine's sync
//! switches.
//!
//! # The first machine and the next
//!
//! [`Engine::start`] lists the account's records the first time the
//! engine runs for an account. An account that holds none takes what this
//! machine holds, each field stamped fresh. Records that hold what this
//! machine holds are taken as they are, and so are named things only one
//! side has: this machine's are written, the account's are laid over this
//! machine, or wait for approval for a kind that waits. Otherwise nothing
//! is merged by time, since the two sides were never the same thing: the
//! engine waits until the caller asks the user and calls
//! [`Engine::choose`] with the answers. These are the [`Differences`]:
//!
//! - The single kinds whose records differ, with one [`Choice`] for all of
//!   them at once. With [`Choice::Account`] the account's records are
//!   taken as they are and this machine's values are set aside in the
//!   account's folder first. With [`Choice::ThisMachine`] this machine's
//!   values are written over the account's, every field with a fresh time,
//!   so they win everywhere. Fields this build does not know are left as
//!   the account holds them.
//! - Each name both sides hold with different content, a [`Clash`], with a
//!   [`Keep`] for each. [`Keep::Both`], the default, gives this machine's
//!   copy the machine's name, as in "reviewer (MacBook Air)", and takes
//!   the account's under its own name. [`Keep::Account`] sets this
//!   machine's aside and takes the account's. [`Keep::ThisMachine`] writes
//!   this machine's over the account's, every field fresh. The style sheet
//!   is one per machine, and a harness manifest's id is its file's name,
//!   so for either both is the account's, with this machine's set aside.
//!
//! The account's things of a kind that waits for approval wait here as
//! anywhere: what the account holds is laid only once approved, and this
//! machine keeps its own until then. A clash the user answered with both
//! or the account's is the exception when the dialog showed every way the
//! two copies differ (see [`dialog`](super::dialog)): the account's copy
//! is approved as shown, so it is laid and not asked about again. For
//! both, that holds once this machine's copy took the machine's name; a
//! copy that could not be renamed stays, and the account's waits. When the
//! dialog cut or left out a difference, the account's copy holds anything
//! else by the time the choice is made, or the caller did not say what was
//! shown, the account's copy waits as any other.
//!
//! The one-time hints are never a difference: what either side holds is
//! joined with the other's, see [`hints`](super::hints).
//!
//! A machine whose settings are only what a new install wrote by itself has
//! nothing of its own to keep, so it takes the account's without asking,
//! with its own set aside as for [`Choice::Account`], unless what differs
//! is kept outside the settings: a plugin, the style sheet or a harness
//! manifest. The account's things of a kind that waits for approval wait
//! there too.
//!
//! A field this machine syncs and the account's record does not hold is not
//! a difference: with either choice it is written from this machine. A
//! plugin on in the account's record and not installed here is offered,
//! not a difference.
//!
//! # Switches
//!
//! A part switched off neither sends nor applies its kinds; the feed is
//! still read past them. Switching a part on lists its kinds again and
//! merges them in by time, and what changed here meanwhile is stamped
//! fresh, so it wins.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use super::approval;
use super::dialog;
use super::engine::{self, parts_on, switched_on, At, Engine, Error, Incoming, Listing, Pulled};
use super::items::{self, Fields, Here, Ids, Lay};
use super::kinds::{self, Kind, Part, Shape, KINDS, MAIN};
use super::state::{Setup, State};
use crate::settings::Settings;

/// Which side wins when the account and this machine hold different single
/// records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// "Use the account's".
    Account,
    /// "Keep this machine's".
    ThisMachine,
}

/// Which copy of a name both sides hold with different content is kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Keep {
    /// Both: this machine's under the machine's name.
    #[default]
    Both,
    /// The account's.
    Account,
    /// This machine's.
    ThisMachine,
}

/// A name both sides hold with different content, with both sides' copies
/// for the user to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    pub kind: &'static str,
    /// The record id the name draws.
    pub id: String,
    pub name: String,
    /// This machine's copy.
    pub here: Fields,
    /// The account's copy.
    pub account: Fields,
}

/// What differs between the account and this machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Differences {
    /// The single kinds whose records differ.
    pub kinds: Vec<&'static str>,
    pub names: Vec<Clash>,
}

impl Differences {
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty() && self.names.is_empty()
    }
}

/// The user's answers for the names that clash.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    /// This machine's name, which a copy kept beside the account's takes.
    pub machine: String,
    /// What to keep of each clash, by kind and record id. A clash not
    /// named keeps both.
    pub keep: BTreeMap<(String, String), Keep>,
    /// The account's copy of each clash as the user was shown it, by kind
    /// and record id. Keeping both or the account's approves the
    /// account's copy of a kind that waits only while it holds this.
    pub shown: BTreeMap<(String, String), Fields>,
}

impl Names {
    pub fn new(machine: &str) -> Self {
        Names {
            machine: machine.to_string(),
            keep: BTreeMap::new(),
            shown: BTreeMap::new(),
        }
    }

    /// Keeps `keep` for the clash of `kind` and record `id`.
    pub fn with(mut self, kind: &str, id: &str, keep: Keep) -> Self {
        self.keep.insert((kind.to_string(), id.to_string()), keep);
        self
    }

    /// Notes `account` as the account's copy of the clash of `kind` and
    /// record `id` the user was shown.
    pub fn shown(mut self, kind: &str, id: &str, account: Fields) -> Self {
        self.shown
            .insert((kind.to_string(), id.to_string()), account);
        self
    }

    /// Whether the user was shown the account's copy of `clash` as it is.
    /// The copy shown has been through the window, so a value that comes
    /// back changed from there, a fraction or an integer past 2^53, makes
    /// it not the same, and the copy waits for approval.
    fn saw(&self, clash: &Clash) -> bool {
        self.shown
            .get(&(clash.kind.to_string(), clash.id.clone()))
            .is_some_and(|shown| *shown == clash.account)
    }

    fn of(&self, clash: &Clash) -> Keep {
        let keep = self
            .keep
            .get(&(clash.kind.to_string(), clash.id.clone()))
            .copied()
            .unwrap_or_default();
        match (keep, kinds::find(clash.kind).map(|kind| kind.shape)) {
            (Keep::Both, Some(Shape::Style | Shape::Harness)) => Keep::Account,
            (keep, _) => keep,
        }
    }
}

/// Where setting the records up stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// Records move both ways.
    Ready,
    /// The account's records differ from this machine's, and the user is
    /// to choose with [`Engine::choose`].
    Choose(Differences),
}

impl Engine {
    /// Sets the records up with the account when that has not been done:
    /// see the module's doc.
    pub fn start(&self, now: u64) -> Result<Started, Error> {
        let _setting_up = self.setting_up();
        if self.folder().peek()?.setup == Setup::Done {
            return Ok(Started::Ready);
        }
        let parts = self.parts_on()?;
        let mut skipped = Vec::new();
        let listing = self.list(&parts, &mut skipped)?;
        let differences = self.differ(&listing)?;
        if !differences.is_empty() && self.nothing_chosen(&differences) {
            let clashes = |kind: &Kind, id: &str| {
                let named = |clash: &Clash| clash.kind == kind.kind && clash.id == id;
                differences.names.iter().any(named).then_some(Keep::Account)
            };
            let aside = self.aside(
                &self.here()?,
                &self.ids()?,
                &parts,
                Choice::Account,
                &clashes,
            );
            let locked = self.folder().lock()?;
            locked.set_aside(now / 1000, Value::Object(aside))?;
        } else if !differences.is_empty() {
            let mut locked = self.folder().lock()?;
            locked.state.setup = Setup::Choosing;
            locked.save()?;
            return Ok(Started::Choose(differences));
        }
        self.take_listing(&listing, &|_, _| true, now)?;
        self.finish_setup(listing.feed, now)?;
        self.flush(now, true)?;
        Ok(Started::Ready)
    }

    /// Whether everything that differs is a setting as a new install wrote
    /// it, which nobody here chose.
    fn nothing_chosen(&self, differences: &Differences) -> bool {
        let in_settings = |kind: &str| {
            kinds::find(kind).is_some_and(|kind| {
                !matches!(kind.shape, Shape::Plugins | Shape::Style | Shape::Harness)
            })
        };
        let names = differences.names.iter().map(|clash| clash.kind);
        differences
            .kinds
            .iter()
            .copied()
            .chain(names)
            .all(in_settings)
            && self.local.untouched()
    }

    /// Lays the listed records `take` names over this machine, as they
    /// are.
    fn take_listing(
        &self,
        listing: &Listing,
        take: &dyn Fn(&Kind, &str) -> bool,
        now: u64,
    ) -> Result<(), Error> {
        for (kind, id) in &listing.order {
            if !take(kind, id) {
                continue;
            }
            let (record, body) = &listing.records[&(kind.kind, id.clone())];
            let at = At::Read(record.version);
            self.apply(kind, id, at, Incoming::Body(body), false, now)?;
        }
        Ok(())
    }

    /// Waits for and holds setting up the records, which the runner's
    /// start and the user's choice each do whole.
    fn setting_up(&self) -> std::sync::MutexGuard<'_, ()> {
        self.setting_up
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// What differs between the account's records and this machine's.
    pub fn differing(&self) -> Result<Differences, Error> {
        let parts = self.parts_on()?;
        let listing = self.list(&parts, &mut Vec::new())?;
        self.differ(&listing)
    }

    /// Takes the account's records or this machine's, as the user chose,
    /// and starts syncing them. Answers [`Error::NotChoosing`] when the
    /// records are not waiting for a choice.
    pub fn choose(&self, choice: Choice, names: &Names, now: u64) -> Result<(), Error> {
        let _setting_up = self.setting_up();
        if self.folder().peek()?.setup != Setup::Choosing {
            return Err(Error::NotChoosing);
        }
        let parts = self.parts_on()?;
        let listing = self.list(&parts, &mut Vec::new())?;
        let differences = self.differ(&listing)?;
        let ids = self.ids()?;
        let here = self.here()?;
        let keep: BTreeMap<(&'static str, String), Keep> = differences
            .names
            .iter()
            .map(|clash| ((clash.kind, clash.id.clone()), names.of(clash)))
            .collect();
        let kept = |kind: &Kind, id: &str| keep.get(&(kind.kind, id.to_string())).copied();
        let approvable: Vec<&Clash> = differences
            .names
            .iter()
            .filter(|clash| {
                kinds::find(clash.kind).is_some_and(|kind| {
                    kind.approval
                        && names.of(clash) != Keep::ThisMachine
                        && names.saw(clash)
                        && dialog::shows_whole(kind, &clash.here, &clash.account)
                })
            })
            .collect();
        // Approves the account's copy of `clash` as listed, which the
        // listing lays next.
        let approve = |state: &mut State, clash: &Clash| {
            let Some(kind) = kinds::find(clash.kind) else {
                return;
            };
            let (record, _) = &listing.records[&(clash.kind, clash.id.clone())];
            let digest =
                approval::gate_digest(kind, &clash.id, record.version, Some(&clash.account), None);
            let mirror = state.mirror_mut(clash.kind, &clash.id);
            mirror.approved = Some(digest);
            mirror.declined = None;
        };
        {
            let mut locked = self.folder().lock()?;
            if locked.state.setup != Setup::Choosing {
                return Err(Error::NotChoosing);
            }
            let aside = self.aside(&here, &ids, &parts, choice, &kept);
            if !aside.is_empty() {
                locked.set_aside(now / 1000, Value::Object(aside))?;
            }
            for clash in &approvable {
                if names.of(clash) == Keep::Account {
                    approve(&mut locked.state, clash);
                }
            }
            locked.save()?;
        }
        let both: Vec<&Clash> = differences
            .names
            .iter()
            .filter(|clash| names.of(clash) == Keep::Both)
            .collect();
        if !both.is_empty() {
            self.keep_both(&both, &listing, &ids, &names.machine)?;
        }
        let renamed: Vec<&&Clash> = approvable
            .iter()
            .filter(|clash| names.of(clash) == Keep::Both)
            .collect();
        if !renamed.is_empty() {
            let here = self.here()?;
            let mut locked = self.folder().lock()?;
            if locked.state.setup != Setup::Choosing {
                return Err(Error::NotChoosing);
            }
            for clash in renamed {
                let Some(kind) = kinds::find(clash.kind) else {
                    continue;
                };
                let still_here = items::items(kind, &here, &ids)
                    .is_some_and(|items| items.contains_key(&clash.id));
                if !still_here {
                    approve(&mut locked.state, clash);
                }
            }
            locked.save()?;
        }
        let take = |kind: &Kind, id: &str| {
            if kind.named() {
                kept(kind, id) != Some(Keep::ThisMachine)
            } else {
                kind.shape == Shape::Hints || choice == Choice::Account
            }
        };
        self.take_listing(&listing, &take, now)?;
        let fresh = |kind: &Kind, id: &str| {
            if kind.named() {
                kept(kind, id) == Some(Keep::ThisMachine)
            } else {
                kind.shape != Shape::Hints && choice == Choice::ThisMachine
            }
        };
        {
            let device = self.this_device()?;
            let here = self.here()?;
            let mut locked = self.folder().lock()?;
            if locked.state.setup != Setup::Choosing {
                return Err(Error::NotChoosing);
            }
            for (kind, id) in &listing.order {
                if fresh(kind, id) {
                    let (record, body) = &listing.records[&(kind.kind, id.clone())];
                    let mirror = locked.state.mirror_mut(kind.kind, id);
                    mirror.body = body.clone();
                    mirror.version = record.version;
                }
            }
            engine::stamp(&mut locked.state, &here, &ids, device, now, &fresh);
            locked.save()?;
        }
        self.finish_setup(listing.feed, now)?;
        self.flush(now, true)?;
        Ok(())
    }

    /// What this machine holds that the choice takes the account's in
    /// place of, by kind: the single records' fields with
    /// [`Choice::Account`], and each clash kept as the account's, by name.
    fn aside(
        &self,
        here: &Here,
        ids: &Ids,
        parts: &[Part],
        choice: Choice,
        kept: &dyn Fn(&Kind, &str) -> Option<Keep>,
    ) -> Map<String, Value> {
        let mut aside = Map::new();
        for kind in KINDS.iter().filter(|kind| parts.contains(&kind.part)) {
            let Some(items) = items::items(kind, here, ids) else {
                continue;
            };
            if !kind.named() {
                if choice == Choice::Account && kind.shape != Shape::Hints {
                    if let Some(item) = items.get(MAIN) {
                        aside.insert(kind.kind.to_string(), Value::Object(item.clone()));
                    }
                }
                continue;
            }
            let mut named = Map::new();
            for (id, item) in &items {
                if kept(kind, id) == Some(Keep::Account) {
                    let name = items::name_of(kind, item).unwrap_or_else(|| id.clone());
                    named.insert(name, Value::Object(item.clone()));
                }
            }
            if !named.is_empty() {
                aside.insert(kind.kind.to_string(), Value::Object(named));
            }
        }
        aside
    }

    /// Gives this machine's copy of each clash kept both ways the
    /// machine's name, in its place, so the account's can take the name,
    /// with what names it here naming it by its new name: see
    /// [`references`].
    fn keep_both(
        &self,
        both: &[&Clash],
        listing: &Listing,
        ids: &Ids,
        machine: &str,
    ) -> Result<(), Error> {
        let style = self.local.style().ok();
        let plugins = self.local.plugins();
        let harnesses = self.local.harnesses();
        self.local
            .update(&mut |current, stored| {
                let mut here = Here {
                    registry: (*self.local.registry()).clone(),
                    settings: current.clone(),
                    stored,
                    style: style.clone(),
                    plugins: plugins.clone(),
                    harnesses: harnesses.clone(),
                };
                let mut change = Map::new();
                for clash in both {
                    let Some(kind) = kinds::find(clash.kind) else {
                        continue;
                    };
                    let Some(items) = items::items(kind, &here, ids) else {
                        continue;
                    };
                    let Some(item) = items.get(&clash.id) else {
                        continue;
                    };
                    let mut taken: BTreeSet<String> = items.keys().cloned().collect();
                    taken.extend(
                        listing
                            .records
                            .keys()
                            .filter(|(listed, _)| *listed == kind.kind)
                            .map(|(_, id)| id.clone()),
                    );
                    let Some(Lay::Settings(laid)) =
                        renamed_lay(kind, &here, ids, &clash.id, item, machine, &taken)
                    else {
                        continue;
                    };
                    let next = crate::settings::apply(&here.registry, &here.settings, &laid)?;
                    if let Value::Object(laid) = laid {
                        change.extend(laid);
                    }
                    here.settings = next;
                }
                Ok(Value::Object(change))
            })
            .map_err(Error::Settings)?;
        Ok(())
    }

    /// Turns a part's switch on or off. Turning it on lists its kinds again
    /// and merges them in by time.
    pub fn switch(&self, part: Part, on: bool, now: u64) -> Result<Pulled, Error> {
        let mut pulled = Pulled::default();
        let done = {
            let mut locked = self.folder().lock()?;
            let state = &mut locked.state;
            let was = switched_on(state, part);
            match part {
                Part::Look => state.switches.look = on,
                Part::AgentsAndPreferences => state.switches.agents_and_preferences = on,
                Part::Moves | Part::Hints => return Ok(pulled),
            }
            locked.save()?;
            if was == on || !on {
                return Ok(pulled);
            }
            locked.state.setup == Setup::Done
        };
        if done {
            self.relist(&[part], false, now, &mut pulled)?;
            self.note_local(now)?;
        }
        Ok(pulled)
    }

    /// Whether a part's switch is on.
    pub fn switched_on(&self, part: Part) -> Result<bool, Error> {
        Ok(switched_on(&*self.folder().peek()?, part))
    }

    fn parts_on(&self) -> Result<Vec<Part>, Error> {
        Ok(parts_on(&*self.folder().peek()?))
    }

    fn differ(&self, listing: &Listing) -> Result<Differences, Error> {
        let here = self.here()?;
        let ids = self.ids()?;
        let values = kinds::values(&here.settings);
        let mut differences = Differences::default();
        for (kind, id) in &listing.order {
            if kind.shape == Shape::Hints {
                // Joined, whatever the two sides hold.
                continue;
            }
            let (_, body) = &listing.records[&(kind.kind, id.clone())];
            let Some(items) = items::items(kind, &here, &ids) else {
                continue;
            };
            if let Shape::Fields(fields) = kind.shape {
                let differs = fields.iter().any(|field| {
                    body.fields.get(*field).is_some_and(|entry| {
                        let theirs = if entry.value.is_null() {
                            kinds::removed_value(field)
                        } else {
                            entry.value.clone()
                        };
                        values.get(*field) != Some(&theirs)
                    })
                });
                if differs {
                    differences.kinds.push(kind.kind);
                }
                continue;
            }
            if !kind.named() {
                let ours = items.get(MAIN).cloned().unwrap_or_default();
                let differs = body.fields.iter().any(|(field, entry)| {
                    items::owns(kind, field)
                        && ours
                            .get(field)
                            .is_some_and(|value| *value != entry.value && !entry.value.is_null())
                });
                if differs {
                    differences.kinds.push(kind.kind);
                }
                continue;
            }
            let Some(ours) = items.get(id) else {
                continue;
            };
            let Some(theirs) = items::winning_here(kind, id, body, &ids, &here) else {
                continue;
            };
            if !items::same(kind, Some(&theirs), Some(ours)) {
                differences.names.push(Clash {
                    kind: kind.kind,
                    id: id.clone(),
                    name: items::name_of(kind, ours).unwrap_or_default(),
                    here: ours.clone(),
                    account: theirs,
                });
            }
        }
        Ok(differences)
    }

    /// Marks the records set up from a listing that began at `feed`, and
    /// stamps what this machine holds that the account does not.
    fn finish_setup(&self, feed: u64, now: u64) -> Result<(), Error> {
        {
            let mut locked = self.folder().lock()?;
            locked.state.setup = Setup::Done;
            locked.state.listed_to(feed);
            locked.save()?;
        }
        self.note_local(now)?;
        Ok(())
    }
}

/// How many copies of a name a machine's name is tried with a number.
const MOST_COPIES: usize = 9;

/// The most characters of the machine's name a renamed copy carries, so
/// that a long one still leaves room for the thing's own name within the
/// shortest name a renamed kind takes.
const LONGEST_MARK: usize = 24;

/// The change that gives this machine's `item`, the record `id` of
/// `kind`, the machine's name in its place: the first name the settings
/// take whose record id is not `taken`, shortened as it must be.
fn renamed_lay(
    kind: &Kind,
    here: &Here,
    ids: &Ids,
    id: &str,
    item: &Fields,
    machine: &str,
    taken: &BTreeSet<String>,
) -> Option<Lay> {
    let field = items::name_field(kind)?;
    let name = items::name_of(kind, item)?;
    let machine: String = machine.trim().chars().take(LONGEST_MARK).collect();
    let machine = machine.trim_end();
    for copy in 1..=MOST_COPIES {
        let mark = if copy == 1 {
            machine.to_string()
        } else {
            format!("{machine} {copy}")
        };
        let chars: Vec<char> = name.chars().collect();
        for keep in (1..=chars.len()).rev() {
            let base: String = chars[..keep].iter().collect();
            let new_name: String = match kind.shape {
                Shape::Theme => {
                    let slug = slug(&mark);
                    format!("{}-{slug}", base.trim_end_matches('-'))
                }
                _ => format!("{} ({mark})", base.trim_end()),
            };
            if taken.contains(&ids.id(kind, &new_name)) {
                break;
            }
            let mut renamed = item.clone();
            renamed.insert(field.to_string(), Value::String(new_name.clone()));
            if kind.shape == Shape::Theme {
                let label = item.get("label").and_then(Value::as_str).unwrap_or(&name);
                renamed.insert("label".into(), Value::String(format!("{label} ({mark})")));
            }
            let laid = items::lay_checked(kind, here, ids, id, Some(&renamed), false);
            let Ok(Some(Lay::Settings(Value::Object(mut change)))) = laid else {
                continue;
            };
            references(kind, &here.settings, &name, &new_name, &mut change);
            let change = Value::Object(change);
            if crate::settings::apply(&here.registry, &here.settings, &change).is_ok() {
                return Some(Lay::Settings(change));
            }
        }
    }
    None
}

/// Adds to `change`, which renames the thing of `kind` called `old` in
/// `settings` to `new`, what makes what names it name it `new`: for an
/// agent, the members and gates of the file's own teams; for a theme, the
/// palette and the background and cards kept under its name; for a
/// workflow, the default and the projects that choose it, in the
/// `workflows` the change holds.
fn references(
    kind: &Kind,
    settings: &Settings,
    old: &str,
    new: &str,
    change: &mut Map<String, Value>,
) {
    let same = |text: &str| text.trim().eq_ignore_ascii_case(old.trim());
    match kind.shape {
        Shape::Agent => {
            let Some(teams) = settings.teams.as_ref() else {
                return;
            };
            let mut touched = false;
            let mut teams = teams.clone();
            for team in &mut teams {
                if let Some(lead) = &mut team.lead {
                    if let Some(agent) = &mut lead.agent {
                        if same(agent) {
                            *agent = new.to_string();
                            touched = true;
                        }
                    }
                }
                if let Some(plan) = &mut team.plan {
                    if same(plan) {
                        *plan = new.to_string();
                        touched = true;
                    }
                }
                if let Some(build) = &mut team.build {
                    if same(build) {
                        *build = new.to_string();
                        touched = true;
                    }
                }
                for member in &mut team.members {
                    if same(&member.agent) {
                        member.agent = new.to_string();
                        touched = true;
                    }
                }
                for gate in &mut team.gates {
                    if same(&gate.who) {
                        gate.who = new.to_string();
                        touched = true;
                    }
                }
            }
            if touched {
                if let Ok(teams) = serde_json::to_value(&teams) {
                    change.insert("teams".into(), teams);
                }
            }
        }
        Shape::Theme => {
            if settings.palette == old {
                change.insert("palette".into(), Value::String(new.to_string()));
            }
            for (field, map) in [
                ("backgrounds", &settings.backgrounds),
                ("cards", &settings.cards),
            ] {
                if let Some(value) = map.get(old) {
                    let mut map = map.clone();
                    map.remove(old);
                    map.insert(new.to_string(), value.clone());
                    if let Ok(map) = serde_json::to_value(&map) {
                        change.insert(field.into(), map);
                    }
                }
            }
        }
        Shape::Workflow => {
            let Some(workflows) = change.get_mut("workflows").and_then(Value::as_object_mut) else {
                return;
            };
            let names_it = |value: &Value| value.as_str().is_some_and(same);
            if workflows.get("default").is_some_and(names_it) {
                workflows.insert("default".into(), Value::String(new.to_string()));
            }
            if let Some(overrides) = workflows
                .get_mut("overrides")
                .and_then(Value::as_object_mut)
            {
                for chosen in overrides.values_mut() {
                    if names_it(chosen) {
                        *chosen = Value::String(new.to_string());
                    }
                }
            }
        }
        _ => {}
    }
}

/// A machine's name as a theme's name may hold it: lowercase letters,
/// digits and single hyphens.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "copy".into()
    } else {
        out
    }
}
