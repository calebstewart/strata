//! What the external-app D-Bus services share: the overlay tiles (#367,
//! [`crate::tiles`]) and the palette commands (#523, [`crate::commands`]).
//!
//! **Who the caller is** ([`check_claim`], [`verify`]): an app names its app
//! id, and the claim is checked. A Flatpak must name its own id
//! (`.flatpak-info`, as the Background portal reads it); a host process must
//! own the claimed well-known name, or run in a systemd unit named for the
//! app (`app-<id>.service`, `app-…-<id>-….scope`), read as
//! xdg-desktop-portal reads it ([`portal_unit_id`]). A Snap is refused: it is
//! sandboxed, and nothing here checks which Snap it is, so it must not pass
//! as a host app. The whole model is in docs/permissions.md.
//!
//! **Untrusted dictionaries** ([`Val`], [`vals`], [`clip`] and the `want_*`
//! helpers): what an app sends is plain data, cut to its limits.
//!
//! **The permission store** ([`Grants`], [`Store`]): approvals, one table a
//! service.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use zbus::message::Header;
use zbus::names::BusName;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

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
/// in, whether it is a Snap, and the app id of its systemd unit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Caller {
    pub flatpak: Option<String>,
    /// As xdg-desktop-portal reads it ([`portal_unit_id`]).
    pub unit: Option<String>,
    /// It runs in a Snap ([`in_snap`]).
    pub snap: bool,
    /// A Flatpak with every device (`--device=all`).
    pub all_devices: bool,
}

impl Caller {
    /// Whether xdg-desktop-portal looks this caller up as `app`, and so
    /// reads an answer stored for it: a Flatpak (whose claim was checked), or
    /// a host process in a unit the portal reads as `app`, which has a
    /// desktop entry (`has_entry`). Owning the bus name says nothing to the
    /// portal. An id the app registered itself
    /// (`org.freedesktop.host.portal.Registry`) cannot be seen from here.
    pub fn portal_knows(&self, app: &str, has_entry: impl Fn(&str) -> bool) -> bool {
        !app.is_empty()
            && match &self.flatpak {
                Some(f) => f == app,
                None => !self.snap && self.unit.as_deref() == Some(app) && has_entry(app),
            }
    }
}

/// The app id xdg-desktop-portal 1.22.1 reads for a host process from its
/// `/proc/<pid>/cgroup` (`src/xdp-app-info-host.c`): of the outermost unit
/// under the user's manager (`sd_pid_get_user_unit`), by systemd's names for
/// apps. Everything in strata-core that names a host app by its unit reads it
/// here, so that strata and the portal mean the same app by an id. None for
/// a Snap, which the portal calls `snap.<name>`.
pub fn portal_unit_id(cgroup: &str) -> Option<String> {
    if in_snap(cgroup) {
        return None;
    }
    let path = cgroup.lines().rev().find_map(|l| l.strip_prefix("0::"))?;
    let mut parts = path
        .trim()
        .split('/')
        .filter(|p| !p.is_empty())
        .skip_while(|p| p.ends_with(".slice"));
    let manager = parts.next()?;
    if !(manager.starts_with("user@") && manager.ends_with(".service")) {
        return None;
    }
    let unit = parts.find(|p| !p.ends_with(".slice"))?;
    let alnum = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric());
    let name = unit.strip_prefix("app-")?;
    let name = if let Some(base) = name.strip_suffix(".scope") {
        // app[-<launcher>]-<id>-<random>.scope
        let (head, random) = base.rsplit_once('-')?;
        if !alnum(random) {
            return None;
        }
        head
    } else {
        // app[-<launcher>]-<id>[@<random>|-autostart].service. The launcher
        // is taken first, so it is what an `-autostart` alone leaves.
        name.strip_suffix(".service")?
    };
    let id = match name.split_once('-') {
        Some((launcher, id)) if !launcher.is_empty() && alnum(launcher) && !id.is_empty() => id,
        _ => name,
    };
    let id = if unit.ends_with(".service") {
        id.rsplit_once('@')
            .filter(|(_, random)| alnum(random))
            .map(|(id, _)| id)
            .or_else(|| id.strip_suffix("-autostart"))
            .filter(|id| !id.is_empty())
            .unwrap_or(id)
    } else {
        id
    };
    unescape(id).filter(|id| !id.is_empty())
}

/// Whether a `/proc/<pid>/cgroup` is a Snap's, told as xdg-desktop-portal
/// tells it (`src/xdp-app-info-snap.c`): snapd names its units
/// `snap.<name>.…`.
pub fn in_snap(cgroup: &str) -> bool {
    cgroup.contains("/snap.")
}

/// systemd's `\xNN` escapes undone.
fn unescape(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'x') {
            let hex = s.get(i + 2..i + 4)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub type CallerOf = Arc<dyn Fn(u32) -> Caller + Send + Sync>;

/// An app's name for the Access card and Permissions mode, from its id.
pub type AppName = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// The daemon's [`CallerOf`]: `.flatpak-info`, then `/proc/<pid>/cgroup`.
pub fn proc_caller_of(sandbox: Arc<dyn crate::portal::background::Sandbox>) -> CallerOf {
    Arc::new(move |pid| {
        let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
        let flatpak = sandbox.app_of(i64::from(pid));
        Caller {
            // The portal looks for a Flatpak first.
            snap: flatpak.is_none() && in_snap(&cgroup),
            flatpak,
            unit: portal_unit_id(&cgroup),
            all_devices: sandbox.all_devices(i64::from(pid)),
        }
    })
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
    not_a_snap(&caller)?;
    verify(
        app_id,
        caller.flatpak.as_deref(),
        owns_claim,
        caller.unit.as_deref(),
    )
    .map_err(ClaimError::Unknown)?;
    Ok((caller, pid))
}

/// Refuses a Snap: it is sandboxed, so what passes for a host app (a bus
/// name, a unit) must not pass for it, and strata does not check its own id
/// (`snap.<name>`). A classic Snap is not confined, but it and all it starts
/// are in the same kind of unit, and the cgroup cannot tell them apart.
pub fn not_a_snap(caller: &Caller) -> Result<(), ClaimError> {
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
    let caller_of = caller_of.clone();
    let caller = tokio::task::spawn_blocking(move || {
        if pid > 0 {
            caller_of(pid)
        } else {
            Caller::default()
        }
    })
    .await
    .unwrap_or_default();
    (caller, pid)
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

    fn unit(u: &str) -> Option<String> {
        portal_unit_id(&format!(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/{u}\n"
        ))
    }

    #[test]
    fn the_portal_reads_ids_off_units() {
        for (u, id) in [
            (
                "app-strata-org.example.Agents-17.scope",
                "org.example.Agents",
            ),
            ("app-org.example.Agents-17.scope", "org.example.Agents"),
            ("app-firefox-17.scope", "firefox"),
            ("app-strata-firefox-.scope", "firefox"),
            ("app-nm\\x2dapplet-17.scope", "nm-applet"),
            (
                "app-strata-org.gnome.Nautilus\\x2dPreview-3.scope",
                "org.gnome.Nautilus-Preview",
            ),
            ("app-Hyprland-steam@9f3.service", "steam"),
            (
                "app-strata-org.example.Agents.service",
                "org.example.Agents",
            ),
            ("app-org.example.Agents.service", "org.example.Agents"),
            (
                "app-org.example.Agents-autostart.service",
                "org.example.Agents",
            ),
            (
                "app-gnome-org.example.Agents-autostart.service",
                "org.example.Agents",
            ),
            // Read as the portal does, odd as it is.
            ("app-Hyprland-steam-launch-1.scope", "steam-launch"),
            ("app-firefox-autostart.service", "autostart"),
        ] {
            assert_eq!(unit(u).as_deref(), Some(id), "{u}");
        }
        for none in [
            "app-x.scope",
            "app-strata-org.example.Agents-a_b.scope",
            "dbus.service",
            "strata-org.example.Agents-1.scope",
            "app-.service",
            "app-strata-org.example.Agents-1.slice",
        ] {
            assert_eq!(unit(none), None, "{none}");
        }
    }

    #[test]
    fn the_portal_reads_the_outermost_unit_of_the_users_manager() {
        assert_eq!(
            unit("app-strata-a.b-1.scope/app-strata-c.d-2.scope").as_deref(),
            Some("a.b")
        );
        assert_eq!(
            unit("app-strata.slice/app-strata-a.b-1.scope/sub").as_deref(),
            Some("a.b")
        );
        for none in [
            "",
            "0::/",
            "0::/user.slice/user-1000.slice/session-2.scope",
            "0::/system.slice/app-strata-a.b-1.scope",
            "0::/user.slice/user-1000.slice/user@1000.service/init.scope",
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/snap.a.b-1.scope",
        ] {
            assert_eq!(portal_unit_id(none), None, "{none}");
        }
    }

    #[test]
    fn whom_the_portal_knows() {
        let host = |id: Option<&str>| Caller {
            unit: id.map(str::to_owned),
            ..Caller::default()
        };
        assert!(host(Some("a.b")).portal_knows("a.b", |id| id == "a.b"));
        assert!(!host(Some("a.b")).portal_knows("a.b", |_| false));
        assert!(!host(Some("c.d")).portal_knows("a.b", |_| true));
        assert!(!host(None).portal_knows("a.b", |_| true));
        // The empty id is every app the portal cannot tell.
        assert!(!host(Some("")).portal_knows("", |_| true));
        let flatpak = Caller {
            flatpak: Some("a.b".into()),
            ..Caller::default()
        };
        assert!(flatpak.portal_knows("a.b", |_| false));
        assert!(!flatpak.portal_knows("c.d", |_| true));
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
        assert!(matches!(not_a_snap(&caller), Err(ClaimError::Unknown(_))));
        assert!(!caller.portal_knows("a.b", |_| true));
        assert!(not_a_snap(&Caller::default()).is_ok());
    }
}
