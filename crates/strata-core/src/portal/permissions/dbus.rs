//! The permission store on the session bus (`xdg-permission-store`, which
//! D-Bus activates on the first call).

use std::collections::HashMap;

use futures_util::StreamExt;
use zbus::zvariant::OwnedValue;
use zbus::Connection;

use super::{changed, detail, label, BoxFuture, Grant, Permissions, TABLES};
use crate::state::StateHub;

#[zbus::proxy(
    interface = "org.freedesktop.impl.portal.PermissionStore",
    default_service = "org.freedesktop.impl.portal.PermissionStore",
    default_path = "/org/freedesktop/impl/portal/PermissionStore"
)]
pub(crate) trait PermissionStore {
    fn list(&self, table: &str) -> zbus::Result<Vec<String>>;

    fn lookup(
        &self,
        table: &str,
        id: &str,
    ) -> zbus::Result<(HashMap<String, Vec<String>>, OwnedValue)>;

    fn set_permission(
        &self,
        table: &str,
        create: bool,
        id: &str,
        app: &str,
        permissions: &[&str],
    ) -> zbus::Result<()>;

    fn set_value(
        &self,
        table: &str,
        create: bool,
        id: &str,
        data: &zbus::zvariant::Value<'_>,
    ) -> zbus::Result<()>;

    fn delete_permission(&self, table: &str, id: &str, app: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    fn changed(
        &self,
        table: &str,
        id: &str,
        deleted: bool,
        data: OwnedValue,
        permissions: HashMap<String, Vec<String>>,
    ) -> zbus::Result<()>;
}

pub struct Store {
    proxy: PermissionStoreProxy<'static>,
}

impl Store {
    pub async fn new(connection: &Connection) -> zbus::Result<Self> {
        Ok(Self {
            proxy: PermissionStoreProxy::new(connection).await?,
        })
    }

    async fn grants(&self) -> zbus::Result<Vec<Grant>> {
        let mut out = Vec::new();
        for table in TABLES {
            for id in self.proxy.list(table.name).await? {
                // Deleted between the two calls: nothing to list.
                let Ok((apps, data)) = self.proxy.lookup(table.name, &id).await else {
                    continue;
                };
                let detail = detail(&data);
                let label = label(table.name, &data);
                for (app, values) in apps {
                    out.push(Grant {
                        table: table.name,
                        id: id.clone(),
                        app,
                        values,
                        detail: detail.clone(),
                        label: label.clone(),
                        nix: false,
                    });
                }
            }
        }
        Ok(out)
    }

    /// Emits `permissions.changed` for each `Changed` until the connection
    /// ends, and revokes again what the frontend saved back.
    pub async fn follow(&self, hub: &StateHub, permissions: &Permissions) {
        let mut stream = match self.proxy.receive_changed().await {
            Ok(s) => s,
            Err(err) => {
                tracing::warn!("permissions: cannot follow the permission store ({err})");
                return;
            }
        };
        // After subscribing, so what strata writes now is seen as it lands.
        permissions.sync_nix().await;
        while let Some(signal) = stream.next().await {
            match signal.args() {
                Ok(a) => {
                    changed(hub, a.table(), a.id());
                    if !a.deleted() {
                        let apps = a.permissions().keys().map(String::as_str);
                        permissions.resaved(a.table(), a.id(), apps).await;
                    }
                    let now = (!a.deleted()).then(|| a.permissions());
                    permissions.nix_changed(a.table(), a.id(), now).await;
                }
                Err(err) => tracing::debug!("permissions: unreadable Changed ({err})"),
            }
        }
    }
}

impl super::Store for Store {
    fn list(&self) -> BoxFuture<'_, zbus::Result<Vec<Grant>>> {
        Box::pin(self.grants())
    }

    fn set<'a>(
        &'a self,
        table: &'a str,
        id: &'a str,
        app: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>> {
        Box::pin(async move {
            self.proxy
                .set_permission(table, false, id, app, &[value])
                .await
        })
    }

    fn create<'a>(
        &'a self,
        table: &'a str,
        id: &'a str,
        app: &'a str,
        value: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>> {
        Box::pin(async move {
            self.proxy
                .set_permission(table, true, id, app, &[value])
                .await
        })
    }

    fn remove<'a>(
        &'a self,
        table: &'a str,
        id: &'a str,
        app: &'a str,
    ) -> BoxFuture<'a, zbus::Result<()>> {
        Box::pin(async move { self.proxy.delete_permission(table, id, app).await })
    }
}
