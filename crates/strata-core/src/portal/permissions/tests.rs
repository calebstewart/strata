use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use strata_ipc::codes;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{Dict, OwnedValue, Signature, StructureBuilder, Value as Variant};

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

/// Restore data as xdph 1.5.0 writes it: `(suv)`, the `v` an `a{sv}`.
fn xdph(backend: &str, pairs: Vec<(&str, Variant<'static>)>) -> Variant<'static> {
    let mut d = Dict::new(&Signature::Str, &Signature::Variant);
    for (k, v) in pairs {
        d.add(k.to_owned(), v).unwrap();
    }
    StructureBuilder::new()
        .add_field(backend.to_owned())
        .add_field(3u32)
        .add_field(Variant::from(d))
        .build()
        .unwrap()
        .into()
}

fn window_token() -> Variant<'static> {
    xdph(
        "hyprland",
        vec![
            ("windowHandle", Variant::from(42u64)),
            ("windowClass", Variant::from("firefox")),
            ("timeIssued", Variant::from(1_700_000_000u64)),
            ("token", Variant::from("todo")),
            ("withCursor", Variant::from(2u32)),
        ],
    )
}

/// The data the frontend stored with an id: restore data for the seeded
/// window share, a placeholder elsewhere.
fn data(table: &str, id: &str) -> OwnedValue {
    if (table, id) == ("screencast", "token") {
        OwnedValue::try_from(window_token()).unwrap()
    } else if table == crate::tiles::TABLE || table == crate::commands::TABLE {
        let mut d = Dict::new(&Signature::Str, &Signature::Variant);
        d.add("label".to_owned(), Variant::from("Backup")).unwrap();
        OwnedValue::try_from(Variant::from(d)).unwrap()
    } else {
        nothing()
    }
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
        Ok((apps.clone(), data(table, id)))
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
            if create {
                tables
                    .entry(table.to_owned())
                    .or_default()
                    .entry(id.to_owned())
                    .or_default();
            }
            let Some(entry) = tables.get_mut(table).and_then(|t| t.get_mut(id)) else {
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
    // Restore tokens: one whose data says what it shares, one whose
    // doesn't.
    put("screencast", "token", "org.mozilla.firefox", &["yes"]);
    put("remote-desktop", "rd-token", "com.example.Remote", &["yes"]);
    t
}

struct Fixture {
    _dir: tempfile::TempDir,
    _bus: tokio::process::Child,
    server: zbus::Connection,
    tables: Arc<Mutex<Tables>>,
    hub: Arc<StateHub>,
    permissions: Arc<Permissions>,
}

async fn fixture() -> Option<Fixture> {
    fixture_with(Vec::new(), None).await
}

/// A fixture whose Nix grants and ledger are set before the store is
/// followed, as strata-core does.
async fn fixture_with(nix: Vec<NixGrant>, ledger: Option<PathBuf>) -> Option<Fixture> {
    fixture_seeded(seeded(), nix, ledger).await
}

async fn fixture_seeded(
    seed: Tables,
    nix: Vec<NixGrant>,
    ledger: Option<PathBuf>,
) -> Option<Fixture> {
    let Some((dir, bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return None;
    };
    let tables = Arc::new(Mutex::new(seed));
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
    let permissions = Permissions::new(sandboxes());
    permissions.set_nix(nix, ledger);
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
        server,
        tables,
        hub,
        permissions,
    })
}

#[tokio::test]
async fn lists_the_known_tables_unidentified_apps_last() {
    let Some(f) = fixture().await else { return };
    let list = f.permissions.list().await.unwrap();
    assert_eq!(
        list,
        json!({ "grants": [
            { "name": "remote-desktop/rd-token", "table": "remote-desktop", "id": "rd-token", "app": "com.example.Remote",
              "values": ["yes"], "settable": false, "ask": false, "sandbox": "unknown" },
            { "name": "location", "table": "location", "id": "location", "app": "org.gnome.Maps",
              "values": ["EXACT", "1700000000"], "settable": false, "ask": false, "sandbox": "yes" },
            { "name": "camera", "table": "devices", "id": "camera", "app": "org.mozilla.firefox",
              "values": ["yes"], "settable": true, "ask": true, "sandbox": "yes" },
            { "name": "screen-share/token", "table": "screencast", "id": "token", "app": "org.mozilla.firefox",
              "values": ["yes"], "settable": false, "ask": false, "sandbox": "yes",
              "detail": { "kind": "window", "name": "firefox" } },
            { "name": "notifications", "table": "notifications", "id": "notification", "app": "org.signal.Signal",
              "values": ["yes"], "settable": true, "ask": false, "sandbox": "no" },
            { "name": "camera", "table": "devices", "id": "camera", "app": "",
              "values": ["ask"], "settable": true, "ask": true, "sandbox": "no" },
        ]})
    );
}

#[tokio::test]
async fn external_tiles_are_listed_with_their_labels_and_nix_ones_fixed() {
    let Some(f) = fixture().await else { return };
    {
        let mut t = f.tables.lock().unwrap();
        let table = t.entry(crate::tiles::TABLE.into()).or_default();
        for (id, app, v) in [
            (
                "org.gnome.World.PikaBackup/run",
                "org.gnome.World.PikaBackup",
                "yes",
            ),
            (
                "org.syncthing.Syncthing/sync",
                "org.syncthing.Syncthing",
                "no",
            ),
        ] {
            table
                .entry(id.into())
                .or_default()
                .insert(app.into(), vec![v.into()]);
        }
    }
    f.permissions.set_nix(
        nix_grants(
            &[],
            &BTreeMap::from([
                ("org.syncthing.Syncthing/sync".to_owned(), true),
                ("org.example.Fan/speed".to_owned(), true),
                ("org.example.Fan/off".to_owned(), false),
            ]),
        ),
        None,
    );
    let list = f.permissions.list().await.unwrap();
    let tiles: Vec<&serde_json::Value> = list["grants"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| g["table"] == crate::tiles::TABLE)
        .collect();
    assert_eq!(
        tiles,
        [
            &json!({ "name": "tile/off", "table": "strata-tiles", "id": "org.example.Fan/off",
                     "app": "org.example.Fan", "values": ["no"], "settable": false,
                     "ask": false, "sandbox": "yes", "nix": true }),
            &json!({ "name": "tile/speed", "table": "strata-tiles", "id": "org.example.Fan/speed",
                     "app": "org.example.Fan", "values": ["yes"], "settable": false,
                     "ask": false, "sandbox": "yes", "nix": true }),
            &json!({ "name": "tile/run", "table": "strata-tiles", "id": "org.gnome.World.PikaBackup/run",
                     "app": "org.gnome.World.PikaBackup", "values": ["yes"],
                     "settable": true, "ask": false, "sandbox": "yes", "label": "Backup" }),
            // Named in Nix: in place of what the store says, label kept.
            &json!({ "name": "tile/sync", "table": "strata-tiles", "id": "org.syncthing.Syncthing/sync",
                     "app": "org.syncthing.Syncthing", "values": ["yes"],
                     "settable": false, "ask": false, "sandbox": "yes", "label": "Backup", "nix": true }),
        ]
    );
    // A Nix tile is held in memory: strata wrote nothing for it.
    assert!(!f.tables.lock().unwrap()[crate::tiles::TABLE].contains_key("org.example.Fan/off"));
    assert!(!f.tables.lock().unwrap()[crate::tiles::TABLE].contains_key("org.example.Fan/speed"));
    // A Nix tile is fixed: nothing to set.
    assert_eq!(
        f.permissions
            .set(
                crate::tiles::TABLE,
                "org.example.Fan/speed",
                "org.example.Fan",
                "no"
            )
            .await
            .unwrap_err()
            .code,
        codes::INVALID_PARAMS
    );
    // A stored one can be revoked.
    f.permissions
        .set(
            crate::tiles::TABLE,
            "org.gnome.World.PikaBackup/run",
            "org.gnome.World.PikaBackup",
            "no",
        )
        .await
        .unwrap();
}

#[test]
fn strata_commands_is_listed_and_settable() {
    assert_eq!(
        known(crate::commands::TABLE),
        Some(Table {
            name: "strata-commands",
            tristate: true,
            ask: false,
            names: Names::App("commands"),
        })
    );
}

#[test]
fn short_names() {
    let short = |table, id| known(table).unwrap().short(id, "org.example.App");
    for (table, id, name) in [
        ("devices", "camera", Some("camera")),
        // The palette has no name for it either.
        ("devices", "speakers", None),
        ("notifications", "notification", Some("notifications")),
        ("usb", "usb", Some("usb")),
        ("usb", "1d6b:0002", Some("usb/1d6b:0002")),
        (
            "screencast",
            "3f2a91c0-5b1e-4c55-9d55-1f2e3d4c5b6a",
            Some("screen-share/3f2a91c0"),
        ),
        ("input-capture", "é", Some("input-capture/é")),
        ("strata-tiles", "org.example.App/mug", Some("tile/mug")),
        ("strata-tiles", "org.example.Application/mug", None),
        ("strata-commands", "org.example.App", Some("commands")),
        ("strata-commands", "org.example.Other", None),
        ("strata-attention", "urgent", Some("attention")),
        ("strata-projects", "projects", Some("projects")),
        ("strata-share", "share", Some("share-targets")),
    ] {
        assert_eq!(short(table, id).as_deref(), name, "{table}/{id}");
    }
}

/// `strata permissions` takes the part of a name before its `/` as every
/// entry of that kind, so no two tables may share one.
#[test]
fn no_two_tables_share_a_name() {
    let mut names: Vec<&str> = TABLES
        .iter()
        .map(|t| match t.names {
            Names::One(_, n)
            | Names::App(n)
            | Names::AppPart(n)
            | Names::Each(n)
            | Names::Token(n) => n,
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), TABLES.len());
}

#[tokio::test]
async fn external_commands_are_listed_with_the_apps_name() {
    let Some(f) = fixture().await else { return };
    {
        let mut t = f.tables.lock().unwrap();
        t.entry(crate::commands::TABLE.into())
            .or_default()
            .entry("org.example.Backup".into())
            .or_default()
            .insert("org.example.Backup".into(), vec!["yes".into()]);
    }
    let list = f.permissions.list().await.unwrap();
    let ours: Vec<&serde_json::Value> = list["grants"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| g["table"] == crate::commands::TABLE)
        .collect();
    assert_eq!(
        ours,
        [
            &json!({ "name": "commands", "table": "strata-commands", "id": "org.example.Backup",
                  "app": "org.example.Backup", "values": ["yes"],
                  "settable": true, "ask": false, "sandbox": "yes", "label": "Backup" })
        ]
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
async fn revoking_a_restore_token_deletes_it_and_announces_it() {
    let Some(f) = fixture().await else { return };
    let mut events = f.hub.events();
    tokio::time::sleep(Duration::from_millis(50)).await;
    f.permissions
        .remove("screencast", "token", "org.mozilla.firefox")
        .await
        .unwrap();
    assert!(f.tables.lock().unwrap()["screencast"]["token"].is_empty());
    let e = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("no event")
        .unwrap();
    assert_eq!(e.method, "permissions.changed");
    assert_eq!(e.params, json!({ "table": "screencast", "id": "token" }));
    // Gone: a stale row is refused rather than recreated.
    assert_eq!(
        f.permissions
            .remove("screencast", "token", "org.mozilla.firefox")
            .await
            .unwrap_err()
            .code,
        codes::NOT_FOUND
    );
}

/// Saves `app`'s `["yes"]` under `table/id` as the frontend does, and says
/// so in `Changed`.
async fn save(f: &Fixture, table: &str, id: &str, app: &str) {
    let apps = {
        let mut tables = f.tables.lock().unwrap();
        let entry = tables
            .entry(table.into())
            .or_default()
            .entry(id.into())
            .or_default();
        entry.insert(app.into(), vec!["yes".into()]);
        entry.clone()
    };
    let iface = f
        .server
        .object_server()
        .interface::<_, Fake>(PATH)
        .await
        .unwrap();
    Fake::changed(iface.signal_emitter(), table, id, false, nothing(), apps)
        .await
        .unwrap();
}

async fn has(f: &Fixture, table: &str, id: &str, app: &str) -> bool {
    f.tables.lock().unwrap()[table][id].contains_key(app)
}

#[tokio::test]
async fn a_revoked_screen_share_saved_back_as_it_ends_is_revoked_again() {
    let Some(f) = fixture().await else { return };
    let mut events = f.hub.events();
    tokio::time::sleep(Duration::from_millis(50)).await;
    f.permissions
        .remove("screencast", "token", "org.mozilla.firefox")
        .await
        .unwrap();
    // The share that was running ends: the frontend saves its token again.
    save(&f, "screencast", "token", "org.mozilla.firefox").await;
    let mut gone = false;
    for _ in 0..200 {
        if !has(&f, "screencast", "token", "org.mozilla.firefox").await {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // The delete, the save, the delete again: each announced.
    for _ in 0..3 {
        let e = tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("no event")
            .unwrap();
        assert_eq!(e.params, json!({ "table": "screencast", "id": "token" }));
    }
    assert!(gone, "the token was saved back and left");
    assert!(!has(&f, "screencast", "token", "org.mozilla.firefox").await);

    // Remote desktop saves nothing on close: a token it saves is the app's
    // new answer, not one to revoke. Neither is a token never revoked.
    f.permissions
        .remove("remote-desktop", "rd-token", "com.example.Remote")
        .await
        .unwrap();
    save(&f, "remote-desktop", "rd-token", "com.example.Remote").await;
    save(&f, "screencast", "other", "org.mozilla.firefox").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(has(&f, "remote-desktop", "rd-token", "com.example.Remote").await);
    assert!(has(&f, "screencast", "other", "org.mozilla.firefox").await);
}

#[test]
fn restore_data_says_what_was_shared() {
    let d = |v: Variant<'_>| detail(&v).map(|d| (d.kind, d.name));
    assert_eq!(d(window_token()), Some(("window", "firefox".into())));
    // The frontend stores it inside a `v`.
    assert_eq!(
        d(Variant::Value(Box::new(window_token()))),
        Some(("window", "firefox".into()))
    );
    assert_eq!(
        d(xdph("hyprland", vec![("output", Variant::from("DP-1"))])),
        Some(("screen", "DP-1".into()))
    );
    let geometry = StructureBuilder::new()
        .add_field(0u32)
        .add_field(0u32)
        .add_field(640u32)
        .add_field(480u32)
        .build()
        .unwrap();
    assert_eq!(
        d(xdph(
            "hyprland",
            vec![
                ("output", Variant::from("DP-1")),
                ("geometry", Variant::from(geometry)),
            ]
        )),
        Some(("region", "DP-1".into()))
    );
    // A window with no class.
    assert_eq!(
        d(xdph(
            "hyprland",
            vec![
                ("windowHandle", Variant::from(42u64)),
                ("windowClass", Variant::from("")),
            ]
        )),
        Some(("window", String::new()))
    );
    assert_eq!(
        d(xdph("hyprland", vec![("workspace", Variant::from("3"))])),
        Some(("workspace", "3".into()))
    );
    // Another backend's data, none, or nothing named: no detail.
    assert_eq!(
        d(xdph("gnome", vec![("output", Variant::from("DP-1"))])),
        None
    );
    assert_eq!(d(Variant::from(0u8)), None);
    assert_eq!(d(xdph("hyprland", vec![])), None);
}

#[test]
fn the_seeded_token_is_shaped_as_the_frontend_stores_it() {
    assert_eq!(window_token().value_signature().to_string(), "(suv)");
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
    // A restore token can only be revoked.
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
    changed(&hub, "desktop-used-apps", "text/plain");
    changed(&hub, "input-capture", "token");
    let e = events.recv().await.unwrap();
    assert_eq!(e.params, json!({ "table": "input-capture", "id": "token" }));
}

#[tokio::test]
async fn without_a_bus_the_methods_say_so() {
    let p = Permissions::new(sandboxes());
    assert_eq!(p.list().await.unwrap_err().code, codes::INTERNAL_ERROR);
}

/// Which of the fixtures' apps are sandboxed: not by what this machine has
/// installed.
fn sandboxes() -> sandbox::SandboxOf {
    Arc::new(|app| match app {
        "" | "org.signal.Signal" => Sandbox::No,
        "com.example.Remote" => Sandbox::Unknown,
        _ => Sandbox::Yes,
    })
}

fn grant(table: &str, id: &str, app: &str, v: &[&str]) -> NixGrant {
    NixGrant {
        table: table.into(),
        id: id.into(),
        app: app.into(),
        values: v.iter().map(|s| s.to_string()).collect(),
    }
}

fn stored(table: &'static str, id: &str, app: &str, v: &[&str]) -> Grant {
    Grant {
        table,
        id: id.into(),
        app: app.into(),
        values: v.iter().map(|s| s.to_string()).collect(),
        detail: None,
        label: None,
        nix: false,
    }
}

/// Polls up to two seconds for `app`'s value under `table/id` to be `want`.
async fn becomes(f: &Fixture, table: &str, id: &str, app: &str, want: &[&str]) -> bool {
    let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
    for _ in 0..200 {
        let now = f
            .tables
            .lock()
            .unwrap()
            .get(table)
            .and_then(|t| t.get(id))
            .and_then(|t| t.get(app))
            .cloned();
        if now.as_ref() == Some(&want) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

fn ledger_of(path: &std::path::Path) -> Vec<NixGrant> {
    let bytes = std::fs::read(path).unwrap();
    serde_json::from_slice::<Ledger>(&bytes).unwrap().written
}

/// Waits for the ledger file to hold `want`.
async fn ledger_becomes(path: &std::path::Path, want: &[NixGrant]) -> bool {
    for _ in 0..200 {
        if path.exists() && ledger_of(path) == want {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

#[tokio::test]
async fn nix_grants_are_written_at_start_and_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/nix-permissions.json");
    let new_camera = grant("devices", "camera", "com.example.App", &["no"]);
    let same = grant("devices", "camera", "org.mozilla.firefox", &["yes"]);
    // A table the store has none of yet.
    let new_table = grant("gamemode", "gamemode", "com.example.App", &["yes"]);
    let Some(f) = fixture_with(
        vec![new_camera.clone(), same, new_table.clone()],
        Some(path.clone()),
    )
    .await
    else {
        return;
    };
    assert!(becomes(&f, "devices", "camera", "com.example.App", &["no"]).await);
    assert!(becomes(&f, "gamemode", "gamemode", "com.example.App", &["yes"]).await);
    // Already as Nix says: untouched, and not strata's to delete later.
    assert_eq!(
        f.tables.lock().unwrap()["devices"]["camera"]["org.mozilla.firefox"],
        vec!["yes"]
    );
    assert!(ledger_becomes(&path, &[new_camera, new_table]).await);
}

#[tokio::test]
async fn a_changed_nix_grant_is_written_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nix-permissions.json");
    let Some(f) = fixture_with(
        vec![grant("devices", "camera", "com.example.App", &["no"])],
        Some(path),
    )
    .await
    else {
        return;
    };
    assert!(becomes(&f, "devices", "camera", "com.example.App", &["no"]).await);
    // The portal (or flatpak permission-set) says yes.
    save(&f, "devices", "camera", "com.example.App").await;
    assert!(becomes(&f, "devices", "camera", "com.example.App", &["no"]).await);
    // The app's entry is deleted.
    f.tables
        .lock()
        .unwrap()
        .get_mut("devices")
        .unwrap()
        .get_mut("camera")
        .unwrap()
        .remove("com.example.App");
    let iface = f
        .server
        .object_server()
        .interface::<_, Fake>(PATH)
        .await
        .unwrap();
    let apps = f.tables.lock().unwrap()["devices"]["camera"].clone();
    Fake::changed(
        iface.signal_emitter(),
        "devices",
        "camera",
        false,
        nothing(),
        apps,
    )
    .await
    .unwrap();
    assert!(becomes(&f, "devices", "camera", "com.example.App", &["no"]).await);
    // The whole id is deleted.
    f.tables
        .lock()
        .unwrap()
        .get_mut("devices")
        .unwrap()
        .remove("camera");
    Fake::changed(
        iface.signal_emitter(),
        "devices",
        "camera",
        true,
        nothing(),
        HashMap::new(),
    )
    .await
    .unwrap();
    assert!(becomes(&f, "devices", "camera", "com.example.App", &["no"]).await);
}

#[tokio::test]
async fn a_written_back_grant_is_recorded_so_dropping_it_deletes_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nix-permissions.json");
    // The store already holds what Nix says, so start-up records nothing.
    let same = grant("devices", "camera", "org.mozilla.firefox", &["yes"]);
    let Some(f) = fixture_with(vec![same.clone()], Some(path.clone())).await else {
        return;
    };
    assert!(ledger_becomes(&path, &[]).await);
    // Someone changes it; strata writes Nix's answer back and records it.
    let apps = {
        let mut tables = f.tables.lock().unwrap();
        let camera = tables
            .get_mut("devices")
            .unwrap()
            .get_mut("camera")
            .unwrap();
        camera.insert("org.mozilla.firefox".into(), vec!["no".into()]);
        camera.clone()
    };
    let iface = f
        .server
        .object_server()
        .interface::<_, Fake>(PATH)
        .await
        .unwrap();
    Fake::changed(
        iface.signal_emitter(),
        "devices",
        "camera",
        false,
        nothing(),
        apps,
    )
    .await
    .unwrap();
    assert!(ledger_becomes(&path, &[same]).await);
    assert!(becomes(&f, "devices", "camera", "org.mozilla.firefox", &["yes"]).await);
}

#[tokio::test]
async fn an_entry_dropped_from_nix_is_deleted_if_unchanged() {
    let entry = grant("devices", "camera", "com.example.App", &["no"]);
    for (stored_value, deleted) in [("no", true), ("yes", false)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nix-permissions.json");
        crate::portal::inhibit::recover::save(
            &path,
            &Ledger {
                written: vec![entry.clone()],
            },
        )
        .unwrap();
        let mut seed = seeded();
        seed.get_mut("devices")
            .unwrap()
            .get_mut("camera")
            .unwrap()
            .insert("com.example.App".into(), vec![stored_value.into()]);
        let Some(f) = fixture_seeded(seed, Vec::new(), Some(path.clone())).await else {
            return;
        };
        assert!(ledger_becomes(&path, &[]).await);
        let there = f.tables.lock().unwrap()["devices"]["camera"].contains_key("com.example.App");
        assert_eq!(there, !deleted, "stored {stored_value}");
        // Only that app's entry.
        assert!(f.tables.lock().unwrap()["devices"]["camera"].contains_key("org.mozilla.firefox"));
    }
}

/// An ordinary restart: the store already holds what Nix says, so nothing is
/// written, but the ledger must keep the entry strata wrote at an earlier
/// start. Otherwise dropping it from Nix later would never delete it.
#[tokio::test]
async fn the_ledger_survives_a_restart_that_writes_nothing() {
    let entry = grant("devices", "camera", "com.example.App", &["no"]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nix-permissions.json");
    crate::portal::inhibit::recover::save(
        &path,
        &Ledger {
            written: vec![entry.clone()],
        },
    )
    .unwrap();
    let stored = || {
        let mut seed = seeded();
        seed.get_mut("devices")
            .unwrap()
            .get_mut("camera")
            .unwrap()
            .insert("com.example.App".into(), vec!["no".into()]);
        seed
    };
    // Start 2: still in Nix, the store already matches.
    let Some(f) = fixture_seeded(stored(), vec![entry.clone()], Some(path.clone())).await else {
        return;
    };
    assert!(becomes(&f, "devices", "camera", "com.example.App", &["no"]).await);
    // Give the start-up sync time to have saved, then check it kept the entry.
    assert!(ledger_becomes(&path, std::slice::from_ref(&entry)).await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(ledger_of(&path), std::slice::from_ref(&entry));
    drop(f);
    // Start 3: dropped from Nix, so the entry is deleted from the store.
    let Some(f) = fixture_seeded(stored(), Vec::new(), Some(path.clone())).await else {
        return;
    };
    assert!(ledger_becomes(&path, &[]).await);
    assert!(!f.tables.lock().unwrap()["devices"]["camera"].contains_key("com.example.App"));
}

#[tokio::test]
async fn nix_grants_are_listed_fixed_and_refused() {
    let Some(f) = fixture_with(
        vec![grant("devices", "camera", "org.mozilla.firefox", &["no"])],
        None,
    )
    .await
    else {
        return;
    };
    assert!(becomes(&f, "devices", "camera", "org.mozilla.firefox", &["no"]).await);
    let list = f.permissions.list().await.unwrap();
    let firefox: Vec<&serde_json::Value> = list["grants"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| g["table"] == "devices" && g["app"] == "org.mozilla.firefox")
        .collect();
    assert_eq!(
        firefox,
        [
            &json!({ "name": "camera", "table": "devices", "id": "camera", "app": "org.mozilla.firefox",
                  "values": ["no"], "settable": false, "ask": true, "sandbox": "yes", "nix": true })
        ]
    );
    let p = &f.permissions;
    assert_eq!(
        p.set("devices", "camera", "org.mozilla.firefox", "ask")
            .await
            .unwrap_err()
            .code,
        codes::INVALID_PARAMS
    );
    assert_eq!(
        p.remove("devices", "camera", "org.mozilla.firefox")
            .await
            .unwrap_err()
            .code,
        codes::INVALID_PARAMS
    );
    assert_eq!(
        f.tables.lock().unwrap()["devices"]["camera"]["org.mozilla.firefox"],
        vec!["no"]
    );
}

#[test]
fn reconcile_writes_differences_and_deletes_only_unchanged_drops() {
    let cam = |app: &str, v: &[&str]| grant("devices", "camera", app, v);
    let held = |app: &str, v: &[&str]| stored("devices", "camera", app, v);
    let r = reconcile(
        &[
            cam("missing", &["no"]),
            cam("differs", &["no"]),
            cam("matches", &["no"]),
            grant(crate::tiles::TABLE, "a.b/c", "a.b", &["yes"]),
            grant(crate::commands::TABLE, "a.b", "a.b", &["yes"]),
        ],
        &[
            cam("same", &["no"]),
            cam("changed", &["no"]),
            cam("absent", &["no"]),
            cam("matches", &["no"]),
            grant(crate::tiles::TABLE, "x.y/z", "x.y", &["yes"]),
            grant(crate::commands::TABLE, "x.y", "x.y", &["yes"]),
        ],
        &[
            held("differs", &["yes"]),
            held("matches", &["no"]),
            held("same", &["no"]),
            held("changed", &["yes"]),
            stored(crate::tiles::TABLE, "x.y/z", "x.y", &["yes"]),
            stored(crate::commands::TABLE, "x.y", "x.y", &["yes"]),
        ],
    );
    assert_eq!(
        r,
        Reconcile {
            writes: vec![cam("missing", &["no"]), cam("differs", &["no"])],
            deletes: vec![cam("same", &["no"])],
        }
    );
}

#[test]
fn nix_grants_validate_and_merge() {
    let p = |table: &str, id: &str, app: &str, v: &[&str]| crate::config::PermissionConfig {
        table: table.into(),
        id: id.into(),
        app: app.into(),
        values: v.iter().map(|s| s.to_string()).collect(),
    };
    let tiles = BTreeMap::from([
        ("a.b/on".to_owned(), true),
        ("a.b/off".to_owned(), false),
        ("nope".to_owned(), true),
    ]);
    let got = nix_grants(
        &[
            p("location", "location", "com.example.App", &["yes"]),
            p("usb", "usb", "com.example.App", &["yes"]),
            p("documents", "d", "com.example.App", &["yes"]),
            p("devices", "camera", "", &["no"]),
            p("devices", "camera", "a b", &["no"]),
            // Bad values, each under a key no later entry reuses.
            p("devices", "camera", "bad.Ask", &["ask"]),
            p("devices", "camera", "bad.Both", &["yes", "no"]),
            p("devices", "camera", "bad.None", &[]),
            p("devices", "camera", "com.example.App", &["yes"]),
            p("devices", "camera", "com.example.App", &["no"]),
            // Tiles come from the map alone.
            p(crate::tiles::TABLE, "c.d/e", "c.d", &["yes"]),
            // Commands: the id is the app.
            p(crate::commands::TABLE, "c.d", "c.d", &["yes"]),
            p(crate::commands::TABLE, "c.d/x", "c.d", &["no"]),
            // Badges' urgent pulse: the one id.
            p(
                crate::badges::TABLE,
                crate::badges::URGENT_ID,
                "e.f",
                &["yes"],
            ),
            p(crate::badges::TABLE, "other", "e.f", &["yes"]),
            // Projects1: the one id.
            p(
                crate::project::bus::TABLE,
                crate::project::bus::GRANT_ID,
                "g.h",
                &["no"],
            ),
            p(crate::project::bus::TABLE, "g.h", "g.h", &["yes"]),
            // Share1: the one id.
            p(
                crate::sendto::TABLE,
                crate::sendto::GRANT_ID,
                "i.j",
                &["yes"],
            ),
            p(crate::sendto::TABLE, "i.j", "i.j", &["yes"]),
        ],
        &tiles,
    );
    assert_eq!(
        got,
        vec![
            grant(crate::tiles::TABLE, "a.b/off", "a.b", &["no"]),
            grant(crate::tiles::TABLE, "a.b/on", "a.b", &["yes"]),
            grant("devices", "camera", "com.example.App", &["no"]),
            grant(crate::commands::TABLE, "c.d", "c.d", &["yes"]),
            grant(
                crate::badges::TABLE,
                crate::badges::URGENT_ID,
                "e.f",
                &["yes"]
            ),
            grant(
                crate::project::bus::TABLE,
                crate::project::bus::GRANT_ID,
                "g.h",
                &["no"]
            ),
            grant(
                crate::sendto::TABLE,
                crate::sendto::GRANT_ID,
                "i.j",
                &["yes"]
            ),
        ]
    );
}

#[tokio::test]
async fn nix_command_grants_are_held_in_memory() {
    let app = "org.example.Backup";
    let Some(f) = fixture().await else { return };
    f.permissions
        .set_nix(vec![grant(crate::commands::TABLE, app, app, &["no"])], None);
    f.permissions.sync_nix().await;
    assert!(!f
        .tables
        .lock()
        .unwrap()
        .get(crate::commands::TABLE)
        .is_some_and(|t| t.contains_key(app)));
    let list = f.permissions.list().await.unwrap();
    let ours: Vec<&serde_json::Value> = list["grants"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| g["table"] == crate::commands::TABLE && g["id"] == app)
        .collect();
    assert_eq!(
        ours,
        [
            &json!({ "name": "commands", "table": "strata-commands", "id": app, "app": app,
                  "values": ["no"], "settable": false, "ask": false, "sandbox": "yes", "nix": true })
        ]
    );
    let p = &f.permissions;
    assert_eq!(
        p.set(crate::commands::TABLE, app, app, "no")
            .await
            .unwrap_err()
            .code,
        codes::INVALID_PARAMS
    );
    assert_eq!(
        p.remove(crate::commands::TABLE, app, app)
            .await
            .unwrap_err()
            .code,
        codes::INVALID_PARAMS
    );
}

#[test]
fn labels_are_clipped_by_table() {
    let s = "n".repeat(40);
    let mut d = Dict::new(&Signature::Str, &Signature::Variant);
    d.add("label".to_owned(), Variant::from(s.as_str()))
        .unwrap();
    let v = Variant::from(d);
    assert_eq!(label(crate::commands::TABLE, &v), Some(s.clone()));
    assert_eq!(
        label(crate::tiles::TABLE, &v),
        Some(crate::extapp::clip(&s, crate::tiles::LABEL_MAX))
    );
}

/// Permissions1's answer to a portal's question (#578): the app's value and
/// nothing else, since the id's data is the portal's.
#[tokio::test]
async fn a_portals_answer_leaves_the_ids_data_alone() {
    use crate::extapp::Grants;
    let Some(f) = fixture().await else { return };
    let proxy = dbus::PermissionStoreProxy::new(&f.server).await.unwrap();
    let app = "org.example.App";
    // The fake has no SetValue, so writing the data would fail.
    let portal = crate::extapp::Store::portal(proxy.clone(), "devices");
    portal.answer("camera", app, false, "").await.unwrap();
    assert_eq!(
        portal.lookup("camera", app).await.unwrap(),
        Some(vec!["no".to_owned()])
    );
    let own = crate::extapp::Store::new(proxy, "strata-share");
    assert!(own.answer("share", app, true, "").await.is_err());
    let tables = f.tables.lock().unwrap();
    let camera = &tables["devices"]["camera"];
    assert_eq!(camera["org.mozilla.firefox"], ["yes"]);
    assert_eq!(camera[""], ["ask"]);
}
