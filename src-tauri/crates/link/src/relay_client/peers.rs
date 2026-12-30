//! Who a device is in the account and which of its devices may reach it:
//! the device list read against the ASPK it trusts, the removals it
//! took and kept, and the chain of rotation statements that carries
//! them over to a new ASPK.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::account_crypto::device::{verify_certificate, DeviceKeys};
use crate::account_crypto::hybrid::verify_hybrid;
use crate::account_crypto::removals::{statement_hash, RemovalLog};
use crate::account_crypto::wire::{
    CloseReason, DeviceCertificate, DeviceList, Id, Platform, RemovalHead, RemovalPage,
    RemovalStatement, RotationStatement, Sha256, SigningPublicKey,
};

use crate::account_store::Access;

use super::HostAccount;
use super::Unready;

/// Who this host is: its account, its device and the device's keys.
#[derive(Clone)]
pub struct Identity {
    pub account: Id,
    pub device: Id,
    pub keys: DeviceKeys,
    /// The ASPK this machine trusts, first, then those before it in the
    /// chain it verified.
    pub aspks: Vec<SigningPublicKey>,
}

/// The devices that may open this host: those the device list shows whose
/// certificate verifies against the ASPK this machine trusts, less every
/// device a removal it holds names and every device this machine removed.
#[derive(Debug, Clone, Default)]
pub struct Peers {
    pub(super) listed: Vec<super::Listed>,
    certificates: HashMap<Id, (DeviceCertificate, Platform)>,
    removals: RemovalLog,
    removed_here: BTreeSet<Id>,
}

impl Peers {
    /// The peers of `list`, read under `account` against `aspk`.
    pub fn new(
        account: &Id,
        aspk: &SigningPublicKey,
        list: &DeviceList,
        removals: RemovalLog,
        removed_here: impl IntoIterator<Item = Id>,
    ) -> Self {
        let certificates = list
            .devices
            .iter()
            .filter(|device| {
                verify_certificate(aspk, account, &device.id, &device.certificate).is_ok()
            })
            .map(|device| (device.id, (device.certificate.clone(), device.platform)))
            .collect();
        Peers {
            listed: vec![],
            certificates,
            removals,
            removed_here: removed_here.into_iter().collect(),
        }
    }

    /// The verified certificate of `device` when it may open this host, or
    /// why not: [`CloseReason::Removed`] for a device with a removal this
    /// machine holds, [`CloseReason::NotAllowed`] for any other.
    pub fn allowed(&self, device: &Id) -> Result<&DeviceCertificate, CloseReason> {
        self.verified(device).map(|(certificate, _)| certificate)
    }

    /// The platform in the host's list for a device allowed to connect.
    pub fn platform(&self, device: &Id) -> Option<Platform> {
        self.verified(device).ok().map(|(_, platform)| *platform)
    }

    fn verified(&self, device: &Id) -> Result<&(DeviceCertificate, Platform), CloseReason> {
        if self.removals.removes(device) || self.removed_here.contains(device) {
            return Err(CloseReason::Removed);
        }
        self.certificates.get(device).ok_or(CloseReason::NotAllowed)
    }

    /// The verified certificate of `device` when the head of the log it says
    /// it holds counts: for a device that may open this host, and for one
    /// only an unverified removal names, which a server could have forged to
    /// silence it.
    pub fn counted(&self, device: &Id) -> Option<&DeviceCertificate> {
        if self.removals.removes_verified(device) || self.removed_here.contains(device) {
            return None;
        }
        self.certificates
            .get(device)
            .map(|(certificate, _)| certificate)
    }

    /// Verified devices allowed now that were not allowed before.
    pub fn newly_allowed(&self, before: &Self) -> Vec<Id> {
        self.certificates
            .keys()
            .filter(|id| self.allowed(id).is_ok() && before.allowed(id).is_err())
            .copied()
            .collect()
    }

    /// The removal log these peers were read with.
    pub fn removals(&self) -> &RemovalLog {
        &self.removals
    }
}

/// Reads the account's removals past what `log` holds into it, a page at a
/// time through `page`, which answers those after a `seq`, up to the first
/// that is refused. It ends whatever the server answers: the log refuses
/// removals that do not verify past [`MOST_UNVERIFIED`], and the server
/// cannot make one that does.
///
/// [`MOST_UNVERIFIED`]: crate::account_crypto::removals::MOST_UNVERIFIED
pub fn read_log<E>(
    mut page: impl FnMut(u32) -> Result<RemovalPage, E>,
    account: &Id,
    aspks: &[SigningPublicKey],
    log: &mut RemovalLog,
) -> Result<(), E> {
    loop {
        let page = page(log.head().seq)?;
        let taken = log.take(account, aspks, &page.removals);
        if taken.refused.is_some() || page.next.is_none() || taken.added == 0 {
            return Ok(());
        }
    }
}

/// [`read_log`], with `own`, the last removal this machine signed that the
/// account took, held whatever the server gives: it is added where it
/// continues the log, with the certificate `list` gives `device`, this
/// machine. Says whether the log holds it. A log that does not is short of
/// it or went another way, so the server withholds it.
pub fn read_log_with_own<E>(
    page: impl FnMut(u32) -> Result<RemovalPage, E>,
    (account, device): (&Id, &Id),
    aspks: &[SigningPublicKey],
    log: &mut RemovalLog,
    list: &DeviceList,
    own: Option<RemovalStatement>,
) -> Result<bool, E> {
    let Some(mut own) = own else {
        read_log(page, account, aspks, log)?;
        return Ok(true);
    };
    own.by_certificate = list
        .devices
        .iter()
        .find(|listed| listed.id == *device)
        .map(|listed| listed.certificate.clone())
        .filter(|certificate| {
            aspks
                .iter()
                .any(|aspk| verify_certificate(aspk, account, device, certificate).is_ok())
        });
    let head = own.head(statement_hash(account, &own));
    let own = [own];
    if own[0].follows(&log.head()) {
        log.take(account, aspks, &own);
    }
    read_log(page, account, aspks, log)?;
    if own[0].follows(&log.head()) {
        log.take(account, aspks, &own);
    }
    Ok(log.holds(&head))
}

/// Time since boot, including time spent suspended.
#[cfg(unix)]
fn continuous_time() -> Option<Duration> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let clock = libc::CLOCK_BOOTTIME;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let clock = libc::CLOCK_MONOTONIC;
    let mut time = std::mem::MaybeUninit::uninit();
    // SAFETY: clock_gettime initializes the timespec on success.
    let time = unsafe {
        if libc::clock_gettime(clock, time.as_mut_ptr()) != 0 {
            return None;
        }
        time.assume_init()
    };
    Some(Duration::new(time.tv_sec as u64, time.tv_nsec as u32))
}

#[cfg(windows)]
fn continuous_time() -> Option<Duration> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
    }
    // SAFETY: GetTickCount64 takes no arguments and has no preconditions.
    Some(Duration::from_millis(unsafe { GetTickCount64() }))
}

/// Last complete device and removal read for one local identity.
/// Retry scheduling uses a separate clock.
#[derive(Default)]
pub struct Authority {
    local: Option<Arc<Access>>,
    verified: Arc<std::sync::Mutex<Verified>>,
}

type Verified = Option<(Id, Id, Duration)>;

impl Authority {
    pub(super) fn direct_access(
        &self,
        account: Arc<dyn HostAccount>,
        me: &Identity,
    ) -> Option<crate::relay::direct::driver::Access> {
        let local = self.local.clone()?;
        let verified = self.verified.clone();
        let identity = (me.account, me.device);
        Some(crate::relay::direct::driver::Access {
            local,
            epoch: Default::default(),
            remaining: Arc::new(move || {
                let (owner, device, at) = (*super::lock(&verified))?;
                if (owner, device) != identity {
                    return None;
                }
                let age = account.authority_now()?.checked_sub(at)?;
                Duration::from_secs(600)
                    .checked_sub(age)
                    .filter(|left| !left.is_zero())
            }),
        })
    }

    pub fn watch(
        &mut self,
        account: &dyn HostAccount,
        me: &Identity,
        wake: impl Fn() + Send + Sync + 'static,
    ) {
        if self.local.as_ref().is_some_and(|access| {
            access.matches(me.account, me.device) && access.removed().is_some()
        }) {
            return;
        }
        *super::lock(&self.verified) = None;
        let access = Arc::new(Access::new(me.account, me.device, Arc::new(wake)));
        account.watch_access(&access);
        self.local = Some(access);
    }

    pub fn apply_local(&self, peers: &mut Peers) -> Result<(), Unready> {
        if let Some(access) = &self.local {
            peers
                .removed_here
                .extend(access.removed().ok_or(Unready::SignedOut)?);
            peers
                .listed
                .retain(|d| !peers.removed_here.contains(&d.device));
        }
        Ok(())
    }

    /// Only the sealed close may go to a revoked device. The writer takes
    /// ownership of one frame per admission, including on a failed write.
    pub fn submit<T>(
        &self,
        to: Option<Id>,
        frame: Vec<u8>,
        write: impl FnOnce(Vec<u8>) -> T,
    ) -> Option<T> {
        use crate::account_crypto::wire::{FrameHeader, FrameKind};
        if FrameHeader::parse(&frame)
            .is_ok_and(|(header, _)| header.kind == FrameKind::Close && header.counter != 0)
        {
            return Some(write(frame));
        }
        self.local.as_ref()?.submit(to, || write(frame))
    }

    pub fn now() -> Option<Duration> {
        continuous_time()
    }

    pub fn last_verified(&self, me: &Identity) -> Option<Duration> {
        (*super::lock(&self.verified))
            .filter(|&(account, device, _)| (account, device) == (me.account, me.device))
            .map(|(_, _, at)| at)
    }

    pub fn read(
        &mut self,
        account: &dyn HostAccount,
        me: &Identity,
        log: RemovalLog,
        wanted: &mut HashMap<Id, RemovalHead>,
    ) -> Result<(Peers, bool), Unready> {
        // The machine may sleep between the request and its verification.
        let started = account.authority_now();
        let (mut peers, withheld, complete) = read_list(account, me, log, wanted)?;
        self.checked(me, &mut peers, withheld, complete, started)
            .map(|withheld| (peers, withheld))
    }

    pub(super) fn checked(
        &self,
        me: &Identity,
        peers: &mut Peers,
        withheld: bool,
        complete: bool,
        started: Option<Duration>,
    ) -> Result<bool, Unready> {
        self.apply_local(peers)?;
        let withheld = withheld || matches!(peers.allowed(&me.device), Err(CloseReason::Removed));
        if complete && !withheld {
            *super::lock(&self.verified) = started.map(|at| (me.account, me.device, at));
        }
        Ok(withheld)
    }
}

/// Reads the device list, and the removal log past what `log` holds, and
/// says whether a removal is withheld. `wanted` holds the heads other
/// devices said they hold, each by the device that said it; a head counts
/// as [`Peers::counted`] says and is dropped once the log holds it. A
/// removal is withheld while any head is left, or the log does not hold the
/// last removal this machine signed or the head in the device list.
pub fn read_peers(
    account: &dyn HostAccount,
    me: &Identity,
    log: RemovalLog,
    wanted: &mut HashMap<Id, RemovalHead>,
) -> Result<(Peers, bool), Unready> {
    read_list(account, me, log, wanted).map(|(peers, withheld, _)| (peers, withheld))
}

pub(super) fn read_list(
    account: &dyn HostAccount,
    me: &Identity,
    mut log: RemovalLog,
    wanted: &mut HashMap<Id, RemovalHead>,
) -> Result<(Peers, bool, bool), Unready> {
    let read = |log: &mut RemovalLog| {
        let list = account.devices()?;
        let (own, removed) = account.local_removals(me)?;
        let mut last = None;
        let holds_own = read_log_with_own(
            |after| {
                let page = account.removals(after)?;
                // A refused suffix leaves a usable prefix in the log.
                last = page
                    .next
                    .is_none()
                    .then_some(after as usize + page.removals.len());
                Ok::<_, Unready>(page)
            },
            (&me.account, &me.device),
            &me.aspks,
            log,
            &list,
            own,
        )?;
        Ok::<_, Unready>((list, removed, holds_own, last))
    };
    let mut result = read(&mut log)?;
    // A list and its log can disagree across two requests. Give them one
    // fresh read before ending every session. A failed retry cannot clear
    // the evidence of a missing removal.
    if !log.holds(&result.0.removals) {
        let mut retry = log.clone();
        match read(&mut retry) {
            Ok(fresh) => {
                result = fresh;
                log = retry;
            }
            Err(Unready::SignedOut) => return Err(Unready::SignedOut),
            Err(_) => {}
        }
    }
    let (list, removed, holds_own, last) = result;
    let aspk = me
        .aspks
        .first()
        .ok_or_else(|| Unready::Failed("no account signing key is trusted".into()))?;
    let mut peers = Peers::new(&me.account, aspk, &list, log, removed);
    let mut labels = account.labels(&list);
    peers.listed = list
        .devices
        .iter()
        .filter(|d| {
            d.id != me.device
                && peers.allowed(&d.id).is_ok()
                && crate::account_crypto::phone_pairing::platform_name(d.platform).is_none()
        })
        .map(|d| super::Listed {
            device: d.id,
            name: labels.remove(&d.id),
            platform: serde_json::json!(d.platform)
                .as_str()
                .unwrap_or("unknown")
                .to_owned(),
            chord_version: d.chord_version.clone(),
            last_seen: d.last_seen,
            current: false,
            collects: false,
        })
        .collect();
    wanted.retain(|from, head| peers.counted(from).is_some() && !peers.removals().holds(head));
    let withheld = !holds_own || !wanted.is_empty() || !peers.removals().holds(&list.removals);
    let complete = last == Some(peers.removals().hashes().len())
        && peers.removals().unverified().next().is_none()
        && peers.certificates.len() == list.devices.len()
        && peers.allowed(&me.device).is_ok();
    Ok((peers, withheld, complete))
}

/// The ASPKs the removals a host holds stand under once `device`, this
/// machine's device now, follows the account's keys, given `held`, the
/// device they were kept for and the ASPKs they were verified under, the
/// latest first, and `newer`, the ASPKs a chain of rotation statements
/// leads through from the latest of those, as
/// [`HostAccount::follow_keys`] says them. They are kept when the same
/// device followed such a chain, under every ASPK on it and every one
/// before. Otherwise, as after a new sign-in, `None`: they are read again
/// from the start.
pub fn carried(
    held: (&Id, &[SigningPublicKey]),
    device: &Id,
    newer: Option<&[SigningPublicKey]>,
) -> Option<Vec<SigningPublicKey>> {
    let (held_device, aspks) = held;
    if held_device != device || aspks.is_empty() {
        return None;
    }
    let mut carried = newer?.to_vec();
    carried.extend(aspks.iter().cloned());
    Some(carried)
}

/// The ASPKs a chain of `statements` leads through from `from` to `to`,
/// the latest first and `from` left out, or `None` when none does. Each
/// statement on it is for `account`, goes up one epoch from the one before
/// it, and is signed by the ASPK the one before it established, the first
/// by `from`.
pub fn chain_between(
    from: &SigningPublicKey,
    to: &SigningPublicKey,
    account: &Id,
    statements: &[RotationStatement],
) -> Option<Vec<SigningPublicKey>> {
    if from == to {
        return Some(Vec::new());
    }
    let starts = (0..statements.len()).filter(|&at| at == 0 || statements[at - 1].aspk == *from);
    'start: for start in starts {
        let mut signer = from;
        let mut epoch = statements[start].from_epoch;
        let mut passed = Vec::new();
        for statement in &statements[start..] {
            let follows = statement.account_id == *account
                && statement.from_epoch == epoch
                && epoch.checked_add(1) == Some(statement.to_epoch)
                && verify_hybrid(signer, &statement.signing_bytes(), &statement.signature).is_ok();
            if !follows {
                continue 'start;
            }
            signer = &statement.aspk;
            epoch = statement.to_epoch;
            passed.push(statement.aspk.clone());
            if statement.aspk == *to {
                passed.reverse();
                return Some(passed);
            }
        }
    }
    None
}

/// The removals a device holds, as [`load_removals`] reads them and
/// [`save_removals`] keeps them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRemovals {
    pub log: RemovalLog,
    /// The device they were kept for.
    pub device: Id,
    /// The ASPKs they were verified under, the latest first.
    pub aspks: Vec<SigningPublicKey>,
    /// The heads other devices said they hold that the log had not reached,
    /// each by the device that said it.
    pub wanted: HashMap<Id, RemovalHead>,
}

/// The removals kept at `path` for `account`; `None` for a log kept for
/// another account, or one whose form this build does not read. See
/// [`carried`] for whether they still hold.
pub fn load_removals(path: &Path, account: &Id) -> Option<KeptRemovals> {
    let value: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if value["account"] != json!(account) {
        return None;
    }
    let device: Id = serde_json::from_value(value["device"].clone()).ok()?;
    let mut aspks: Vec<SigningPublicKey> =
        vec![serde_json::from_value(value["aspk"].clone()).ok()?];
    if let Some(earlier) = value.get("earlier") {
        aspks.extend(serde_json::from_value::<Vec<SigningPublicKey>>(earlier.clone()).ok()?);
    }
    let hashes: Vec<Sha256> = serde_json::from_value(value["hashes"].clone()).ok()?;
    let removed: Vec<Id> = serde_json::from_value(value["removed"].clone()).ok()?;
    let unverified: Vec<Id> = match value.get("unverified") {
        Some(unverified) => serde_json::from_value(unverified.clone()).ok()?,
        None => Vec::new(),
    };
    let wanted = match value.get("wanted") {
        Some(wanted) => serde_json::from_value(wanted.clone()).ok()?,
        None => HashMap::new(),
    };
    Some(KeptRemovals {
        log: RemovalLog::from_parts(hashes, removed).with_unverified(unverified),
        device,
        aspks,
        wanted,
    })
}

/// Keeps `kept` for `account` at `path`, replacing what was there whole.
/// `removed` names every device removed, the unverified removals too, so
/// that a build that reads no `unverified` refuses them as well.
pub fn save_removals(path: &Path, account: &Id, kept: &KeptRemovals) -> std::io::Result<()> {
    let Some((aspk, earlier)) = kept.aspks.split_first() else {
        return Err(std::io::Error::other("no account signing key is trusted"));
    };
    let value = json!({
        "account": account,
        "device": kept.device,
        "aspk": aspk,
        "earlier": earlier,
        "hashes": kept.log.hashes(),
        "removed": kept.log.removed().collect::<Vec<_>>(),
        "unverified": kept.log.unverified().collect::<Vec<_>>(),
        "wanted": kept.wanted,
    });
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("json.partial");
    let mut file = std::fs::File::create(&partial)?;
    std::io::Write::write_all(&mut file, &serde_json::to_vec_pretty(&value)?)?;
    file.sync_all()?;
    std::fs::rename(partial, path)
}
