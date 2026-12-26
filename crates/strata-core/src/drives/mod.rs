//! Removable drives (#435): a notice when one is plugged in, and Mount,
//! Unlock, Open in terminal and Eject from the notice, the palette and the
//! shade. A notice and a hand-off, not a file manager: Open runs the
//! user's terminal at the mount point.
//!
//! **What is watched.** UDisks2 on the system bus ([`dbus`]): its objects
//! (`GetManagedObjects`), read again [`SETTLE`] after the last signal it
//! sends (objects added or removed, a mount point changing). A drive is
//! one udisks says is removable (`Removable`, `MediaRemovable`, or on USB
//! or SD) with at least one filesystem or LUKS container on it. An empty
//! card reader is not one until a card is in it.
//!
//! **Ask, never mount on plug-in.** A drive that appears gets one notice,
//! with Mount (Unlock for an encrypted one). Drives already there when
//! strata-core starts get none: they are in the part, so the palette and
//! the shade list them. Mount mounts every filesystem on the drive where
//! udisks mounts it (`/run/media/$USER/<label>`). udisks asks polkit, and
//! for the active session polkit allows it without a password. If it
//! asks, strata's agent answers (`polkit`).
//!
//! **Encrypted drives.** The LUKS passphrase is an argument of udisks'
//! `Unlock`, not something polkit asks, so the palette asks for it.
//! Unlock puts a request in the part (`requests`, shaped like the
//! `secrets` part's), the palette's masked prompt shows it, and
//! `drives.respond` carries the passphrase (read by hand, see [`rpc`]).
//! It is never in the part and never logged, and the [`Secret`] holding
//! it is wiped once udisks has answered. A wrong one comes back as a new
//! request with `retry`. **Known cost:** as for the other secrets, copies
//! made before strata-core's (the socket's line, QML's string) and the
//! D-Bus message's buffer are not wiped.
//!
//! **Eject** unmounts each filesystem, locks each unlocked container, then
//! powers the drive off (`PowerOff`) when udisks can, or ejects its media.
//! A filesystem in use refuses: the notice says so, with Eject to try
//! again. A drive that goes away while a filesystem on it is mounted gets
//! a warning that files being written may be lost.
//!
//! **Without udisks** (not installed, no system bus) strata-core says so
//! once in the log, and the part's `status` is `unavailable`.

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::config::TerminalConfig;
use crate::notifications::{
    Action, Incoming, Notifications, Outcome, Sink, Source, Timeout, Urgency,
};
use crate::polkit::helper::BoxFuture;
use crate::polkit::Secret;
use crate::spawn::Spawner;
use crate::state::StateHub;

/// The part's name.
pub const PART: &str = "drives";

/// The notices' app.
pub const APP: &str = "Drives";

/// The notices' icon, from the icon theme.
const ICON: &str = "drive-removable-media";

/// How long after udisks' last signal strata reads its objects again: a
/// drive plugged in adds several, one after the other.
pub const SETTLE: Duration = Duration::from_millis(250);

/// How often, and how far apart, strata looks for an unlocked
/// container's filesystem: two seconds in all.
pub const PROBE_TRIES: u32 = 20;
pub const PROBE_WAIT: Duration = Duration::from_millis(100);

/// How long "safe to remove" stays up.
const DONE_MS: u32 = 4000;

/// One filesystem or LUKS container on a drive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Volume {
    /// The block device's object path.
    pub block: String,
    /// "/dev/sda1".
    pub device: String,
    /// The filesystem's label ("T7"), or "".
    pub label: String,
    /// udisks' `IdType`: "vfat", "exfat", "ext4", "crypto_LUKS"…
    pub kind: String,
    pub size: u64,
    /// A LUKS container.
    pub encrypted: bool,
    /// An unlocked container's cleartext device (its object path).
    pub cleartext: Option<String>,
    /// The object to mount: the block itself, or an unlocked container's
    /// cleartext device. None while locked, or with no filesystem in it.
    pub filesystem: Option<String>,
    /// The cleartext device's `IdType`, for an unlocked container.
    pub inner_kind: String,
    /// Where it is mounted.
    pub mounts: Vec<String>,
}

impl Volume {
    pub fn locked(&self) -> bool {
        self.encrypted && self.cleartext.is_none()
    }

    /// The filesystem's type as the notice names it ("exFAT").
    pub fn kind_label(&self) -> String {
        let kind = if self.cleartext.is_some() && !self.inner_kind.is_empty() {
            &self.inner_kind
        } else {
            &self.kind
        };
        match kind.as_str() {
            "vfat" => "FAT".into(),
            "exfat" => "exFAT".into(),
            "ntfs" => "NTFS".into(),
            "btrfs" => "Btrfs".into(),
            "xfs" => "XFS".into(),
            "f2fs" => "F2FS".into(),
            "iso9660" => "ISO 9660".into(),
            "udf" => "UDF".into(),
            "crypto_LUKS" => "LUKS".into(),
            other => other.to_owned(),
        }
    }
}

/// A removable drive, as udisks knows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Drive {
    /// The drive's object path.
    pub id: String,
    pub vendor: String,
    pub model: String,
    pub size: u64,
    /// udisks can power it off (`CanPowerOff`).
    pub can_power_off: bool,
    /// Its media can be ejected (`Ejectable`: a card, a disc).
    pub ejectable: bool,
    pub volumes: Vec<Volume>,
}

impl Drive {
    /// "Samsung PSSD T7", without saying the vendor twice; a volume's
    /// label without either.
    pub fn label(&self) -> String {
        let vendor = self.vendor.trim();
        let model = self.model.trim();
        let name = if model.is_empty() {
            vendor.to_owned()
        } else if vendor.is_empty() || model.to_lowercase().contains(&vendor.to_lowercase()) {
            model.to_owned()
        } else {
            format!("{vendor} {model}")
        };
        if !name.is_empty() {
            return name;
        }
        self.volumes
            .iter()
            .map(|v| v.label.trim())
            .find(|l| !l.is_empty())
            .map_or_else(|| "Removable drive".to_owned(), str::to_owned)
    }

    pub fn mounts(&self) -> Vec<String> {
        self.volumes.iter().flat_map(|v| v.mounts.clone()).collect()
    }

    pub fn mounted(&self) -> bool {
        self.volumes.iter().any(|v| !v.mounts.is_empty())
    }

    pub fn encrypted(&self) -> bool {
        self.volumes.iter().any(|v| v.encrypted)
    }

    /// A container on it is locked.
    pub fn locked(&self) -> bool {
        self.volumes.iter().any(Volume::locked)
    }

    /// A filesystem on it is not mounted yet.
    pub fn mountable(&self) -> bool {
        self.volumes
            .iter()
            .any(|v| v.filesystem.is_some() && v.mounts.is_empty())
    }

    /// Eject has something to do.
    pub fn can_eject(&self) -> bool {
        self.mounted()
            || self.can_power_off
            || self.ejectable
            || self.volumes.iter().any(|v| v.cleartext.is_some())
    }

    /// What is on it, for the notice and the palette's hint: "exFAT · T7".
    fn contents(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for v in &self.volumes {
            let mut part = if v.locked() {
                "Encrypted".to_owned()
            } else {
                v.kind_label()
            };
            if !v.label.trim().is_empty() && !v.locked() {
                part.push_str(&format!(" \u{b7} \u{201c}{}\u{201d}", v.label.trim()));
            }
            if !part.is_empty() && !parts.contains(&part) {
                parts.push(part);
            }
        }
        parts.join(", ")
    }
}

/// A size as people say it: "1 TB", "64 GB", "3.2 GB" (powers of 1000, as
/// drives are sold).
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 9.95 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        let text = format!("{value:.1}");
        let text = text.strip_suffix(".0").unwrap_or(&text);
        format!("{text} {}", UNITS[unit])
    }
}

/// A failed udisks call: the D-Bus error's name and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdisksError {
    pub name: String,
    pub message: String,
}

impl UdisksError {
    pub fn new(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            message: message.into(),
        }
    }

    fn short(&self) -> &str {
        self.name
            .strip_prefix("org.freedesktop.UDisks2.Error.")
            .unwrap_or("")
    }

    /// The filesystem is in use.
    pub fn busy(&self) -> bool {
        self.short() == "DeviceBusy" || self.message.contains("target is busy")
    }

    /// `Unlock` refused the passphrase. cryptsetup says "No key available
    /// with this passphrase", or fails with EPERM.
    pub fn wrong_passphrase(&self) -> bool {
        let m = self.message.to_lowercase();
        m.contains("passphrase") || m.contains("no key") || m.contains("not permitted")
    }

    /// What a notice says about it.
    pub fn explain(&self) -> String {
        match self.short() {
            "NotAuthorizedDismissed" => "Authentication was cancelled".into(),
            "NotAuthorized" | "NotAuthorizedCanObtain" => "Not allowed".into(),
            "DeviceBusy" => "It is in use".into(),
            _ if !self.message.is_empty() => self.message.clone(),
            _ => "udisks did not say why".into(),
        }
    }
}

impl std::fmt::Display for UdisksError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.message)
    }
}

/// What the drives need of udisks.
pub trait Udisks: Send + Sync {
    /// The removable drives. Err when udisks cannot be asked at all.
    fn drives(&self) -> BoxFuture<'_, Result<Vec<Drive>, String>>;
    /// Mounts a filesystem; returns where.
    fn mount<'a>(&'a self, filesystem: &'a str) -> BoxFuture<'a, Result<String, UdisksError>>;
    fn unmount<'a>(&'a self, filesystem: &'a str) -> BoxFuture<'a, Result<(), UdisksError>>;
    /// Unlocks a LUKS container; returns its cleartext device.
    fn unlock<'a>(
        &'a self,
        block: &'a str,
        passphrase: &'a Secret,
    ) -> BoxFuture<'a, Result<String, UdisksError>>;
    fn lock<'a>(&'a self, block: &'a str) -> BoxFuture<'a, Result<(), UdisksError>>;
    fn power_off<'a>(&'a self, drive: &'a str) -> BoxFuture<'a, Result<(), UdisksError>>;
    fn eject<'a>(&'a self, drive: &'a str) -> BoxFuture<'a, Result<(), UdisksError>>;
}

/// The free space on a mounted filesystem, in bytes (a fake in tests).
pub type FreeSpace = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

fn statvfs_free(path: &Path) -> Option<u64> {
    let stat = rustix::fs::statvfs(path).ok()?;
    Some(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// How Open starts its terminal.
pub struct Launcher {
    pub terminal: TerminalConfig,
    pub spawner: Arc<dyn Spawner>,
}

/// The watch's state, the part's `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Starting,
    Ready,
    /// No system bus, or udisks does not answer.
    Unavailable,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Unavailable => "unavailable",
        }
    }
}

/// What a drive is busy with, the part's `busy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Busy {
    Mounting,
    Unlocking,
    Ejecting,
}

impl Busy {
    fn as_str(self) -> &'static str {
        match self {
            Self::Mounting => "mounting",
            Self::Unlocking => "unlocking",
            Self::Ejecting => "ejecting",
        }
    }
}

/// What a notice's buttons (and its click) do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Mount,
    Unlock,
    Open,
    Eject,
}

impl Act {
    pub fn key(self) -> &'static str {
        match self {
            Self::Mount => "mount",
            Self::Unlock => "unlock",
            Self::Open => "open",
            Self::Eject => "eject",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Mount => "Mount",
            Self::Unlock => "Unlock",
            Self::Open => "Open in terminal",
            Self::Eject => "Eject",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        [Self::Mount, Self::Unlock, Self::Open, Self::Eject]
            .into_iter()
            .find(|a| a.key() == key)
    }
}

/// An open notice: its drive, and what its click does.
struct Notice {
    drive: String,
    default: Option<Act>,
}

/// A passphrase the palette asks for.
#[derive(Debug, Clone)]
struct Request {
    /// "drive:<n>": its own kind of id, so it never meets a `secrets` one
    /// in the palette.
    id: String,
    drive: String,
    label: String,
    retry: bool,
}

struct Inner {
    status: Status,
    udisks: Option<Arc<dyn Udisks>>,
    drives: Vec<Drive>,
    /// The first look is done: drives seen from then on are new.
    primed: bool,
    /// Open notices by id.
    notices: HashMap<u32, Notice>,
    busy: HashMap<String, Busy>,
    requests: Vec<Request>,
    next_request: u64,
}

pub struct Drives {
    hub: Arc<StateHub>,
    router: Arc<Notifications>,
    launcher: Launcher,
    free: FreeSpace,
    inner: Mutex<Inner>,
    sink: Sink,
    outcomes: Mutex<Option<mpsc::UnboundedReceiver<(u32, Outcome)>>>,
    /// Held through a refresh's ask and apply.
    refreshing: tokio::sync::Mutex<()>,
}

impl Drives {
    pub fn new(hub: Arc<StateHub>, router: Arc<Notifications>, launcher: Launcher) -> Arc<Self> {
        Self::with_free(hub, router, launcher, Arc::new(statvfs_free))
    }

    pub fn with_free(
        hub: Arc<StateHub>,
        router: Arc<Notifications>,
        launcher: Launcher,
        free: FreeSpace,
    ) -> Arc<Self> {
        let (sink, outcomes) = mpsc::unbounded_channel();
        let drives = Arc::new(Self {
            hub,
            router,
            launcher,
            free,
            inner: Mutex::new(Inner {
                status: Status::Starting,
                udisks: None,
                drives: Vec::new(),
                primed: false,
                notices: HashMap::new(),
                busy: HashMap::new(),
                requests: Vec::new(),
                next_request: 1,
            }),
            sink,
            outcomes: Mutex::new(Some(outcomes)),
            refreshing: tokio::sync::Mutex::new(()),
        });
        drives.publish(&drives.lock());
        drives
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish(&self, inner: &Inner) {
        let drives: Vec<Value> = inner
            .drives
            .iter()
            .map(|d| {
                let mounts = d.mounts();
                let free = mounts.first().and_then(|m| (self.free)(Path::new(m)));
                json!({
                    "id": d.id,
                    "label": d.label(),
                    "size": d.size,
                    "sizeText": size_text(d.size),
                    "contents": d.contents(),
                    "encrypted": d.encrypted(),
                    "locked": d.locked(),
                    "mountable": d.mountable(),
                    "mounted": d.mounted(),
                    "mounts": mounts,
                    "free": free,
                    "freeText": free.map(size_text),
                    "canEject": d.can_eject(),
                    "busy": inner.busy.get(&d.id).map_or("", |b| b.as_str()),
                })
            })
            .collect();
        let requests: Vec<Value> = inner
            .requests
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "kind": "drive",
                    "drive": r.drive,
                    "subject": r.label,
                    "fields": [{ "key": "passphrase", "label": "Passphrase", "secret": true }],
                    "message": if r.retry {
                        format!("Wrong passphrase for {}. Try again.", r.label)
                    } else {
                        format!("Passphrase for {}", r.label)
                    },
                    "retry": r.retry,
                })
            })
            .collect();
        self.hub.set(
            PART,
            json!({
                "status": inner.status.as_str(),
                "drives": drives,
                "requests": requests,
            }),
        );
    }

    /// udisks on the system bus, or None without one.
    pub fn attach(&self, udisks: Option<Arc<dyn Udisks>>) {
        let mut inner = self.lock();
        inner.status = if udisks.is_some() {
            Status::Starting
        } else {
            Status::Unavailable
        };
        inner.udisks = udisks;
        self.publish(&inner);
    }

    fn udisks(&self) -> Result<Arc<dyn Udisks>, String> {
        self.lock()
            .udisks
            .clone()
            .ok_or_else(|| "udisks is not available".to_owned())
    }

    /// Asks udisks for the drives, and says what changed. One at a time,
    /// so an older answer is never applied over a newer one.
    pub async fn refresh(&self) {
        let _one = self.refreshing.lock().await;
        let Ok(udisks) = self.udisks() else { return };
        match udisks.drives().await {
            Ok(drives) => {
                let was = std::mem::replace(&mut self.lock().status, Status::Ready);
                if was == Status::Unavailable {
                    tracing::info!("drives: udisks answers again");
                }
                self.apply(drives);
            }
            Err(err) => {
                let mut inner = self.lock();
                let was = std::mem::replace(&mut inner.status, Status::Unavailable);
                if was == Status::Unavailable {
                    tracing::debug!("drives: still cannot ask udisks: {err}");
                } else {
                    tracing::info!(
                        "drives: cannot ask udisks ({err}); no drive notices until it answers"
                    );
                }
                self.publish(&inner);
            }
        }
    }

    /// The drives as they are now: a notice for each one plugged in since
    /// the last look, a warning for each pulled while mounted.
    pub fn apply(&self, drives: Vec<Drive>) {
        let mut inner = self.lock();
        let old = std::mem::replace(&mut inner.drives, drives);
        if !std::mem::replace(&mut inner.primed, true) {
            self.publish(&inner);
            return;
        }
        let added: Vec<Drive> = inner
            .drives
            .iter()
            .filter(|d| !old.iter().any(|o| o.id == d.id))
            .cloned()
            .collect();
        let removed: Vec<Drive> = old
            .into_iter()
            .filter(|o| !inner.drives.iter().any(|d| d.id == o.id))
            .collect();
        // Gone while strata ejects it: powered off, not pulled. The list
        // still has the mounts from before the unmount.
        let ejected: Vec<bool> = removed
            .iter()
            .map(|d| inner.busy.get(&d.id) == Some(&Busy::Ejecting))
            .collect();
        for drive in &removed {
            inner.busy.remove(&drive.id);
            inner.requests.retain(|r| r.drive != drive.id);
        }
        self.publish(&inner);
        drop(inner);
        for (drive, ejected) in removed.into_iter().zip(ejected) {
            if drive.mounted() && !ejected {
                tracing::info!("drives: {} removed while mounted", drive.id);
                self.send(&drive.id, pulled(&drive), None, &[]);
            } else {
                self.withdraw(&drive.id);
            }
        }
        for drive in added {
            tracing::info!("drives: {} plugged in", drive.id);
            if drive.mounted() {
                // Mounted by something else as it came.
                self.send(
                    &drive.id,
                    mounted(&drive),
                    Some(Act::Open),
                    &[Act::Open, Act::Eject],
                );
            } else if drive.locked() && !drive.mountable() {
                self.send(
                    &drive.id,
                    plugged(&drive),
                    Some(Act::Unlock),
                    &[Act::Unlock],
                );
            } else {
                self.send(&drive.id, plugged(&drive), Some(Act::Mount), &[Act::Mount]);
            }
        }
    }

    /// Sends `n` for `drive`, in place of its open notice.
    fn send(&self, drive: &str, mut n: Incoming, default: Option<Act>, acts: &[Act]) {
        let action = |key: &str, act: Act| Action {
            key: key.into(),
            label: act.label().into(),
        };
        n.actions = default.map(|a| action("default", a)).into_iter().collect();
        n.actions.extend(acts.iter().map(|a| action(a.key(), *a)));
        let mut inner = self.lock();
        n.replaces = inner
            .notices
            .iter()
            .find(|(_, notice)| notice.drive == drive)
            .map(|(id, _)| *id);
        match self.router.notify(n, Some(self.sink.clone())) {
            Ok(id) => {
                inner.notices.retain(|_, notice| notice.drive != drive);
                inner.notices.insert(
                    id,
                    Notice {
                        drive: drive.to_owned(),
                        default,
                    },
                );
            }
            Err(err) => tracing::warn!("drives: cannot send a notice: {}", err.message),
        }
    }

    /// Takes back `drive`'s open notice: it no longer applies.
    fn withdraw(&self, drive: &str) {
        let ids: Vec<u32> = {
            let mut inner = self.lock();
            let ids = inner
                .notices
                .iter()
                .filter(|(_, n)| n.drive == drive)
                .map(|(id, _)| *id)
                .collect();
            inner.notices.retain(|_, n| n.drive != drive);
            ids
        };
        for id in ids {
            self.router.withdraw(id);
        }
    }

    /// The drive, marked busy with `busy`.
    fn begin(&self, id: &str, busy: Busy) -> Result<(Arc<dyn Udisks>, Drive), String> {
        let mut inner = self.lock();
        let udisks = inner
            .udisks
            .clone()
            .ok_or_else(|| "udisks is not available".to_owned())?;
        let drive = inner
            .drives
            .iter()
            .find(|d| d.id == id)
            .cloned()
            .ok_or_else(|| "That drive is gone".to_owned())?;
        if let Some(b) = inner.busy.get(id) {
            return Err(format!("{} is busy {}", drive.label(), b.as_str()));
        }
        inner.busy.insert(id.to_owned(), busy);
        self.publish(&inner);
        Ok((udisks, drive))
    }

    /// Looks again, then ends what [`begin`](Self::begin) started (in that
    /// order, so the look knows what the drive was busy with).
    async fn end(&self, id: &str) {
        self.refresh().await;
        let mut inner = self.lock();
        inner.busy.remove(id);
        self.publish(&inner);
    }

    fn current(&self, id: &str) -> Option<Drive> {
        self.lock().drives.iter().find(|d| d.id == id).cloned()
    }

    /// Mounts every filesystem on the drive (asks for the passphrase
    /// instead, for one that is only a locked container).
    pub async fn mount(&self, id: &str) -> Result<(), String> {
        if let Some(drive) = self.current(id) {
            if drive.locked() && !drive.mountable() {
                return self.ask_unlock(id);
            }
        }
        let (udisks, drive) = self.begin(id, Busy::Mounting)?;
        let result = mount_all(udisks.as_ref(), &drive).await;
        self.end(id).await;
        self.after_mount(id, &drive, result)
    }

    fn after_mount(
        &self,
        id: &str,
        drive: &Drive,
        result: Result<(), UdisksError>,
    ) -> Result<(), String> {
        let now = self.current(id).unwrap_or_else(|| drive.clone());
        match result {
            Ok(()) => {
                tracing::info!("drives: mounted {id}");
                self.send(id, mounted(&now), Some(Act::Open), &[Act::Open, Act::Eject]);
                Ok(())
            }
            Err(err) => {
                tracing::warn!("drives: cannot mount {id}: {err}");
                let why = err.explain();
                self.send(id, failed(&now, "mount", &why), None, &[]);
                Err(why)
            }
        }
    }

    /// Asks the palette for the drive's passphrase (one request per drive).
    pub fn ask_unlock(&self, id: &str) -> Result<(), String> {
        let mut inner = self.lock();
        let drive = inner
            .drives
            .iter()
            .find(|d| d.id == id)
            .cloned()
            .ok_or_else(|| "That drive is gone".to_owned())?;
        if !drive.locked() {
            return Err(format!("{} is not locked", drive.label()));
        }
        if inner.requests.iter().any(|r| r.drive == id) {
            return Ok(());
        }
        let n = inner.next_request;
        inner.next_request += 1;
        inner.requests.push(Request {
            id: format!("drive:{n}"),
            drive: id.to_owned(),
            label: drive.label(),
            retry: false,
        });
        self.publish(&inner);
        Ok(())
    }

    /// The palette shows the request: it only has to exist.
    pub fn shown(&self, request: &str) -> bool {
        self.lock().requests.iter().any(|r| r.id == request)
    }

    /// The user gave up on the passphrase.
    pub fn cancel(&self, request: &str) -> bool {
        let mut inner = self.lock();
        let before = inner.requests.len();
        inner.requests.retain(|r| r.id != request);
        let gone = inner.requests.len() != before;
        if gone {
            self.publish(&inner);
        }
        gone
    }

    /// The passphrase for `request`: unlocks each locked container on the
    /// drive, then mounts what is in them. Err only when the request is
    /// not there: what became of the unlock is in the part and a notice.
    pub fn take_request(&self, request: &str) -> Result<String, String> {
        let inner = self.lock();
        inner
            .requests
            .iter()
            .find(|r| r.id == request)
            .map(|r| r.drive.clone())
            .ok_or_else(|| format!("no drive request {request}"))
    }

    pub async fn respond(&self, request: &str, passphrase: Secret) -> Result<(), String> {
        let drive_id = self.take_request(request)?;
        let (udisks, drive) = self.begin(&drive_id, Busy::Unlocking)?;
        let mut unlocked = Vec::new();
        let mut failure = None;
        for v in drive.volumes.iter().filter(|v| v.locked()) {
            match udisks.unlock(&v.block, &passphrase).await {
                Ok(cleartext) => unlocked.push(cleartext),
                Err(err) => {
                    failure = Some(err);
                    break;
                }
            }
        }
        drop(passphrase);
        if let Some(err) = failure {
            if unlocked.is_empty() && err.wrong_passphrase() {
                tracing::info!("drives: wrong passphrase for {drive_id}");
                let mut inner = self.lock();
                let n = inner.next_request;
                inner.next_request += 1;
                if let Some(r) = inner.requests.iter_mut().find(|r| r.id == request) {
                    r.id = format!("drive:{n}");
                    r.retry = true;
                }
                inner.busy.remove(&drive_id);
                self.publish(&inner);
                return Ok(());
            }
            self.cancel(request);
            self.end(&drive_id).await;
            tracing::warn!("drives: cannot unlock {drive_id}: {err}");
            let now = self.current(&drive_id).unwrap_or(drive);
            self.send(&drive_id, failed(&now, "unlock", &err.explain()), None, &[]);
            return Ok(());
        }
        self.cancel(request);
        // What is in the containers once udisks has probed them, and
        // anything else not mounted yet.
        let now = self.probed(udisks.as_ref(), &drive, &unlocked).await;
        if !now.mountable() && !now.mounted() {
            // Unlocked, with nothing in it strata can mount (LVM, say).
            self.end(&drive_id).await;
            tracing::info!("drives: unlocked {drive_id}, nothing to mount");
            let now = self.current(&drive_id).unwrap_or(now);
            self.send(&drive_id, unlocked_only(&now), None, &[Act::Eject]);
            return Ok(());
        }
        let result = mount_all(udisks.as_ref(), &now).await;
        self.end(&drive_id).await;
        let _ = self.after_mount(&drive_id, &now, result);
        Ok(())
    }

    /// The drive once each of `cleartext` shows a filesystem, or once
    /// [`PROBE_TRIES`] looks have not shown one: udisks probes a cleartext
    /// device after `Unlock` answers, and one holding LVM never has one.
    async fn probed(&self, udisks: &dyn Udisks, drive: &Drive, cleartext: &[String]) -> Drive {
        let mut latest = drive.clone();
        for attempt in 0..PROBE_TRIES {
            if attempt > 0 {
                tokio::time::sleep(PROBE_WAIT).await;
            }
            let Ok(drives) = udisks.drives().await else {
                continue;
            };
            let Some(d) = drives.into_iter().find(|d| d.id == drive.id) else {
                continue;
            };
            let ready = cleartext.iter().all(|c| {
                d.volumes
                    .iter()
                    .any(|v| v.filesystem.as_deref() == Some(c.as_str()))
            });
            latest = d;
            if ready {
                break;
            }
        }
        latest
    }

    /// Unmounts and locks everything on the drive, then powers it off (or
    /// ejects its media).
    pub async fn eject(&self, id: &str) -> Result<(), String> {
        let (udisks, drive) = self.begin(id, Busy::Ejecting)?;
        let result = release_all(udisks.as_ref(), &drive).await;
        let mut powered_off = false;
        if result.is_ok() {
            let off = if drive.can_power_off {
                Some(udisks.power_off(&drive.id).await)
            } else if drive.ejectable {
                Some(udisks.eject(&drive.id).await)
            } else {
                None
            };
            match off {
                Some(Ok(())) => powered_off = true,
                // Unmounted is what makes it safe; the rest is a courtesy.
                Some(Err(err)) => tracing::info!("drives: cannot power off {id}: {err}"),
                None => {}
            }
        }
        self.end(id).await;
        match result {
            Ok(()) => {
                tracing::info!("drives: ejected {id}");
                let mut n = safe(&drive);
                n.timeout = Timeout::Ms(DONE_MS);
                if !powered_off && self.current(id).is_some() {
                    n.body = "It is unmounted.".into();
                }
                self.send(id, n, None, &[]);
                Ok(())
            }
            Err(err) if err.busy() => {
                tracing::info!("drives: {id} is busy: {err}");
                let now = self.current(id).unwrap_or(drive);
                self.send(id, in_use(&now), Some(Act::Eject), &[Act::Eject]);
                Err(format!("{} is in use", now.label()))
            }
            Err(err) => {
                tracing::warn!("drives: cannot eject {id}: {err}");
                let why = err.explain();
                let now = self.current(id).unwrap_or(drive);
                self.send(id, failed(&now, "eject", &why), None, &[]);
                Err(why)
            }
        }
    }

    /// Opens the terminal at the drive's (first) mount point.
    pub fn open(&self, id: &str) -> Result<(), String> {
        let drive = self
            .current(id)
            .ok_or_else(|| "That drive is gone".to_owned())?;
        let Some(mount) = drive.mounts().into_iter().next() else {
            return Err(format!("{} is not mounted", drive.label()));
        };
        let cwd = PathBuf::from(&mount);
        let argv = crate::project::terminal::command_argv(&self.launcher.terminal, &cwd, &[]);
        match self.launcher.spawner.spawn(&argv, &cwd) {
            Ok(pid) => {
                tracing::info!("drives: a terminal at {mount} (pid {pid})");
                Ok(())
            }
            Err(err) => {
                tracing::warn!("drives: cannot open a terminal at {mount}: {err}");
                Err(format!("Cannot open a terminal: {err}"))
            }
        }
    }

    /// Does `act` for `drive`. Failures are in a notice already.
    pub async fn act(&self, act: Act, drive: &str) {
        let result = match act {
            Act::Mount => self.mount(drive).await,
            Act::Unlock => self.ask_unlock(drive),
            Act::Open => self.open(drive),
            Act::Eject => self.eject(drive).await,
        };
        if let Err(err) = result {
            tracing::debug!("drives: {} {drive}: {err}", act.key());
        }
    }

    /// What the user did with a notice: what to do, for which drive.
    pub fn on_outcome(&self, id: u32, outcome: &Outcome) -> Option<(Act, String)> {
        let mut inner = self.lock();
        match outcome {
            Outcome::Action(key) => {
                let notice = inner.notices.remove(&id)?;
                let act = if key == "default" {
                    notice.default?
                } else {
                    Act::from_key(key)?
                };
                Some((act, notice.drive))
            }
            Outcome::Closed(_) => {
                inner.notices.remove(&id);
                None
            }
            Outcome::Replied(_) => None,
        }
    }

    /// Follows udisks and the notices for the daemon's lifetime. `changes`
    /// carries udisks' signals.
    pub async fn run(
        self: Arc<Self>,
        udisks: Option<Arc<dyn Udisks>>,
        mut changes: mpsc::Receiver<()>,
    ) {
        let Some(mut outcomes) = self
            .outcomes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return;
        };
        let ready = udisks.is_some();
        self.attach(udisks);
        if ready {
            self.refresh().await;
        }
        let mut settle: Option<Instant> = None;
        let mut changes_open = true;
        loop {
            tokio::select! {
                () = async { tokio::time::sleep_until(settle.unwrap_or_else(Instant::now)).await }, if settle.is_some() => {
                    settle = None;
                    self.refresh().await;
                }
                change = changes.recv(), if changes_open => {
                    if change.is_none() {
                        changes_open = false;
                        continue;
                    }
                    settle = Some(Instant::now() + SETTLE);
                }
                outcome = outcomes.recv() => {
                    let Some((id, outcome)) = outcome else { return };
                    if let Some((act, drive)) = self.on_outcome(id, &outcome) {
                        let me = self.clone();
                        tokio::spawn(async move { me.act(act, &drive).await });
                    }
                }
            }
        }
    }
}

/// Mounts each filesystem on `drive` not mounted yet.
async fn mount_all(udisks: &dyn Udisks, drive: &Drive) -> Result<(), UdisksError> {
    let mut any = drive.mounted();
    for v in &drive.volumes {
        if let (Some(fs), true) = (&v.filesystem, v.mounts.is_empty()) {
            udisks.mount(fs).await?;
            any = true;
        }
    }
    if any {
        Ok(())
    } else {
        Err(UdisksError::new(
            "",
            "There is no filesystem on it to mount",
        ))
    }
}

/// Unmounts each filesystem on `drive`, then locks each unlocked container.
async fn release_all(udisks: &dyn Udisks, drive: &Drive) -> Result<(), UdisksError> {
    for v in &drive.volumes {
        if let (Some(fs), false) = (&v.filesystem, v.mounts.is_empty()) {
            udisks.unmount(fs).await?;
        }
    }
    for v in drive.volumes.iter().filter(|v| v.cleartext.is_some()) {
        udisks.lock(&v.block).await?;
    }
    Ok(())
}

fn base(summary: String, body: String) -> Incoming {
    Incoming {
        app: APP.into(),
        summary,
        body,
        // Normal: it toasts (low would go straight to the history), and
        // waits in the history during focus mode.
        urgency: Urgency::Normal,
        source: Source::System,
        app_icon: Some(ICON.into()),
        ..Incoming::default()
    }
}

/// Plugged in: "Samsung PSSD T7 · 1 TB".
pub fn plugged(drive: &Drive) -> Incoming {
    let summary = if drive.size > 0 {
        format!("{} \u{b7} {}", drive.label(), size_text(drive.size))
    } else {
        drive.label()
    };
    base(summary, drive.contents())
}

/// Mounted: where.
pub fn mounted(drive: &Drive) -> Incoming {
    base(
        format!("{} mounted", drive.label()),
        drive.mounts().join("\n"),
    )
}

pub fn safe(drive: &Drive) -> Incoming {
    base(
        format!("{} is safe to remove", drive.label()),
        String::new(),
    )
}

pub fn in_use(drive: &Drive) -> Incoming {
    let mounts = drive.mounts();
    let place = if mounts.len() == 1 {
        mounts[0].clone()
    } else {
        "it".into()
    };
    base(
        format!("{} is in use", drive.label()),
        format!("Close what has files open on {place}, then eject again."),
    )
}

pub fn failed(drive: &Drive, verb: &str, why: &str) -> Incoming {
    base(format!("Couldn't {verb} {}", drive.label()), why.to_owned())
}

pub fn unlocked_only(drive: &Drive) -> Incoming {
    base(
        format!("{} unlocked", drive.label()),
        "There is no filesystem on it strata can mount.".into(),
    )
}

pub fn pulled(drive: &Drive) -> Incoming {
    base(
        format!("{} was removed without ejecting", drive.label()),
        "Files being written to it may be lost. Eject before unplugging next time.".into(),
    )
}
