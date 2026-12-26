use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Map, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedObjectPath};
use zbus::Connection;

use super::dbus::{self, child_nodes, Agent, AGENT_PATH, GEOCLUE};
use super::*;
use crate::capture::Input;
use crate::notifications::tests::{connect, private_bus};
use crate::portal::dialog::{BoxFuture, Dialogs, Placer};
use crate::store::Store;

fn part(hub: &StateHub) -> Value {
    hub.snapshot()
        .parts
        .get(PART)
        .cloned()
        .unwrap_or(Value::Null)
}

fn service(store: Option<Store>) -> (Arc<StateHub>, Arc<Location>, mpsc::UnboundedReceiver<Input>) {
    let hub = Arc::new(StateHub::new());
    let (tx, rx) = mpsc::unbounded_channel();
    let location = Location::new(hub.clone(), store, Some(tx));
    (hub, location, rx)
}

/// The last location capture was told, of all that waits.
fn told(rx: &mut mpsc::UnboundedReceiver<Input>) -> Option<Option<Vec<String>>> {
    let mut last = None;
    while let Ok(input) = rx.try_recv() {
        if let Input::Location(apps) = input {
            last = Some(apps);
        }
    }
    last
}

fn entries(list: &[(&str, &str)]) -> HashMap<String, Vec<String>> {
    list.iter()
        .map(|(app, time)| (app.to_string(), vec!["EXACT".to_owned(), time.to_string()]))
        .collect()
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

// ---- The switch and the part ----

#[test]
fn the_switch_is_on_until_set_and_kept() {
    let store = Store::open_in_memory().unwrap();
    let (hub, location, _rx) = service(Some(store.clone()));
    assert_eq!(
        part(&hub),
        json!({"installed": true, "available": false, "enabled": true, "inUse": false, "error": null})
    );
    assert_eq!(location.max_accuracy(), EXACT);
    let watch = location.watch();
    let shown = location.set(false).unwrap();
    assert_eq!(shown["enabled"], false);
    assert_eq!(location.max_accuracy(), NONE);
    assert!(watch.has_changed().unwrap());
    // Kept across a restart.
    let (hub, again, _rx) = service(Some(store));
    assert!(!again.enabled());
    assert_eq!(part(&hub)["enabled"], false);
}

#[test]
fn not_available_says_why() {
    let (hub, location, _rx) = service(None);
    location.set_status(false, Some("not whitelisted".into()));
    assert_eq!(part(&hub)["error"], "not whitelisted");
    assert_eq!(part(&hub)["installed"], true);
    location.set_missing();
    assert_eq!(part(&hub)["installed"], false);
    assert_eq!(part(&hub)["error"], "GeoClue is not installed");
    location.set_status(true, Some("ignored".into()));
    assert_eq!(part(&hub)["installed"], true);
    assert_eq!(part(&hub)["available"], true);
    assert_eq!(part(&hub)["error"], Value::Null);
}

// ---- Who reads it ----

#[test]
fn in_use_with_nobody_named_is_one_unnamed_use() {
    let (hub, location, mut rx) = service(None);
    let _ = told(&mut rx);
    location.set_in_use(true, Instant::now());
    assert_eq!(part(&hub)["inUse"], true);
    assert_eq!(told(&mut rx), Some(Some(vec![])));
    location.set_in_use(false, Instant::now());
    assert_eq!(told(&mut rx), Some(None));
}

#[test]
fn a_portal_start_names_its_app() {
    let (_hub, location, mut rx) = service(None);
    let t0 = Instant::now();
    location.seed(&entries(&[("org.gnome.Maps", "100"), ("", "5")]));
    // The frontend writes the table, then starts GeoClue.
    location.stamps(&entries(&[("org.gnome.Maps", "200"), ("", "5")]), t0);
    assert_eq!(told(&mut rx), None, "nothing in use yet");
    location.set_in_use(true, t0 + Duration::from_secs(1));
    assert_eq!(told(&mut rx), Some(Some(ids(&["org.gnome.Maps"]))));
    // Done, and long enough ago: forgotten.
    location.set_in_use(false, t0 + Duration::from_secs(9));
    assert_eq!(told(&mut rx), Some(None));
    location.set_in_use(true, t0 + LEAD + Duration::from_secs(2));
    assert_eq!(told(&mut rx), Some(Some(vec![])));
}

#[test]
fn an_unchanged_or_old_entry_names_nobody() {
    let (_hub, location, mut rx) = service(None);
    let t0 = Instant::now();
    location.seed(&entries(&[("org.gnome.Maps", "100")]));
    // A refusal rewrites the old time.
    location.stamps(&entries(&[("org.gnome.Maps", "100")]), t0);
    // The empty id is every host app: no name.
    location.stamps(&entries(&[("org.gnome.Maps", "100"), ("", "300")]), t0);
    location.set_in_use(true, t0);
    assert_eq!(told(&mut rx), Some(Some(vec![])));
    location.set_in_use(false, t0);

    // A start long before the location came into use led to nothing.
    location.stamps(&entries(&[("org.gnome.Maps", "400")]), t0);
    location.set_in_use(true, t0 + LEAD + Duration::from_secs(1));
    assert_eq!(told(&mut rx), Some(Some(vec![])));
}

#[test]
fn a_start_while_in_use_is_named() {
    let (_hub, location, mut rx) = service(None);
    let t0 = Instant::now();
    location.seed(&HashMap::new());
    location.set_in_use(true, t0);
    location.stamps(
        &entries(&[("org.gnome.Weather", "9")]),
        t0 + Duration::from_secs(600),
    );
    assert_eq!(told(&mut rx), Some(Some(ids(&["org.gnome.Weather"]))));
}

#[test]
fn a_name_stays_while_another_app_starts_later() {
    let (_hub, location, mut rx) = service(None);
    let t0 = Instant::now();
    location.seed(&HashMap::new());
    location.stamps(&entries(&[("org.gnome.Maps", "1")]), t0);
    location.set_in_use(true, t0 + Duration::from_secs(1));
    location.stamps(
        &entries(&[("org.gnome.Maps", "1"), ("org.gnome.Weather", "2")]),
        t0 + Duration::from_secs(600),
    );
    assert_eq!(
        told(&mut rx),
        Some(Some(ids(&["org.gnome.Maps", "org.gnome.Weather"])))
    );
}

#[test]
fn a_start_across_a_gap_in_use_is_named() {
    let (_hub, location, mut rx) = service(None);
    let t0 = Instant::now();
    location.seed(&HashMap::new());
    // A host app reads; Maps' portal start is written; the host app stops
    // and Maps' client starts a moment later.
    location.set_in_use(true, t0);
    location.set_hosts(ids(&["firefox"]));
    location.stamps(
        &entries(&[("org.gnome.Maps", "1")]),
        t0 + Duration::from_secs(60),
    );
    location.set_in_use(false, t0 + Duration::from_millis(60_500));
    location.set_in_use(true, t0 + Duration::from_secs(61));
    assert_eq!(told(&mut rx), Some(Some(ids(&["org.gnome.Maps"]))));
}

#[test]
fn host_clients_are_named_but_not_the_portal() {
    let (_hub, location, mut rx) = service(None);
    location.set_in_use(true, Instant::now());
    location.set_hosts(ids(&["firefox", PORTAL_ID, "", "firefox"]));
    assert_eq!(told(&mut rx), Some(Some(ids(&["firefox"]))));
}

#[test]
fn the_last_use_time_is_read_either_way() {
    assert_eq!(last_used(&ids(&["EXACT", "123"])), "123");
    assert_eq!(last_used(&ids(&["CITY,456"])), "456");
    assert_eq!(last_used(&[]), "");
}

#[test]
fn child_nodes_are_read_from_an_introspection() {
    let xml = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node name="/org/freedesktop/GeoClue2/Client">
  <interface name="org.freedesktop.DBus.Introspectable"/>
  <node name="1"/>
  <node name="12"/>
</node>"#;
    assert_eq!(child_nodes(xml), ids(&["1", "12"]));
    assert_eq!(child_nodes("<node></node>"), Vec::<String>::new());
}

// ---- The capture part ----

#[tokio::test]
async fn capture_lists_the_location_last_and_names_apps() {
    let hub = Arc::new(StateHub::new());
    let (tx, rx) = mpsc::unbounded_channel();
    let windows: crate::capture::Windows = Arc::new(|| Box::pin(async { Vec::new() }));
    tokio::spawn(crate::capture::run(hub.clone(), rx, windows, vec![]));
    tx.send(Input::Location(Some(ids(&["org.gnome.Maps", "strata"]))))
        .unwrap();
    let uses = wait_for(&hub, |c| c["uses"].as_array().is_some_and(|u| u.len() == 2)).await;
    assert_eq!(uses["uses"][0]["kind"], "location");
    assert_eq!(uses["uses"][0]["app"], "Maps");
    assert_eq!(uses["uses"][0]["class"], "org.gnome.Maps");
    assert_eq!(uses["uses"][1]["app"], "strata");
    assert_eq!(uses["uses"][1]["class"], Value::Null);
    tx.send(Input::Location(Some(vec![]))).unwrap();
    let one = wait_for(&hub, |c| c["uses"].as_array().is_some_and(|u| u.len() == 1)).await;
    assert_eq!(one["uses"][0]["app"], Value::Null);
    tx.send(Input::Location(None)).unwrap();
    wait_for(&hub, |c| c["uses"] == json!([])).await;
}

async fn wait_for(hub: &StateHub, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        if let Some(c) = hub.snapshot().parts.get("capture") {
            if done(c) {
                return c.clone();
            }
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!(
        "capture never got there: {:?}",
        hub.snapshot().parts.get("capture")
    );
}

// ---- Over a private bus, with a stand-in GeoClue ----

#[derive(Default)]
struct World {
    agents: Vec<String>,
    in_use: bool,
    next: u32,
}

struct FakeManager(Arc<Mutex<World>>);

#[zbus::interface(name = "org.freedesktop.GeoClue2.Manager")]
impl FakeManager {
    async fn create_client(
        &self,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let n = {
            let mut w = self.0.lock().unwrap();
            w.next += 1;
            w.next
        };
        let path = format!("{}/{n}", dbus::CLIENTS);
        server
            .at(path.as_str(), FakeClient::new(""))
            .await
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        Ok(OwnedObjectPath::try_from(path).unwrap())
    }

    async fn delete_client(
        &self,
        client: ObjectPath<'_>,
        #[zbus(object_server)] server: &zbus::ObjectServer,
    ) -> zbus::fdo::Result<()> {
        server
            .remove::<FakeClient, _>(client.as_str())
            .await
            .map(|_| ())
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    async fn add_agent(&self, id: String) -> zbus::fdo::Result<()> {
        if id != AGENT_ID {
            return Err(zbus::fdo::Error::AccessDenied("not whitelisted".into()));
        }
        self.0.lock().unwrap().agents.push(id);
        Ok(())
    }

    #[zbus(property)]
    fn in_use(&self) -> bool {
        self.0.lock().unwrap().in_use
    }
}

struct FakeClient {
    desktop_id: String,
    level: u32,
    active: bool,
}

impl FakeClient {
    fn new(id: &str) -> Self {
        Self {
            desktop_id: id.into(),
            level: 0,
            active: false,
        }
    }
}

#[zbus::interface(name = "org.freedesktop.GeoClue2.Client")]
impl FakeClient {
    async fn start(
        &mut self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        assert_eq!(self.level, CITY, "strata asks at city accuracy");
        self.active = true;
        let old = ObjectPath::from_static_str_unchecked("/");
        let new = ObjectPath::from_static_str_unchecked("/org/freedesktop/GeoClue2/Location/1");
        Self::location_updated(&emitter, old, new)
            .await
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }

    async fn stop(&mut self) {
        self.active = false;
    }

    #[zbus(property)]
    fn desktop_id(&self) -> String {
        self.desktop_id.clone()
    }

    #[zbus(property)]
    fn set_desktop_id(&mut self, id: String) {
        self.desktop_id = id;
    }

    #[zbus(property)]
    fn requested_accuracy_level(&self) -> u32 {
        self.level
    }

    #[zbus(property)]
    fn set_requested_accuracy_level(&mut self, level: u32) {
        self.level = level;
    }

    #[zbus(property)]
    fn active(&self) -> bool {
        self.active
    }

    #[zbus(signal)]
    async fn location_updated(
        emitter: &SignalEmitter<'_>,
        old: ObjectPath<'_>,
        new: ObjectPath<'_>,
    ) -> zbus::Result<()>;
}

struct FakeFix;

#[zbus::interface(name = "org.freedesktop.GeoClue2.Location")]
impl FakeFix {
    #[zbus(property)]
    fn latitude(&self) -> f64 {
        51.5072
    }

    #[zbus(property)]
    fn longitude(&self) -> f64 {
        -0.1276
    }
}

async fn geoclue(address: &str, world: Arc<Mutex<World>>) -> Connection {
    zbus::connection::Builder::address(address)
        .unwrap()
        .name(GEOCLUE)
        .unwrap()
        .serve_at("/org/freedesktop/GeoClue2/Manager", FakeManager(world))
        .unwrap()
        .serve_at("/org/freedesktop/GeoClue2/Location/1", FakeFix)
        .unwrap()
        .build()
        .await
        .unwrap()
}

struct Focused;

impl Placer for Focused {
    fn monitor<'a>(&'a self, _app_id: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
}

async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..400 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("{what} never happened");
}

async fn agent_level(geoclue: &Connection, agent: &str) -> u32 {
    let proxy = zbus::fdo::PropertiesProxy::builder(geoclue)
        .destination(agent.to_owned())
        .unwrap()
        .path(AGENT_PATH)
        .unwrap()
        .build()
        .await
        .unwrap();
    let iface =
        zbus::names::InterfaceName::from_static_str_unchecked("org.freedesktop.GeoClue2.Agent");
    u32::try_from(proxy.get(iface, "MaxAccuracyLevel").await.unwrap()).unwrap()
}

#[tokio::test]
async fn strata_is_geoclues_agent() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let world = Arc::new(Mutex::new(World::default()));
    let gc = geoclue(&address, world.clone()).await;
    let (hub, location, mut rx) = service(None);
    let strata = connect(&address).await;
    let me = strata.unique_name().unwrap().to_string();
    let fixes = Arc::new(Mutex::new(Vec::new()));
    let located: Located = {
        let fixes = fixes.clone();
        Arc::new(move |lat, lon| fixes.lock().unwrap().push((lat, lon)))
    };
    tokio::spawn(dbus::run(location.clone(), None, strata, vec![located]));

    until("registration", || {
        world.lock().unwrap().agents == ids(&[AGENT_ID])
    })
    .await;
    until("available", || part(&hub)["available"] == true).await;
    // One fix for night light and the weather, its client gone after.
    until("a fix", || !fixes.lock().unwrap().is_empty()).await;
    assert_eq!(fixes.lock().unwrap()[0], (51.5072, -0.1276));

    // The switch is the agent's MaxAccuracyLevel.
    assert_eq!(agent_level(&gc, &me).await, EXACT);
    location.set(false).unwrap();
    assert_eq!(agent_level(&gc, &me).await, NONE);
    location.set(true).unwrap();

    // In use, with a host client reading it.
    let _ = told(&mut rx);
    gc.object_server()
        .at(
            format!("{}/77", dbus::CLIENTS).as_str(),
            FakeClient {
                desktop_id: "firefox".into(),
                level: EXACT,
                active: true,
            },
        )
        .await
        .unwrap();
    world.lock().unwrap().in_use = true;
    let iface = gc
        .object_server()
        .interface::<_, FakeManager>("/org/freedesktop/GeoClue2/Manager")
        .await
        .unwrap();
    iface
        .get()
        .await
        .in_use_changed(iface.signal_emitter())
        .await
        .unwrap();
    until("in use", || part(&hub)["inUse"] == true).await;
    let mut last = None;
    for _ in 0..400 {
        if let Some(t) = told(&mut rx) {
            last = Some(t);
        }
        if last == Some(Some(ids(&["firefox"]))) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(last, Some(Some(ids(&["firefox"]))));
}

#[tokio::test]
async fn a_flatpak_asking_geoclue_itself_is_asked_on_the_card() {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Focused));
    let location = Location::new(hub.clone(), None, None);
    let agent = Arc::new(Agent {
        location: location.clone(),
        dialogs: Some(dialogs.clone()),
    });
    let a = agent.clone();
    let asked = tokio::spawn(async move { a.authorize("org.gnome.Maps".into(), CITY).await });
    let mut id = None;
    for _ in 0..200 {
        let list = hub.snapshot().parts.get("portalDialogs").cloned();
        if let Some(n) = list.as_ref().and_then(|l| l[0]["id"].as_u64()) {
            let view = &list.unwrap()[0];
            assert_eq!(view["kind"], "access");
            assert_eq!(view["appId"], "org.gnome.Maps");
            assert_eq!(view["body"]["title"], "Allow access to your location?");
            id = Some(n);
            break;
        }
        tokio::task::yield_now().await;
    }
    let id = id.expect("no card");
    dialogs.shown(id).unwrap();
    dialogs.answer(id, 0, Map::new()).unwrap();
    assert_eq!(asked.await.unwrap(), (true, CITY));

    // Refused on the card, and with the switch off without asking.
    let a = agent.clone();
    let asked = tokio::spawn(async move { a.authorize("org.gnome.Maps".into(), EXACT).await });
    let id = loop {
        if let Some(n) = hub
            .snapshot()
            .parts
            .get("portalDialogs")
            .and_then(|l| l[0]["id"].as_u64())
        {
            break n;
        }
        tokio::task::yield_now().await;
    };
    dialogs.answer(id, 1, Map::new()).unwrap();
    assert_eq!(asked.await.unwrap(), (false, 0));
    location.set(false).unwrap();
    assert_eq!(
        agent.authorize("org.gnome.Maps".into(), EXACT).await,
        (false, 0)
    );
}

#[tokio::test]
async fn without_geoclue_the_part_says_so() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (hub, location, _rx) = service(None);
    let strata = connect(&address).await;
    tokio::spawn(dbus::run(location, None, strata, vec![]));
    until("unavailable", || part(&hub)["installed"] == false).await;
    assert_eq!(part(&hub)["available"], false);
    assert_eq!(part(&hub)["error"], "GeoClue is not installed");
}
