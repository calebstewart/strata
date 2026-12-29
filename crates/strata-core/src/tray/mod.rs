//! The system tray (#343): strata-core is the StatusNotifierItem watcher
//! (`org.kde.StatusNotifierWatcher`) and its only host.
//!
//! Apps (Discord, Steam, Slack, nm-applet, Syncthing) register an item with
//! the watcher. strata-core reads each item's properties, follows its
//! `New*` signals, and publishes the `tray` part; the shell draws it and
//! acts through `tray.*` (docs/protocol.md). Menus are
//! `com.canonical.dbusmenu`, read on demand ([`menu`]).
//!
//! **Why core, not the shell.** The shell restarts on every rebuild, and
//! many apps register their item once, at startup: a watcher in the shell
//! would lose them each time. Here they survive, and core can match an item
//! to its app (below) the way the Background portal (#297) knows apps.
//!
//! **Owning the name.** Once, with `DoNotQueue`, objects served before the
//! name is requested, as the notification server does. If another tray
//! (waybar, a second shell) has it, strata runs without a tray and says so
//! (`server: "taken"`).
//!
//! **Registrations.** `RegisterStatusNotifierItem` takes a bus name (the
//! item at `/StatusNotifierItem`), an object path (Ayatana's
//! libappindicator: the item is the sender's), or `name/path`. A
//! well-known name must be the sender's own, so no client can register (or
//! replace) another's item. An item's id is its bus name and path,
//! `:1.42/StatusNotifierItem`, as `RegisteredStatusNotifierItems` lists
//! them. It goes when its owner leaves the bus. At most [`PER_OWNER_MAX`]
//! items per connection and [`TOTAL_MAX`] in all.
//!
//! **Its app.** An item's `Id` is free text (`chrome_status_icon_1`), so the
//! app comes from the owner's pid instead: the Flatpak it runs in (as the
//! portal frontend names apps, so it matches the `background` part's
//! `appId`), else the systemd scope strata launched it in
//! (`app-strata-<id>-<n>.scope`, see [`scope_app_id`]). Else `appId` is ""
//! and the shell guesses from the item's `Id` and title.
//!
//! **Untrusted.** Every string comes from the app: titles, tooltips and menu
//! labels are plain text, bounded ([`TEXT_MAX`]); tooltip markup is stripped
//! by the notification sanitiser. Icons go through [`icon`]: a file only if
//! it is an image file, pixels only within [`PIXMAP_SIDE_MAX`] and
//! [`PIXMAP_BYTES_MAX`].

pub mod dbus;
pub mod icon;
pub mod menu;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};

use crate::state::StateHub;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
pub const WATCHER_PATH: &str = "/StatusNotifierWatcher";
pub const ITEM_INTERFACE: &str = "org.kde.StatusNotifierItem";
pub const MENU_INTERFACE: &str = "com.canonical.dbusmenu";
/// Where an item registered by bus name lives.
pub const DEFAULT_ITEM_PATH: &str = "/StatusNotifierItem";

/// Items one bus connection may register.
pub const PER_OWNER_MAX: usize = 8;
/// Items in all.
pub const TOTAL_MAX: usize = 64;
/// Titles, tooltips and menu labels are cut to this many characters.
pub const TEXT_MAX: usize = 200;
/// A pixmap wider or taller than this is ignored.
pub const PIXMAP_SIDE_MAX: i32 = 256;
/// An item's pixmaps, all sizes together, past this are ignored.
pub const PIXMAP_BYTES_MAX: usize = 1024 * 1024;
/// How long an app has to answer a call (an activation, a menu).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(2);

/// Whether the watcher's name is ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerStatus {
    /// Not started yet, or starting.
    Starting,
    Owned,
    /// Another tray owns the name.
    Taken,
    /// No session bus.
    Unavailable,
}

impl ServerStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Owned => "owned",
            Self::Taken => "taken",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Where an item, or its menu, is on the bus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The name to call: the one it registered with.
    pub bus: String,
    pub path: String,
}

/// One registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    /// `bus` and `path` run together.
    pub id: String,
    /// The owner's unique name: the item goes when it leaves.
    pub owner: String,
    pub item: Target,
}

/// What `RegisterStatusNotifierItem`'s argument names, from `sender`: the
/// bus name and the path. `owner_of` gives a well-known name's owner.
pub fn registration(
    service: &str,
    sender: &str,
    owner_of: Option<&str>,
) -> Result<Registration, String> {
    let service = service.trim();
    let (bus, path) = if service.starts_with('/') {
        (sender.to_owned(), service.to_owned())
    } else if let Some((bus, path)) = service.split_once('/') {
        (bus.to_owned(), format!("/{path}"))
    } else if service.is_empty() {
        return Err("empty service".into());
    } else {
        (service.to_owned(), DEFAULT_ITEM_PATH.to_owned())
    };
    if !valid_path(&path) {
        return Err(format!("not an object path: {path}"));
    }
    if bus.is_empty() {
        return Err("no bus name".into());
    }
    if bus.starts_with(':') {
        if bus != sender {
            return Err(format!("{sender} may not register {bus}'s item"));
        }
    } else if owner_of != Some(sender) {
        return Err(format!("{sender} does not own {bus}"));
    }
    Ok(Registration {
        id: format!("{bus}{path}"),
        owner: sender.to_owned(),
        item: Target { bus, path },
    })
}

/// A D-Bus object path: `/`, or `/`-separated runs of `[A-Za-z0-9_]`.
pub fn valid_path(path: &str) -> bool {
    if path == "/" {
        return true;
    }
    path.len() <= 255
        && path.starts_with('/')
        && path[1..].split('/').all(|seg| {
            !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

/// One `IconPixmap` entry, `(iiay)`: ARGB32 in network byte order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pixmap {
    pub width: i32,
    pub height: i32,
    pub argb: Vec<u8>,
}

/// An item's properties, as read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Props {
    /// `Id`: the app's name for the item, free text.
    pub id: String,
    pub title: String,
    /// `Status`: `Passive`, `Active` or `NeedsAttention`.
    pub status: String,
    pub icon_name: String,
    pub icon_theme_path: String,
    pub icon_pixmap: Vec<Pixmap>,
    pub attention_icon_name: String,
    pub attention_icon_pixmap: Vec<Pixmap>,
    /// `ToolTip`'s title and its (possibly marked-up) text.
    pub tooltip_title: String,
    pub tooltip_text: String,
    /// `Menu`: a dbusmenu object path, or empty.
    pub menu: String,
    pub item_is_menu: bool,
}

/// What the item says about itself, as the part shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Passive,
    Active,
    NeedsAttention,
}

impl Status {
    /// Anything unknown is `Active`: shown, not alarming.
    pub fn parse(s: &str) -> Self {
        match s {
            "Passive" => Self::Passive,
            "NeedsAttention" => Self::NeedsAttention,
            _ => Self::Active,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Passive => "passive",
            Self::Active => "active",
            Self::NeedsAttention => "needsAttention",
        }
    }
}

/// Plain text, whitespace runs folded to one space, cut at [`TEXT_MAX`]
/// characters.
pub fn text(raw: &str) -> String {
    let folded = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    match folded.char_indices().nth(TEXT_MAX) {
        Some((at, _)) => format!("{}…", &folded[..at]),
        None => folded,
    }
}

/// A tooltip's text: its markup stripped, then [`text`].
pub fn tooltip(title: &str, body: &str) -> String {
    let body = crate::notifications::markup::sanitize(body, 4 * TEXT_MAX).plain;
    let (title, body) = (text(title), text(&body));
    match (title.is_empty(), body.is_empty()) {
        (_, true) => title,
        (true, false) => body,
        (false, false) if title == body => title,
        (false, false) => text(&format!("{title} · {body}")),
    }
}

/// The app id in a systemd unit named by the desktop convention,
/// `app[-<launcher>]-<id>-<random>.scope` or
/// `app[-<launcher>]-<id>@<random>.service`, from a `/proc/<pid>/cgroup`
/// (its last `0::` path's last component). The id has its dashes escaped
/// (`\x2d`), so the parts split on `-`.
pub fn scope_app_id(cgroup: &str) -> Option<String> {
    let path = cgroup.lines().rev().find_map(|l| l.strip_prefix("0::"))?;
    let unit = path.trim().rsplit('/').next()?;
    let parts: Vec<&str> = if let Some(base) = unit.strip_suffix(".scope") {
        // app[-launcher]-id-random
        let parts: Vec<&str> = base.split('-').collect();
        if parts.len() < 3 {
            return None;
        }
        parts[..parts.len() - 1].to_vec()
    } else {
        // app[-launcher]-id[@random]
        let base = unit.strip_suffix(".service")?;
        let base = base.split_once('@').map_or(base, |(b, _)| b);
        base.split('-').collect()
    };
    if parts.first() != Some(&"app") || parts.len() < 2 {
        return None;
    }
    // The id is the last part; a launcher, when there is one, before it.
    let id = unescape(parts.last()?)?;
    (!id.is_empty() && id != "app").then_some(id)
}

/// systemd's `\xNN` escapes undone.
pub(crate) fn unescape(s: &str) -> Option<String> {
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

/// What strata-core asks of the bus about items: implemented over the
/// session bus in [`dbus`], and by fakes in the tests.
pub trait Calls: Send + Sync {
    fn activate(&self, item: &Target, x: i32, y: i32) -> BoxFuture<'_, Result<(), CallError>>;
    fn secondary_activate(
        &self,
        item: &Target,
        x: i32,
        y: i32,
    ) -> BoxFuture<'_, Result<(), CallError>>;
    fn context_menu(&self, item: &Target, x: i32, y: i32) -> BoxFuture<'_, Result<(), CallError>>;
    fn scroll(
        &self,
        item: &Target,
        delta: i32,
        orientation: &str,
    ) -> BoxFuture<'_, Result<(), CallError>>;
    /// `AboutToShow` for entry `parent`, then `GetLayout` from it.
    fn layout(&self, menu: &Target, parent: i32) -> BoxFuture<'_, Result<menu::Node, CallError>>;
    /// `Event(id, "clicked", …)`.
    fn clicked(&self, menu: &Target, id: i32) -> BoxFuture<'_, Result<(), CallError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// The item has no such method (many have no `Activate`).
    Unsupported,
    /// No answer within [`CALL_TIMEOUT`].
    Timeout,
    Failed(String),
}

impl CallError {
    fn into_rpc(self, what: &str) -> RpcError {
        let message = match self {
            Self::Unsupported => format!("the app does not support {what}"),
            Self::Timeout => "the app is not responding".to_owned(),
            Self::Failed(err) => format!("{what} failed: {err}"),
        };
        RpcError::new(codes::INTERNAL_ERROR, message)
    }
}

struct Item {
    reg: Registration,
    /// The owner's app, or "".
    app_id: String,
    /// Order of registration, for a stable list.
    seq: u64,
    /// None until the first read succeeds; such an item is not listed.
    props: Option<Props>,
    /// What the part shows for the icon, worked out when props change.
    icon: icon::Chosen,
    /// Bumped while a menu is open and the app changes it.
    menu_revision: u64,
    menu_open: bool,
    /// Bumped by each `tray.menuClosed`: a read that started before one
    /// does not open the menu again when it ends.
    menu_epoch: u64,
}

#[derive(Default)]
struct Inner {
    items: BTreeMap<String, Item>,
    seq: u64,
}

pub struct Tray {
    hub: Arc<StateHub>,
    files: Arc<dyn icon::Files>,
    calls: OnceLock<Arc<dyn Calls>>,
    status: Mutex<ServerStatus>,
    inner: Mutex<Inner>,
}

/// See [`Tray::prepare`].
pub enum Prepared {
    Unchanged,
    Icon(icon::Chosen),
    Choose,
}

/// Why a registration was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    TooMany,
}

impl Tray {
    pub fn new(hub: Arc<StateHub>, files: Arc<dyn icon::Files>) -> Arc<Self> {
        let tray = Arc::new(Self {
            hub,
            files,
            calls: OnceLock::new(),
            status: Mutex::new(ServerStatus::Starting),
            inner: Mutex::new(Inner::default()),
        });
        tray.publish(&tray.lock());
        tray
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn attach(&self, calls: Arc<dyn Calls>) {
        let _ = self.calls.set(calls);
    }

    pub fn set_status(&self, status: ServerStatus) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = status;
        self.publish(&self.lock());
    }

    fn publish(&self, inner: &Inner) {
        let status = *self.status.lock().unwrap_or_else(|e| e.into_inner());
        let mut items: Vec<&Item> = inner.items.values().filter(|i| i.props.is_some()).collect();
        items.sort_by_key(|i| i.seq);
        let items: Vec<Value> = items.into_iter().map(item_json).collect();
        self.hub
            .set("tray", json!({ "server": status.as_str(), "items": items }));
    }

    /// Adds (or replaces) a registration. Listed once its properties are
    /// read ([`Tray::set_props`]).
    pub fn register(&self, reg: Registration, app_id: String) -> Result<(), Refused> {
        let mut inner = self.lock();
        if !inner.items.contains_key(&reg.id) {
            let owned = inner
                .items
                .values()
                .filter(|i| i.reg.owner == reg.owner)
                .count();
            if owned >= PER_OWNER_MAX || inner.items.len() >= TOTAL_MAX {
                return Err(Refused::TooMany);
            }
        }
        inner.seq += 1;
        let seq = inner.seq;
        let old = inner.items.remove(&reg.id);
        inner.items.insert(
            reg.id.clone(),
            Item {
                reg,
                app_id,
                // A re-registration keeps its place, what was read, and its
                // open menu's state, so an open menu still follows changes.
                seq: old.as_ref().map_or(seq, |o| o.seq),
                props: old.as_ref().and_then(|o| o.props.clone()),
                menu_revision: old.as_ref().map_or(0, |o| o.menu_revision),
                menu_open: old.as_ref().is_some_and(|o| o.menu_open),
                menu_epoch: old.as_ref().map_or(0, |o| o.menu_epoch),
                icon: old.map(|o| o.icon).unwrap_or_default(),
            },
        );
        Ok(())
    }

    /// The registered ids, in order, read or not.
    pub fn ids(&self) -> Vec<String> {
        let inner = self.lock();
        let mut items: Vec<&Item> = inner.items.values().collect();
        items.sort_by_key(|i| i.seq);
        items.into_iter().map(|i| i.reg.id.clone()).collect()
    }

    pub fn registration_of(&self, id: &str) -> Option<Registration> {
        self.lock().items.get(id).map(|i| i.reg.clone())
    }

    /// The item's properties were read, the icon worked out here with no
    /// lock held. The daemon ([`dbus`]) calls [`Tray::prepare`] and
    /// [`Tray::store_props`] instead, to work it out off the executor.
    #[cfg(test)]
    pub fn set_props(&self, id: &str, props: Props) {
        let icon = match self.prepare(id, &props) {
            Prepared::Unchanged => return,
            Prepared::Icon(icon) => icon,
            Prepared::Choose => icon::choose(&props, self.files.as_ref()),
        };
        self.store_props(id, props, icon);
    }

    /// What storing `props` takes: nothing (the same as stored, or no such
    /// item), the stored icon (no icon property changed), or a new choice.
    pub fn prepare(&self, id: &str, props: &Props) -> Prepared {
        let inner = self.lock();
        let Some(item) = inner.items.get(id) else {
            return Prepared::Unchanged;
        };
        match &item.props {
            Some(old) if old == props => Prepared::Unchanged,
            Some(old) if icon::same_icon(old, props) => Prepared::Icon(item.icon.clone()),
            _ => Prepared::Choose,
        }
    }

    pub fn files(&self) -> Arc<dyn icon::Files> {
        self.files.clone()
    }

    /// Stores what was read and its icon.
    pub fn store_props(&self, id: &str, props: Props, icon: icon::Chosen) {
        let mut inner = self.lock();
        let Some(item) = inner.items.get_mut(id) else {
            return;
        };
        if item.props.as_ref() == Some(&props) {
            return;
        }
        item.icon = icon;
        item.props = Some(props);
        self.publish(&inner);
    }

    /// Removes one item; false when it was not there.
    pub fn remove(&self, id: &str) -> bool {
        let mut inner = self.lock();
        let gone = inner.items.remove(id).is_some();
        if gone {
            self.publish(&inner);
        }
        gone
    }

    /// Removes every item of a bus connection that left; their ids.
    pub fn remove_owner(&self, owner: &str) -> Vec<String> {
        let mut inner = self.lock();
        let ids: Vec<String> = inner
            .items
            .values()
            .filter(|i| i.reg.owner == owner)
            .map(|i| i.reg.id.clone())
            .collect();
        for id in &ids {
            inner.items.remove(id);
        }
        if !ids.is_empty() {
            self.publish(&inner);
        }
        ids
    }

    /// The menu of an item that is open changed: the shell fetches it again.
    pub fn menu_changed(&self, id: &str) {
        let mut inner = self.lock();
        let Some(item) = inner.items.get_mut(id) else {
            return;
        };
        if item.menu_open {
            item.menu_revision += 1;
            self.publish(&inner);
        }
    }

    /// The item and its menu object, for calls; an RPC error when unknown.
    fn target(&self, id: &str) -> Result<(Target, Option<Target>, bool), RpcError> {
        let inner = self.lock();
        let item = inner
            .items
            .get(id)
            .filter(|i| i.props.is_some())
            .ok_or_else(|| RpcError::new(codes::NOT_FOUND, format!("no tray item {id}")))?;
        let props = item.props.as_ref().expect("filtered");
        let menu = (!props.menu.is_empty() && valid_path(&props.menu)).then(|| Target {
            bus: item.reg.item.bus.clone(),
            path: props.menu.clone(),
        });
        Ok((item.reg.item.clone(), menu, props.item_is_menu))
    }

    fn calls(&self) -> Result<&Arc<dyn Calls>, RpcError> {
        self.calls
            .get()
            .ok_or_else(|| RpcError::new(codes::INTERNAL_ERROR, "the tray is not on the bus"))
    }

    /// A click: `Activate`, unless the item is only a menu (`ItemIsMenu`) or
    /// has no `Activate`, when the shell should show the menu. Returns
    /// whether it should.
    pub async fn activate(&self, id: &str) -> Result<bool, RpcError> {
        let (item, menu, item_is_menu) = self.target(id)?;
        if item_is_menu && menu.is_some() {
            return Ok(true);
        }
        match self.calls()?.activate(&item, 0, 0).await {
            Ok(()) => Ok(false),
            Err(CallError::Unsupported) if menu.is_some() => Ok(true),
            Err(CallError::Unsupported) => {
                // No menu either: let the app draw its own.
                self.calls()?
                    .context_menu(&item, 0, 0)
                    .await
                    .map(|()| false)
                    .map_err(|e| e.into_rpc("Activate"))
            }
            Err(e) => Err(e.into_rpc("Activate")),
        }
    }

    pub async fn secondary_activate(&self, id: &str) -> Result<(), RpcError> {
        let (item, _, _) = self.target(id)?;
        self.calls()?
            .secondary_activate(&item, 0, 0)
            .await
            .map_err(|e| e.into_rpc("SecondaryActivate"))
    }

    pub async fn scroll(&self, id: &str, delta: i32, horizontal: bool) -> Result<(), RpcError> {
        let (item, _, _) = self.target(id)?;
        let orientation = if horizontal { "horizontal" } else { "vertical" };
        self.calls()?
            .scroll(&item, delta, orientation)
            .await
            .map_err(|e| e.into_rpc("Scroll"))
    }

    /// The entries under `parent` (0, the root) of the item's menu, as the
    /// part's entries (see [`menu::entries`]): the app is told it is about
    /// to be shown first, so a submenu it fills in lazily is filled in. An
    /// item with no dbusmenu gets `ContextMenu` (the app draws its own)
    /// and `null`.
    pub async fn menu(&self, id: &str, parent: i32) -> Result<Value, RpcError> {
        let (item, menu, _) = self.target(id)?;
        let epoch = self.lock().items.get(id).map_or(0, |i| i.menu_epoch);
        let Some(menu) = menu else {
            self.calls()?
                .context_menu(&item, 0, 0)
                .await
                .map_err(|e| e.into_rpc("ContextMenu"))?;
            return Ok(Value::Null);
        };
        let root = self
            .calls()?
            .layout(&menu, parent)
            .await
            .map_err(|e| e.into_rpc("the menu"))?;
        let mut inner = self.lock();
        let revision = match inner.items.get_mut(id) {
            // Closed while it was being read: it stays closed.
            Some(item) if item.menu_epoch != epoch => item.menu_revision,
            Some(item) => {
                let changed = !item.menu_open;
                item.menu_open = true;
                let revision = item.menu_revision;
                if changed {
                    self.publish(&inner);
                }
                revision
            }
            None => 0,
        };
        Ok(json!({ "revision": revision, "entries": menu::entries(&root) }))
    }

    /// The menu closed: its changes no longer matter.
    pub fn menu_closed(&self, id: &str) {
        let mut inner = self.lock();
        if let Some(item) = inner.items.get_mut(id) {
            item.menu_epoch += 1;
            if item.menu_open {
                item.menu_open = false;
                self.publish(&inner);
            }
        }
    }

    /// Entry `entry` of the item's menu was chosen.
    pub async fn menu_event(&self, id: &str, entry: i32) -> Result<(), RpcError> {
        let (_, menu, _) = self.target(id)?;
        let menu =
            menu.ok_or_else(|| RpcError::new(codes::NOT_FOUND, format!("{id} has no menu")))?;
        self.calls()?
            .clicked(&menu, entry)
            .await
            .map_err(|e| e.into_rpc("the menu entry"))
    }
}

fn item_json(item: &Item) -> Value {
    let props = item.props.as_ref().expect("listed items have props");
    let status = Status::parse(&props.status);
    let title = [
        props.title.as_str(),
        props.tooltip_title.as_str(),
        props.id.as_str(),
    ]
    .into_iter()
    .map(text)
    .find(|t| !t.is_empty())
    .unwrap_or_default();
    let attention = status == Status::NeedsAttention;
    let icon = if attention && !item.icon.attention.is_empty() {
        &item.icon.attention
    } else {
        &item.icon.normal
    };
    let has_menu = !props.menu.is_empty() && valid_path(&props.menu);
    json!({
        "id": item.reg.id,
        "appId": item.app_id,
        "itemId": text(&props.id),
        "title": title,
        "tooltip": tooltip(&props.tooltip_title, &props.tooltip_text),
        "status": status.as_str(),
        "icon": icon.primary,
        "iconFallback": icon.fallback,
        "hasMenu": has_menu,
        "itemIsMenu": props.item_is_menu && has_menu,
        "menuRevision": item.menu_revision,
    })
}
