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
//! **Only [`TABLES`].** The store cannot list its tables, so strata names
//! the ones xdg-desktop-portal 1.22.1 keeps answers in (checked in its
//! source, `src/xdp-types.h` and each portal's `.c`). Left out: the document
//! portal's per-file grants (`documents`), OpenURI's remembered app choices
//! (`desktop-used-apps`), and the restore tokens of screen casts, remote
//! desktop and input capture, whose ids are tokens rather than permissions.
//! The methods refuse any other table, so they cannot touch those.

pub mod dbus;
pub mod rpc;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};
use tokio::sync::OnceCell;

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

/// The tables the frontend keeps answers in. `location` holds an accuracy
/// and a time, `inhibit` the kinds allowed (written by GNOME Settings):
/// they can be revoked but not set.
pub const TABLES: [Table; 10] = [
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
}

impl Grant {
    pub fn json(&self) -> Value {
        let t = known(self.table);
        json!({
            "table": self.table,
            "id": self.id,
            "app": self.app,
            "values": self.values,
            "settable": t.is_some_and(|t| t.tristate),
            "ask": t.is_some_and(|t| t.ask),
        })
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
}

impl Permissions {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            store: OnceCell::new(),
        })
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
        store.remove(table, id, app).await.map_err(unreachable)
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
    store.follow(&hub).await;
}
