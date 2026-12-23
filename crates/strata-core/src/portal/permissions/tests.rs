use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use strata_ipc::codes;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Value as Variant};

use super::*;
use crate::notifications::tests::{connect, private_bus};

const NAME: &str = "org.freedesktop.impl.portal.PermissionStore";
const PATH: &str = "/org/freedesktop/impl/portal/PermissionStore";

type Tables = HashMap<String, HashMap<String, HashMap<String, Vec<String>>>>;

/// xdg-permission-store as far as strata uses it.
struct Fake(Arc<Mutex<Tables>>);

fn nothing() -> OwnedValue {
    OwnedValue::try_from(Variant::from(0u8)).unwrap()
}

#[zbus::interface(name = "org.freedesktop.impl.portal.PermissionStore")]
impl Fake {
    fn list(&self, table: &str) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .get(table)
            .map(|t| t.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn lookup(
        &self,
        table: &str,
        id: &str,
    ) -> zbus::fdo::Result<(HashMap<String, Vec<String>>, OwnedValue)> {
        let tables = self.0.lock().unwrap();
        let apps = tables
            .get(table)
            .and_then(|t| t.get(id))
            .ok_or_else(|| zbus::fdo::Error::Failed("No entry".into()))?;
        Ok((apps.clone(), nothing()))
    }

    async fn set_permission(
        &self,
        table: &str,
        create: bool,
        id: &str,
        app: &str,
        permissions: Vec<String>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        let apps = {
            let mut tables = self.0.lock().unwrap();
            let Some(entry) = tables.get_mut(table).and_then(|t| t.get_mut(id)) else {
                assert!(!create, "strata creates nothing");
                return Err(zbus::fdo::Error::Failed("No entry".into()));
            };
            entry.insert(app.to_owned(), permissions);
            entry.clone()
        };
        Self::changed(&emitter, table, id, false, nothing(), apps)
            .await
            .map_err(Into::into)
    }

    async fn delete_permission(
        &self,
        table: &str,
        id: &str,
        app: &str,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        let apps = {
            let mut tables = self.0.lock().unwrap();
            let entry = tables
                .get_mut(table)
                .and_then(|t| t.get_mut(id))
                .ok_or_else(|| zbus::fdo::Error::Failed("No entry".into()))?;
            entry.remove(app);
            entry.clone()
        };
        Self::changed(&emitter, table, id, false, nothing(), apps)
            .await
            .map_err(Into::into)
    }

    #[zbus(signal)]
    async fn changed(
        emitter: &SignalEmitter<'_>,
        table: &str,
        id: &str,
        deleted: bool,
        data: OwnedValue,
        permissions: HashMap<String, Vec<String>>,
    ) -> zbus::Result<()>;
}

fn seeded() -> Tables {
    let mut t: Tables = HashMap::new();
    let mut put = |table: &str, id: &str, app: &str, values: &[&str]| {
        t.entry(table.into())
            .or_default()
            .entry(id.into())
            .or_default()
            .insert(app.into(), values.iter().map(|v| v.to_string()).collect());
    };
    put("devices", "camera", "org.mozilla.firefox", &["yes"]);
    put("devices", "camera", "", &["ask"]);
    put(
        "notifications",
        "notification",
        "org.signal.Signal",
        &["yes"],
    );
    put(
        "location",
        "location",
        "org.gnome.Maps",
        &["EXACT", "1700000000"],
    );
    // Not a table strata lists: never shown, never touched.
    put("documents", "abc123", "org.mozilla.firefox", &["read"]);
    put("screencast", "token", "org.mozilla.firefox", &["yes"]);
    t
}

struct Fixture {
    _dir: tempfile::TempDir,
    _bus: tokio::process::Child,
    _server: zbus::Connection,
    tables: Arc<Mutex<Tables>>,
    hub: Arc<StateHub>,
    permissions: Arc<Permissions>,
}

async fn fixture() -> Option<Fixture> {
    let Some((dir, bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return None;
    };
    let tables = Arc::new(Mutex::new(seeded()));
    let server = zbus::connection::Builder::address(address.as_str())
        .unwrap()
        .name(NAME)
        .unwrap()
        .serve_at(PATH, Fake(tables.clone()))
        .unwrap()
        .build()
        .await
        .unwrap();
    let hub = Arc::new(StateHub::new());
    let permissions = Permissions::new();
    let client = connect(&address).await;
    tokio::spawn(follow(permissions.clone(), hub.clone(), client));
    for _ in 0..200 {
        if permissions.store.get().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Some(Fixture {
        _dir: dir,
        _bus: bus,
        _server: server,
        tables,
        hub,
        permissions,
    })
}

#[tokio::test]
async fn lists_the_known_tables_unsandboxed_apps_last() {
    let Some(f) = fixture().await else { return };
    let list = f.permissions.list().await.unwrap();
    assert_eq!(
        list,
        json!({ "grants": [
            { "table": "location", "id": "location", "app": "org.gnome.Maps",
              "values": ["EXACT", "1700000000"], "settable": false, "ask": false },
            { "table": "devices", "id": "camera", "app": "org.mozilla.firefox",
              "values": ["yes"], "settable": true, "ask": true },
            { "table": "notifications", "id": "notification", "app": "org.signal.Signal",
              "values": ["yes"], "settable": true, "ask": false },
            { "table": "devices", "id": "camera", "app": "",
              "values": ["ask"], "settable": true, "ask": true },
        ]})
    );
}

#[tokio::test]
async fn revoking_deletes_the_apps_entry_and_announces_it() {
    let Some(f) = fixture().await else { return };
    let mut events = f.hub.events();
    // The subscription is made as `follow` starts: give it a moment.
    tokio::time::sleep(Duration::from_millis(50)).await;
    f.permissions
        .remove("devices", "camera", "org.mozilla.firefox")
        .await
        .unwrap();
    {
        let tables = f.tables.lock().unwrap();
        let camera = &tables["devices"]["camera"];
        assert!(!camera.contains_key("org.mozilla.firefox"));
        assert!(camera.contains_key(""), "only that app's");
    }
    let e = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("no event")
        .unwrap();
    assert_eq!(e.method, "permissions.changed");
    assert_eq!(e.params, json!({ "table": "devices", "id": "camera" }));
}

#[tokio::test]
async fn deny_and_ask_set_the_value() {
    let Some(f) = fixture().await else { return };
    f.permissions
        .set("devices", "camera", "org.mozilla.firefox", "no")
        .await
        .unwrap();
    assert_eq!(
        f.tables.lock().unwrap()["devices"]["camera"]["org.mozilla.firefox"],
        vec!["no"]
    );
    f.permissions
        .set("devices", "camera", "org.mozilla.firefox", "ask")
        .await
        .unwrap();
    assert_eq!(
        f.tables.lock().unwrap()["devices"]["camera"]["org.mozilla.firefox"],
        vec!["ask"]
    );
}

#[tokio::test]
async fn refuses_yes_unknown_tables_ask_where_ignored_and_missing_entries() {
    let Some(f) = fixture().await else { return };
    let p = &f.permissions;
    let code = |r: Result<(), RpcError>| r.unwrap_err().code;
    assert_eq!(
        code(
            p.set("devices", "camera", "org.mozilla.firefox", "yes")
                .await
        ),
        codes::INVALID_PARAMS
    );
    assert_eq!(
        code(p.remove("documents", "abc123", "org.mozilla.firefox").await),
        codes::INVALID_PARAMS
    );
    assert_eq!(
        code(
            p.set("screencast", "token", "org.mozilla.firefox", "no")
                .await
        ),
        codes::INVALID_PARAMS
    );
    // Notifications treat ask as allowed.
    assert_eq!(
        code(
            p.set("notifications", "notification", "org.signal.Signal", "ask")
                .await
        ),
        codes::INVALID_PARAMS
    );
    // Location holds an accuracy, not yes/no.
    assert_eq!(
        code(p.set("location", "location", "org.gnome.Maps", "no").await),
        codes::INVALID_PARAMS
    );
    // A stale row creates nothing.
    assert_eq!(
        code(p.set("devices", "camera", "org.gnome.Cheese", "no").await),
        codes::NOT_FOUND
    );
    assert_eq!(
        code(p.remove("devices", "camera", "org.gnome.Cheese").await),
        codes::NOT_FOUND
    );
    let tables = f.tables.lock().unwrap();
    assert_eq!(
        tables["documents"]["abc123"]["org.mozilla.firefox"],
        vec!["read"]
    );
    assert_eq!(tables["devices"]["camera"].len(), 2);
}

#[tokio::test]
async fn changes_to_unlisted_tables_are_not_announced() {
    let hub = StateHub::new();
    let mut events = hub.events();
    changed(&hub, "documents", "abc123");
    changed(&hub, "screenshot", "screenshot");
    let e = events.recv().await.unwrap();
    assert_eq!(
        e.params,
        json!({ "table": "screenshot", "id": "screenshot" })
    );
}

#[tokio::test]
async fn without_a_bus_the_methods_say_so() {
    let p = Permissions::new();
    assert_eq!(p.list().await.unwrap_err().code, codes::INTERNAL_ERROR);
}
