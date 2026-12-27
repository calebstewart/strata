//! What apps were allowed or refused through the portals (#317): the
//! frontend's permission store (`org.freedesktop.impl.portal.PermissionStore`,
//! served by `xdg-permission-store`), listed and edited for the palette's
//! "Permissions" mode.
//!
//! strata stores nothing of its own here. The frontend writes the answers
//! (the Access card's among them, [`super::access`]); this reads them back,
//! and changes or deletes one when the user says so. The `permissions.*`
//! methods are in [`rpc`]; the store's `Changed` signal becomes the
//! `permissions.changed` event ([`follow`]), so an open list stays current.
//!
//! **External tiles** (#367) are the exception to storing nothing: strata
//! writes the [`crate::tiles::TABLE`] table itself, one id per tile
//! (`<app-id>/<tile-id>`), with the tile's label as its data
//! ([`Grant::label`]). Tiles named in Nix are listed too, as `nix` grants
//! that are in no table and cannot be changed here. **External commands**
//! (#523) are the same in [`crate::commands::TABLE`]: one id per app, the
//! app's name as the label.
//!
//! **Only [`TABLES`].** The store cannot list its tables, so strata names
//! the ones xdg-desktop-portal 1.22.1 keeps answers in (checked in its
//! source, `src/xdp-types.h` and each portal's `.c`). Left out: the document
//! portal's per-file grants (`documents`) and OpenURI's remembered app
//! choices (`desktop-used-apps`). The methods refuse any other table, so
//! they cannot touch those.
//!
//! **Restore tokens** (#340). A share made with "don't ask again" (#289)
//! leaves a token in `screencast`, `remote-desktop` or `input-capture`
//! (`src/xdp-session-persistence.c`): the id is the token, the app's value
//! `["yes"]`, and the data the backend's restore data, `(suv)`. Deleting
//! the app's entry makes its next share ask again; one already running
//! goes on until it ends. What was shared is read from the data when xdph
//! wrote it ([`detail`]); otherwise a token says only which table it is in.
//!
//! A screen cast's token is saved again, under the same id, when its
//! session closes (`screen_cast_session_close`), so revoking it during
//! the share would last only until the share ends. strata remembers the
//! screen-cast tokens it revoked and deletes one again when the store
//! says it is back ([`Permissions::resaved`]). That is safe: a token the
//! store no longer has is dropped when an app passes it, and its next
//! share gets a new id. Remote desktop and input capture save nothing on
//! close. A share started from its token is not listed while it runs: the
//! frontend takes the token out of the store at the start and puts it back
//! at the end.

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};
use tokio::sync::OnceCell;
use zbus::zvariant::Value as Variant;

use super::dialog::BoxFuture;
use crate::state::StateHub;

/// A table strata lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Table {
    pub name: &'static str,
    /// Its values are one of `yes`, `no` and `ask` (the frontend's
    /// tristate), so it can be set to `no`.
    pub tristate: bool,
    /// The frontend asks the app's question again on `ask`. Elsewhere it
    /// treats `ask` as allowed (notifications) or as unset.
    pub ask: bool,
}

const fn table(name: &'static str, tristate: bool, ask: bool) -> Table {
    Table {
        name,
        tristate,
        ask,
    }
}

/// The tables whose tokens the frontend saves again when the session
/// closes.
const RESAVED: [&str; 1] = ["screencast"];

/// The tables the frontend keeps answers in. `location` holds an accuracy
/// and a time, `inhibit` the kinds allowed (written by GNOME Settings):
/// they can be revoked but not set, as can the restore tokens.
pub const TABLES: [Table; 15] = [
    table("devices", true, true),
    table("screenshot", true, true),
    table("background", true, true),
    table("wallpaper", true, true),
    table("notifications", true, false),
    table("usb", true, false),
    table("gamemode", true, false),
    table("realtime", true, false),
    table("location", false, false),
    table("inhibit", false, false),
    table("screencast", false, false),
    table("remote-desktop", false, false),
    table("input-capture", false, false),
    table(crate::tiles::TABLE, true, false),
    table(crate::commands::TABLE, true, false),
];

pub fn known(name: &str) -> Option<Table> {
    TABLES.iter().copied().find(|t| t.name == name)
}

/// One app's entry under one id of one table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub table: &'static str,
    pub id: String,
    /// `""` is every unsandboxed app: the frontend stores their answers
    /// under the empty id.
    pub app: String,
    pub values: Vec<String>,
    /// What a restore token shares, when its data says.
    pub detail: Option<Detail>,
    /// An external tile's label, from its data.
    pub label: Option<String>,
    /// An external tile named in Nix: in no table, and fixed.
    pub nix: bool,
}

/// What a restore token shares: `kind` is `screen`, `window`, `workspace`
/// or `region`, `name` the output, window class or workspace (a region's
/// output).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub kind: &'static str,
    pub name: String,
}

/// Reads a restore token's data, best effort: xdph 1.5.0 writes
/// `("hyprland", 3, {"output" | "windowClass" | "workspace", "geometry"?,
/// ...})` (`src/portals/Screencopy.cpp`, `getFullRestoreStruct`). Anything
/// else (another backend, an older version, no data) is `None`.
pub fn detail(data: &Variant<'_>) -> Option<Detail> {
    let Variant::Structure(s) = unwrapped(data) else {
        return None;
    };
    let [Variant::Str(backend), Variant::U32(_), inner] = s.fields() else {
        return None;
    };
    if backend.as_str() != "hyprland" {
        return None;
    }
    let Variant::Dict(d) = unwrapped(inner) else {
        return None;
    };
    let get = |key: &str| {
        d.iter()
            .find(|(k, _)| matches!(unwrapped(k), Variant::Str(s) if s.as_str() == key))
            .map(|(_, v)| unwrapped(v))
    };
    let string = |key: &str| match get(key)? {
        Variant::Str(s) if !s.is_empty() => Some(s.to_string()),
        _ => None,
    };
    // A window with no class is still a window share; xdph writes no
    // output with it.
    let (kind, name) = if let Some(c) = string("windowClass") {
        ("window", c)
    } else if get("windowHandle").is_some() {
        ("window", String::new())
    } else if let Some(w) = string("workspace") {
        ("workspace", w)
    } else {
        let o = string("output")?;
        let kind = if get("geometry").is_some() {
            "region"
        } else {
            "screen"
        };
        (kind, o)
    };
    Some(Detail { kind, name })
}

/// An external tile's label: its data is `a{sv}` with `label`.
pub fn label(data: &Variant<'_>) -> Option<String> {
    let Variant::Dict(d) = unwrapped(data) else {
        return None;
    };
    d.iter()
        .find_map(|(k, v)| match (unwrapped(k), unwrapped(v)) {
            (Variant::Str(k), Variant::Str(v)) if k.as_str() == "label" && !v.is_empty() => {
                Some(crate::extapp::clip(v.as_str(), crate::tiles::LABEL_MAX))
            }
            _ => None,
        })
}

fn unwrapped<'a, 'v>(mut v: &'a Variant<'v>) -> &'a Variant<'v> {
    while let Variant::Value(inner) = v {
        v = inner;
    }
    v
}

impl Grant {
    pub fn json(&self) -> Value {
        let t = known(self.table);
        let mut v = json!({
            "table": self.table,
            "id": self.id,
            "app": self.app,
            "values": self.values,
            "settable": !self.nix && t.is_some_and(|t| t.tristate),
            "ask": t.is_some_and(|t| t.ask),
        });
        if let Some(d) = &self.detail {
            v["detail"] = json!({ "kind": d.kind, "name": d.name });
        }
        if let Some(l) = &self.label {
            v["label"] = json!(l);
        }
        if self.nix {
            v["nix"] = json!(true);
        }
        v
    }
}

/// The store, as strata uses it. [`dbus::Store`] is the real one.
pub trait Store: Send + Sync {
    fn list(&self) -> BoxFuture<'_, zbus::Result<Vec<Grant>>>;
    fn set<'a>(
        &'a self,
        table: &'a str,
        id: &'a str,
        app: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>>;
    fn remove<'a>(
        &'a self,
        table: &'a str,
        id: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>>;
}

/// The store once strata-core has a session bus; the methods wait for it
/// briefly at startup rather than fail.
pub struct Permissions {
    store: OnceCell<Arc<dyn Store>>,
    /// The `(table, id, app)` of each screen-cast token revoked while
    /// strata-core runs. Tokens are random, so these stay small and are
    /// never handed out again.
    revoked: Mutex<HashSet<(String, String, String)>>,
    /// The external tiles named in Nix, `<app-id>/<tile-id>`.
    nix_tiles: Mutex<Vec<String>>,
}

impl Permissions {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            store: OnceCell::new(),
            revoked: Mutex::new(HashSet::new()),
            nix_tiles: Mutex::new(Vec::new()),
        })
    }

    pub fn set_nix_tiles(&self, keys: Vec<String>) {
        *self.nix_tiles.lock().unwrap() = keys;
    }

    /// A grant for each tile named in Nix, in place of any the store has.
    fn with_nix_tiles(&self, grants: &mut Vec<Grant>) {
        let keys = self.nix_tiles.lock().unwrap().clone();
        for k in keys {
            let Some((app, _)) = k.split_once('/') else {
                continue;
            };
            let stored = grants
                .iter()
                .position(|g| g.table == crate::tiles::TABLE && g.id == k && g.app == app);
            let label = stored.and_then(|i| grants.remove(i).label);
            grants.push(Grant {
                table: crate::tiles::TABLE,
                id: k.clone(),
                app: app.to_owned(),
                values: vec!["yes".to_owned()],
                detail: None,
                label,
                nix: true,
            });
        }
    }

    pub fn attach(&self, store: Arc<dyn Store>) {
        let _ = self.store.set(store);
    }

    fn store(&self) -> Result<&Arc<dyn Store>, RpcError> {
        self.store.get().ok_or_else(|| {
            RpcError::new(
                codes::INTERNAL_ERROR,
                "no session bus: the permission store cannot be reached",
            )
        })
    }

    pub async fn list(&self) -> Result<Value, RpcError> {
        let mut grants = self.store()?.list().await.map_err(unreachable)?;
        self.with_nix_tiles(&mut grants);
        grants.sort_by(|a, b| {
            (a.app.is_empty(), &a.app, a.table, &a.id).cmp(&(
                b.app.is_empty(),
                &b.app,
                b.table,
                &b.id,
            ))
        });
        Ok(json!({ "grants": grants.iter().map(Grant::json).collect::<Vec<_>>() }))
    }

    /// Sets one app's answer to `no` or `ask`. Never `yes`: allowing is the
    /// app's question to ask, on the Access card.
    pub async fn set(&self, table: &str, id: &str, app: &str, value: &str) -> Result<(), RpcError> {
        let t = checked(table)?;
        match value {
            "no" if t.tristate => {}
            "ask" if t.ask => {}
            "no" | "ask" => {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("{table} cannot be set to {value}; it can only be revoked"),
                ))
            }
            _ => {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    "value must be \"no\" or \"ask\"",
                ))
            }
        }
        let store = self.store()?;
        present(store, table, id, app).await?;
        store.set(table, id, app, value).await.map_err(unreachable)
    }

    /// Deletes one app's answer: it is asked again (or, where the portal
    /// asks nobody, gets the portal's default) on its next request.
    pub async fn remove(&self, table: &str, id: &str, app: &str) -> Result<(), RpcError> {
        checked(table)?;
        let store = self.store()?;
        present(store, table, id, app).await?;
        if RESAVED.contains(&table) {
            // Before the delete, so its `Changed` cannot overtake it.
            self.revoked
                .lock()
                .unwrap()
                .insert((table.to_owned(), id.to_owned(), app.to_owned()));
        }
        store.remove(table, id, app).await.map_err(unreachable)
    }

    /// The store changed `table/id`, which now has entries for `apps`.
    /// Deletes again each one strata revoked: the frontend saved it back
    /// as the share that was running when it was revoked ended.
    pub async fn resaved<'a>(&self, table: &str, id: &str, apps: impl Iterator<Item = &'a str>) {
        let again: Vec<String> = {
            let revoked = self.revoked.lock().unwrap();
            apps.filter(|app| {
                revoked.contains(&(table.to_owned(), id.to_owned(), (*app).to_owned()))
            })
            .map(str::to_owned)
            .collect()
        };
        let Ok(store) = self.store() else { return };
        for app in again {
            tracing::info!(
                "permissions: {table}/{id} was saved again for {app:?}; revoking it again"
            );
            if let Err(err) = store.remove(table, id, &app).await {
                tracing::warn!("permissions: cannot revoke {table}/{id} again ({err})");
            }
        }
    }
}

fn checked(table: &str) -> Result<Table, RpcError> {
    known(table).ok_or_else(|| {
        RpcError::new(
            codes::INVALID_PARAMS,
            format!("{table} is not a table strata lists"),
        )
    })
}

/// -32001 for an app the table has no entry for, so a stale row does not
/// create one.
async fn present(store: &Arc<dyn Store>, table: &str, id: &str, app: &str) -> Result<(), RpcError> {
    let grants = store.list().await.map_err(unreachable)?;
    if grants
        .iter()
        .any(|g| g.table == table && g.id == id && g.app == app)
    {
        Ok(())
    } else {
        Err(RpcError::new(
            codes::NOT_FOUND,
            format!("{table}/{id} has no entry for {app:?}"),
        ))
    }
}

fn unreachable(err: zbus::Error) -> RpcError {
    RpcError::new(
        codes::INTERNAL_ERROR,
        format!("the permission store did not answer: {err}"),
    )
}

/// Announces a change to a listed table as `permissions.changed`.
pub fn changed(hub: &StateHub, table: &str, id: &str) {
    if known(table).is_some() {
        hub.emit("permissions.changed", json!({ "table": table, "id": id }));
    }
}

/// Connects the store on `connection` and follows its `Changed` signal for
/// as long as strata-core runs.
pub async fn follow(
    permissions: Arc<Permissions>,
    hub: Arc<StateHub>,
    connection: zbus::Connection,
) {
    let store = match dbus::Store::new(&connection).await {
        Ok(s) => Arc::new(s),
        Err(err) => {
            tracing::warn!("permissions: cannot reach the permission store ({err})");
            return;
        }
    };
    permissions.attach(store.clone());
    store.follow(&hub, &permissions).await;
}
