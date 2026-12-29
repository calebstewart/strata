//! What the external-app D-Bus services share: the overlay tiles (#367,
//! [`crate::tiles`]) and the palette commands (#523, [`crate::commands`]).
//!
//! **Who the caller is** ([`check_claim`], [`verify`]): an app names its app
//! id, and the claim is checked. A Flatpak must name its own id
//! (`.flatpak-info`, as the Background portal reads it); a host process must
//! own the claimed well-known name, or run in a systemd unit named for the
//! app (`app-<id>.service`, `app-<id>-….scope`), read as
//! xdg-desktop-portal reads it ([`portal_unit_id`]). A Snap is refused: it is
//! sandboxed, and nothing here checks which Snap it is, so it must not pass
//! as a host app. So is a caller strata cannot tell ([`Caller::unknown`]): one
//! whose process is gone could have been in a sandbox. The whole model is in
//! docs/permissions.md.
//!
//! **Untrusted dictionaries** ([`Val`], [`vals`], [`clip`] and the `want_*`
//! helpers): what an app sends is plain data, cut to its limits.
//!
//! **The permission store** ([`Grants`], [`Store`]): approvals, one table a
//! service.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::io::Read;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use zbus::message::Header;
use zbus::names::BusName;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

pub use strata_ipc::unit::{in_snap, portal_unit_id};

use crate::portal::background::{flatpak_all_devices, flatpak_info};
use crate::portal::permissions::dbus::PermissionStoreProxy;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub const GLYPH_MAX: usize = 32;
pub const ICON_MAX: usize = 64;
pub const PATH_MAX: usize = 1024;
pub const APP_ID_MAX: usize = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    Approved,
    Pending,
    Denied,
}

impl Approval {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Pending => "pending",
            Self::Denied => "denied",
        }
    }

    /// From an app's values in the store: `yes`, `no`, or none.
    pub fn from_values(values: Option<&[String]>) -> Self {
        match values.and_then(|v| v.first()).map(String::as_str) {
            Some("yes") => Self::Approved,
            Some("no") => Self::Denied,
            _ => Self::Pending,
        }
    }
}

/// A value from the app's dictionary, out of its D-Bus variant.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Str(String),
    Bool(bool),
    Num(f64),
    /// An array of dictionaries (`aa{sv}`): menu rows. An empty array of
    /// any type is an empty one of these.
    Dicts(Vec<BTreeMap<String, Val>>),
    /// A non-empty array of strings (`as`): a share target's types.
    Strs(Vec<String>),
    /// Any other type.
    Other,
}

/// Plain text: control characters and bidi overrides dropped, line breaks
/// and tabs as spaces, trimmed, and cut to `max` characters with "…".
pub fn clip(raw: &str, max: usize) -> String {
    let cleaned: String = raw
        .chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' => None,
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.chars().count() <= max {
        return cleaned.to_owned();
    }
    let mut out: String = cleaned.chars().take(max.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

/// `[a-z0-9-]`, 1 to `max`.
pub fn plain_id(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `[A-Za-z0-9_.-]`, 1 to 255, as Flatpak ids and bus names have.
pub fn valid_app_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= APP_ID_MAX
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// A theme icon name: `[A-Za-z0-9_.-]`, 1 to [`ICON_MAX`].
pub fn valid_icon(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= ICON_MAX
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// SVG path data: the path commands, numbers, and separators only.
pub fn valid_path(s: &str) -> bool {
    s.len() <= PATH_MAX
        && s.bytes().all(|b| {
            b.is_ascii_digit()
                || b" \t\n,.-+eE".contains(&b)
                || b"MmLlHhVvCcSsQqTtAaZz".contains(&b)
        })
}

/// What the dictionary got wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid(pub String);

pub fn want_str<'a>(key: &str, v: &'a Val) -> Result<&'a str, Invalid> {
    match v {
        Val::Str(s) => Ok(s),
        _ => Err(Invalid(format!("{key} must be a string"))),
    }
}

pub fn want_bool(key: &str, v: &Val) -> Result<bool, Invalid> {
    match v {
        Val::Bool(b) => Ok(*b),
        _ => Err(Invalid(format!("{key} must be a boolean"))),
    }
}

pub fn want_num(key: &str, v: &Val) -> Result<f64, Invalid> {
    match v {
        Val::Num(n) if n.is_finite() => Ok(*n),
        _ => Err(Invalid(format!("{key} must be a number"))),
    }
}

/// Whether `claim` is the caller's app id (see the module docs): `flatpak`
/// is the Flatpak the caller runs in, `owns_claim` whether it owns the
/// well-known name `claim`, `unit` the app id of its systemd unit.
pub fn verify(
    claim: &str,
    flatpak: Option<&str>,
    owns_claim: bool,
    unit: Option<&str>,
) -> Result<(), String> {
    if !valid_app_id(claim) {
        return Err("the app id must be 1 to 255 of A-Z, a-z, 0-9, _, . and -".into());
    }
    if let Some(f) = flatpak {
        return if f == claim {
            Ok(())
        } else {
            Err(format!("a Flatpak registers as its own app id, {f}"))
        };
    }
    if owns_claim || unit == Some(claim) {
        Ok(())
    } else {
        Err(format!(
            "{claim} is not the caller's: own the bus name {claim}, or run in its app unit"
        ))
    }
}

/// Whether the service has its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatus {
    Starting,
    Owned,
    Taken,
    Unavailable,
}

impl ServerStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Owned => "owned",
            Self::Taken => "taken",
            Self::Unavailable => "unavailable",
        }
    }
}

/// The permission store's table of a service, as it uses it.
pub trait Grants: Send + Sync {
    /// The app's values for `key`, `None` when it has none.
    fn lookup<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<Option<Vec<String>>>>;
    /// Stores `yes` or `no` for the app, and the tile's label.
    fn answer<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
        allow: bool,
        label: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>>;
}

/// What strata-core knows of a caller from its pid: the Flatpak it runs
/// in, whether it is a Snap, and the app id of its systemd unit. The default
/// is a host process in no unit; a failed lookup is [`Caller::unknown`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Caller {
    pub flatpak: Option<String>,
    /// As xdg-desktop-portal reads it ([`portal_unit_id`]).
    pub unit: Option<String>,
    /// It runs in a Snap ([`in_snap`]).
    pub snap: bool,
    /// A Flatpak with every device (`--device=all`).
    pub all_devices: bool,
    /// strata could not tell what it is, so it may be sandboxed: never to be
    /// taken for a host app.
    pub unknown: bool,
}

impl Caller {
    /// A caller strata could not tell: the bus gave no pid, or its process
    /// is gone or cannot be looked at.
    pub fn unknown() -> Self {
        Self {
            unknown: true,
            ..Self::default()
        }
    }

    /// Whether xdg-desktop-portal looks this caller up as `app`, and so
    /// reads an answer stored for it: a Flatpak (whose claim was checked), or
    /// a host process in a unit the portal reads as `app`, which has a
    /// desktop entry (`has_entry`). Owning the bus name says nothing to the
    /// portal. `learned` is the id the portal gave a host app's connection in
    /// a call it passed on ([`crate::portal::callers`]), empty when it found
    /// none: that comes before the unit, which an id the app registered
    /// itself replaces.
    pub fn portal_knows(
        &self,
        app: &str,
        learned: Option<&str>,
        has_entry: impl Fn(&str) -> bool,
    ) -> bool {
        !self.unknown
            && !app.is_empty()
            && match &self.flatpak {
                Some(f) => f == app,
                None if self.snap => false,
                None => match learned {
                    Some(id) => id == app,
                    None => self.unit.as_deref() == Some(app) && has_entry(app),
                },
            }
    }
}

pub type CallerOf = Arc<dyn Fn(u32) -> Caller + Send + Sync>;

/// An app's name for the Access card and Permissions mode, from its id.
pub type AppName = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// The daemon's [`CallerOf`]: `.flatpak-info`, then `/proc/<pid>/cgroup`.
pub fn proc_caller_of() -> CallerOf {
    Arc::new(|pid| read_caller(Path::new("/proc"), pid))
}

/// What `/proc` says a process is, for the claim checks and for
/// `permissions.whoami`, so the two cannot disagree.
pub(crate) struct Process {
    /// Its `.flatpak-info`: None outside a Flatpak.
    pub info: Option<String>,
    /// The app `info` names.
    pub flatpak: Option<String>,
    /// Its `/proc/<pid>/cgroup`.
    pub cgroup: String,
}

/// Why a process cannot be told.
#[derive(Debug)]
pub(crate) enum Untold {
    /// Its root or cgroup cannot be read: `NotFound` when it is gone.
    Io(std::io::Error),
    /// In a Flatpak sandbox, with no app id to its name.
    NoAppId,
}

/// The process `pid`, read from `proc` (`/proc`). Blocking.
pub(crate) fn read_process(proc: &Path, pid: u32) -> Result<Process, Untold> {
    let dir = proc.join(pid.to_string());
    let info = flatpak_info_in(&dir.join("root")).map_err(Untold::Io)?;
    let cgroup = std::fs::read_to_string(dir.join("cgroup")).map_err(Untold::Io)?;
    let flatpak = info.as_deref().and_then(|t| flatpak_info(t).0);
    if info.is_some() && flatpak.is_none() {
        return Err(Untold::NoAppId);
    }
    Ok(Process {
        info,
        flatpak,
        cgroup,
    })
}

/// The caller `pid`, read from `proc` (`/proc`). Whatever cannot be read
/// makes it [`Caller::unknown`], never a host app.
pub(crate) fn read_caller(proc: &Path, pid: u32) -> Caller {
    let process = match read_process(proc, pid) {
        Ok(p) => p,
        Err(why) => {
            tracing::debug!("cannot tell what process {pid} is: {why:?}");
            return Caller::unknown();
        }
    };
    Caller {
        // The portal looks for a Flatpak first.
        snap: process.flatpak.is_none() && in_snap(&process.cgroup),
        unit: portal_unit_id(&process.cgroup),
        all_devices: process.info.as_deref().is_some_and(flatpak_all_devices),
        flatpak: process.flatpak,
        unknown: false,
    }
}

/// The text of `.flatpak-info` in a process's `root` (`/proc/<pid>/root`),
/// `None` when it has none: not a Flatpak. As xdg-desktop-portal reads it
/// (`open_flatpak_info` in `src/xdp-app-info-flatpak.c`), the root is opened
/// first. A process that has exited and is not yet reaped keeps its
/// `/proc/<pid>` and its cgroup but has no root, and by the whole path that
/// is the same "no such file" as a host process's.
fn flatpak_info_in(root: &Path) -> std::io::Result<Option<String>> {
    use rustix::fs::{open, openat, statfs, Mode, OFlags};
    use rustix::io::Errno;
    /// `FUSE_SUPER_MAGIC` of linux/magic.h.
    const FUSE: u32 = 0x6573_5546;

    let dir = match open(
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(d) => d,
        // A FUSE root (a toolbox container's) lets only its owner in, and is
        // never a Flatpak's.
        Err(Errno::ACCESS) if statfs(root).is_ok_and(|s| u32::try_from(s.f_type) == Ok(FUSE)) => {
            return Ok(None);
        }
        Err(err) => return Err(err.into()),
    };
    match openat(
        &dir,
        ".flatpak-info",
        OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(file) => {
            let mut text = String::new();
            std::fs::File::from(file).read_to_string(&mut text)?;
            Ok(Some(text))
        }
        Err(Errno::NOENT) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// A variant from the app, as [`Val`]. Arrays of dictionaries are rows (a
/// view's items, a tile's menu rows) and, one level down, rows inside a row
/// (an item's actions); nested deeper than that is [`Val::Other`].
pub fn val(v: &Value<'_>, depth: u8) -> Val {
    match v {
        Value::Value(inner) => val(inner, depth),
        Value::Str(s) => Val::Str(s.to_string()),
        Value::Bool(b) => Val::Bool(*b),
        Value::F64(n) => Val::Num(*n),
        Value::I32(n) => Val::Num(f64::from(*n)),
        Value::U32(n) => Val::Num(f64::from(*n)),
        Value::I16(n) => Val::Num(f64::from(*n)),
        Value::U16(n) => Val::Num(f64::from(*n)),
        Value::U8(n) => Val::Num(f64::from(*n)),
        #[allow(clippy::cast_precision_loss)]
        Value::I64(n) => Val::Num(*n as f64),
        #[allow(clippy::cast_precision_loss)]
        Value::U64(n) => Val::Num(*n as f64),
        Value::Array(a) if matches!(a.first(), Some(Value::Str(_))) => {
            let mut out = Vec::new();
            for e in a.iter() {
                match e {
                    Value::Str(s) => out.push(s.to_string()),
                    _ => return Val::Other,
                }
            }
            Val::Strs(out)
        }
        Value::Array(a) if depth < 2 => {
            let mut rows = Vec::new();
            for e in a.iter() {
                match dict(e, depth + 1) {
                    Some(d) => rows.push(d),
                    None => return Val::Other,
                }
            }
            Val::Dicts(rows)
        }
        _ => Val::Other,
    }
}

pub fn dict(v: &Value<'_>, depth: u8) -> Option<BTreeMap<String, Val>> {
    match v {
        Value::Value(inner) => dict(inner, depth),
        Value::Dict(d) => {
            let mut out = BTreeMap::new();
            for (k, v) in d.iter() {
                let Value::Str(k) = k else { return None };
                out.insert(k.to_string(), val(v, depth));
            }
            Some(out)
        }
        _ => None,
    }
}

pub fn vals(map: &HashMap<String, OwnedValue>) -> BTreeMap<String, Val> {
    map.iter().map(|(k, v)| (k.clone(), val(v, 0))).collect()
}

/// The serialised size of a message body, `usize::MAX` when it cannot be.
pub fn message_size<T: serde::Serialize + zbus::zvariant::Type>(v: &T) -> usize {
    let ctxt = zbus::zvariant::serialized::Context::new_dbus(zbus::zvariant::LE, 0);
    zbus::zvariant::to_bytes(ctxt, v).map_or(usize::MAX, |d| d.len())
}

pub fn sender(header: &Header<'_>) -> zbus::Result<String> {
    header
        .sender()
        .map(|s| s.to_string())
        .ok_or_else(|| zbus::Error::Failure("no sender".into()))
}

/// Why a claim was not accepted.
#[derive(Debug)]
pub enum ClaimError {
    Bus(zbus::Error),
    Unknown(String),
}

/// Checks that `sender` is the app `app_id` (see [`verify`]).
pub async fn check_claim(
    connection: &Connection,
    sender: &str,
    app_id: &str,
    caller_of: &CallerOf,
) -> Result<(), ClaimError> {
    claim_caller(connection, sender, app_id, caller_of)
        .await
        .map(|_| ())
}

/// As [`check_claim`], returning what was learnt of the caller: its pid (0
/// when the bus did not say), whether it is a Flatpak, its unit.
pub async fn claim_caller(
    connection: &Connection,
    sender: &str,
    app_id: &str,
    caller_of: &CallerOf,
) -> Result<(Caller, u32), ClaimError> {
    let dbus = zbus::fdo::DBusProxy::new(connection)
        .await
        .map_err(ClaimError::Bus)?;
    let sender_name =
        BusName::try_from(sender).map_err(|e| ClaimError::Bus(zbus::Error::Names(e)))?;
    let owns_claim = match BusName::try_from(app_id) {
        Ok(BusName::WellKnown(n)) => dbus
            .get_name_owner(BusName::WellKnown(n))
            .await
            .is_ok_and(|o| o.as_str() == sender),
        _ => false,
    };
    let (caller, pid) = caller_with(&dbus, sender_name, caller_of).await;
    may_claim(&caller)?;
    verify(
        app_id,
        caller.flatpak.as_deref(),
        owns_claim,
        caller.unit.as_deref(),
    )
    .map_err(ClaimError::Unknown)?;
    Ok((caller, pid))
}

/// Refuses a caller no claim can be checked for.
///
/// One strata cannot tell ([`Caller::unknown`]) may be sandboxed: an app can
/// open the connection, hand it to a child and exit, and owning a bus name
/// must not make it a host app then.
///
/// A Snap is sandboxed, so what passes for a host app (a bus
/// name, a unit) must not pass for it, and strata does not check its own id
/// (`snap.<name>`). A classic Snap is not confined, but it and all it starts
/// are in the same kind of unit, and the cgroup cannot tell them apart.
pub fn may_claim(caller: &Caller) -> Result<(), ClaimError> {
    if caller.unknown {
        return Err(ClaimError::Unknown(
            "strata cannot tell who is calling: the process that opened the bus connection is \
             gone or cannot be looked at (call from the process that connects, while it runs)"
                .into(),
        ));
    }
    if caller.snap {
        return Err(ClaimError::Unknown(
            "strata does not take Snaps: it cannot check which one is asking (a command run from \
             a Snap's terminal counts as the Snap: start it with systemd-run --user --scope)"
                .into(),
        ));
    }
    Ok(())
}

/// What is known of `sender` from its pid, and the pid (0 when the bus did
/// not say), whatever it claims.
pub async fn sender_caller(
    connection: &Connection,
    sender: &str,
    caller_of: &CallerOf,
) -> Result<(Caller, u32), ClaimError> {
    let dbus = zbus::fdo::DBusProxy::new(connection)
        .await
        .map_err(ClaimError::Bus)?;
    let sender_name =
        BusName::try_from(sender).map_err(|e| ClaimError::Bus(zbus::Error::Names(e)))?;
    Ok(caller_with(&dbus, sender_name, caller_of).await)
}

async fn caller_with(
    dbus: &zbus::fdo::DBusProxy<'_>,
    sender: BusName<'_>,
    caller_of: &CallerOf,
) -> (Caller, u32) {
    let pid = dbus
        .get_connection_unix_process_id(sender)
        .await
        .unwrap_or(0);
    (caller_at(pid, caller_of).await, pid)
}

/// The caller `pid` is, unknown for 0 (the bus did not say) and when the
/// lookup fails.
async fn caller_at(pid: u32, caller_of: &CallerOf) -> Caller {
    if pid == 0 {
        return Caller::unknown();
    }
    let caller_of = caller_of.clone();
    tokio::task::spawn_blocking(move || caller_of(pid))
        .await
        .unwrap_or_else(|_| Caller::unknown())
}

/// Whether `sender` has left the bus (an error means not).
pub async fn left(connection: &Connection, sender: &str) -> bool {
    let Ok(dbus) = zbus::fdo::DBusProxy::new(connection).await else {
        return false;
    };
    let Ok(name) = BusName::try_from(sender) else {
        return false;
    };
    !dbus.name_has_owner(name).await.unwrap_or(true)
}

/// A service's table in the permission store.
pub struct Store {
    proxy: PermissionStoreProxy<'static>,
    table: &'static str,
    /// Whether the id's data, shared by every app under it, is strata's to
    /// write (the label).
    own: bool,
}

impl Store {
    pub fn new(proxy: PermissionStoreProxy<'static>, table: &'static str) -> Self {
        Self {
            proxy,
            table,
            own: true,
        }
    }

    /// A table of xdg-desktop-portal's: only the app's answer is written.
    pub fn portal(proxy: PermissionStoreProxy<'static>, table: &'static str) -> Self {
        Self {
            proxy,
            table,
            own: false,
        }
    }
}

impl Grants for Store {
    fn lookup<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<Option<Vec<String>>>> {
        Box::pin(async move {
            match self.proxy.lookup(self.table, key).await {
                Ok((mut apps, _)) => Ok(apps.remove(app)),
                // No such table or id yet: no answer.
                Err(zbus::Error::MethodError(name, _, _))
                    if name.as_str() == "org.freedesktop.portal.Error.NotFound" =>
                {
                    Ok(None)
                }
                Err(err) => Err(err),
            }
        })
    }

    fn answer<'a>(
        &'a self,
        key: &'a str,
        app: &'a str,
        allow: bool,
        label: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>> {
        Box::pin(async move {
            let value = if allow { "yes" } else { "no" };
            self.proxy
                .set_permission(self.table, true, key, app, &[value])
                .await?;
            if !self.own {
                return Ok(());
            }
            let mut data = HashMap::new();
            data.insert("label", Value::from(label));
            self.proxy
                .set_value(self.table, true, key, &Value::from(data))
                .await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whom_the_portal_knows() {
        let host = |id: Option<&str>| Caller {
            unit: id.map(str::to_owned),
            ..Caller::default()
        };
        assert!(host(Some("a.b")).portal_knows("a.b", None, |id| id == "a.b"));
        assert!(!host(Some("a.b")).portal_knows("a.b", None, |_| false));
        assert!(!host(Some("c.d")).portal_knows("a.b", None, |_| true));
        assert!(!host(None).portal_knows("a.b", None, |_| true));
        // The empty id is every app the portal cannot tell.
        assert!(!host(Some("")).portal_knows("", None, |_| true));
        // What the portal said of the connection comes before the unit, and
        // it checked the desktop entry itself.
        assert!(host(None).portal_knows("a.b", Some("a.b"), |_| false));
        assert!(host(Some("c.d")).portal_knows("a.b", Some("a.b"), |_| true));
        assert!(!host(Some("a.b")).portal_knows("a.b", Some("c.d"), |_| true));
        assert!(!host(Some("a.b")).portal_knows("a.b", Some(""), |_| true));
        assert!(!host(None).portal_knows("", Some(""), |_| true));
        let flatpak = Caller {
            flatpak: Some("a.b".into()),
            ..Caller::default()
        };
        assert!(flatpak.portal_knows("a.b", None, |_| false));
        assert!(!flatpak.portal_knows("c.d", None, |_| true));
    }

    #[test]
    fn a_snap_is_told_by_its_cgroup_and_refused() {
        let snap = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/\
                    snap.firefox.firefox-1a2b.scope\n";
        assert!(in_snap(snap));
        assert!(!in_snap(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox-17.scope\n"
        ));
        let caller = Caller {
            snap: true,
            // Even in a unit it named itself.
            unit: Some("a.b".into()),
            ..Caller::default()
        };
        assert!(matches!(may_claim(&caller), Err(ClaimError::Unknown(_))));
        assert!(!caller.portal_knows("a.b", None, |_| true));
        assert!(!caller.portal_knows("a.b", Some("a.b"), |_| true));
        assert!(may_claim(&Caller::default()).is_ok());
    }

    const HOST_CGROUP: &str =
        "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-a.b-17.scope\n";

    /// A `/proc` with process 7: its root (with this `.flatpak-info`, if
    /// any) and its cgroup.
    fn proc_with(root: Option<Option<&str>>, cgroup: Option<&str>) -> tempfile::TempDir {
        let proc = tempfile::tempdir().unwrap();
        let dir = proc.path().join("7");
        std::fs::create_dir(&dir).unwrap();
        if let Some(info) = root {
            std::fs::create_dir(dir.join("root")).unwrap();
            if let Some(info) = info {
                std::fs::write(dir.join("root/.flatpak-info"), info).unwrap();
            }
        }
        if let Some(cgroup) = cgroup {
            std::fs::write(dir.join("cgroup"), cgroup).unwrap();
        }
        proc
    }

    #[test]
    fn a_caller_is_read_from_proc() {
        let host = proc_with(Some(None), Some(HOST_CGROUP));
        assert_eq!(
            read_caller(host.path(), 7),
            Caller {
                unit: Some("a.b".into()),
                ..Caller::default()
            }
        );
        // In no unit strata reads an id from: a host process all the same.
        let plain = proc_with(Some(None), Some("0::/\n"));
        assert_eq!(read_caller(plain.path(), 7), Caller::default());
        let flatpak = proc_with(
            Some(Some("[Application]\nname=c.d\n[Context]\ndevices=all;\n")),
            Some(HOST_CGROUP),
        );
        assert_eq!(
            read_caller(flatpak.path(), 7),
            Caller {
                flatpak: Some("c.d".into()),
                unit: Some("a.b".into()),
                all_devices: true,
                ..Caller::default()
            }
        );
        let snap = proc_with(Some(None), Some("0::/user.slice/snap.x.x-1.scope\n"));
        assert!(read_caller(snap.path(), 7).snap);
    }

    #[test]
    fn what_cannot_be_read_is_unknown_not_a_host_app() {
        let runtime = "[Runtime]\nname=org.gnome.Platform\n";
        for (what, proc) in [
            (
                "no root (exited, not reaped)",
                proc_with(None, Some(HOST_CGROUP)),
            ),
            ("no cgroup", proc_with(Some(None), None)),
            (
                "a Flatpak sandbox with no app id",
                proc_with(Some(Some(runtime)), Some(HOST_CGROUP)),
            ),
        ] {
            assert_eq!(read_caller(proc.path(), 7), Caller::unknown(), "{what}");
        }
        let host = proc_with(Some(None), Some(HOST_CGROUP));
        assert_eq!(read_caller(host.path(), 8), Caller::unknown(), "no process");
    }

    /// A process can close its root to strata (`PR_SET_DUMPABLE`).
    #[test]
    fn a_root_strata_may_not_open_is_unknown() {
        use std::os::unix::fs::PermissionsExt;
        if rustix::process::getuid().is_root() {
            eprintln!("root opens anything, skipping");
            return;
        }
        let proc = proc_with(Some(None), Some(HOST_CGROUP));
        let root = proc.path().join("7/root");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o000)).unwrap();
        let caller = read_caller(proc.path(), 7);
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(caller, Caller::unknown());
    }

    #[test]
    fn a_process_that_exited_is_unknown_before_and_after_it_is_reaped() {
        let caller_of = proc_caller_of();
        assert!(!caller_of(std::process::id()).unknown, "this process");
        let mut child = std::process::Command::new("true")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        // Exited, not waited for: a zombie, whose /proc/<pid> is there still.
        let stat = format!("/proc/{pid}/stat");
        for _ in 0..500 {
            if std::fs::read_to_string(&stat).unwrap().contains(") Z ") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(std::fs::read_to_string(&stat).unwrap().contains(") Z "));
        assert!(std::fs::read_to_string(format!("/proc/{pid}/cgroup")).is_ok());
        assert_eq!(caller_of(pid), Caller::unknown(), "a zombie");
        child.wait().unwrap();
        assert_eq!(caller_of(pid), Caller::unknown(), "reaped");
    }

    #[tokio::test]
    async fn a_lookup_that_fails_is_unknown() {
        let host: CallerOf = Arc::new(|_| Caller::default());
        assert_eq!(caller_at(7, &host).await, Caller::default());
        assert_eq!(caller_at(0, &host).await, Caller::unknown(), "no pid");
        let broken: CallerOf = Arc::new(|_| panic!("the lookup broke"));
        assert_eq!(caller_at(7, &broken).await, Caller::unknown(), "a panic");
    }

    #[test]
    fn an_unknown_caller_is_refused() {
        assert!(matches!(
            may_claim(&Caller::unknown()),
            Err(ClaimError::Unknown(_))
        ));
        // Whatever else was learnt of it.
        let caller = Caller {
            unit: Some("a.b".into()),
            ..Caller::unknown()
        };
        assert!(may_claim(&caller).is_err());
        assert!(!caller.portal_knows("a.b", None, |_| true));
        assert!(!caller.portal_knows("a.b", Some("a.b"), |_| true));
    }
}
