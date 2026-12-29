use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Map, Value};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use super::*;
use crate::hypr::events::{Event, Signal};
use crate::notifications::tests::{connect, private_bus};
use crate::portal::dialog::{BoxFuture as DialogFuture, Dialogs, Placer};
use crate::portal::{settings::Settings, NAME, PATH};
use crate::state::StateHub;

struct FakeWindows(Mutex<Result<Vec<Window>, String>>);

impl Windows for FakeWindows {
    fn list(&self) -> BoxFuture<'_, Result<Vec<Window>, String>> {
        Box::pin(async move { self.0.lock().unwrap().clone() })
    }
}

/// pid → (app, instance); signals sent; pids that go on TERM.
#[derive(Default)]
struct FakeSandbox {
    procs: Mutex<BTreeMap<i32, (String, String)>>,
    sent: Mutex<Vec<(i32, i32)>>,
    quit_on_term: Mutex<Vec<i32>>,
    /// (pid in the sandbox, app).
    inner: Mutex<Vec<(i64, String)>>,
}

impl Sandbox for FakeSandbox {
    fn app_of(&self, pid: i64) -> Option<String> {
        let pid = i32::try_from(pid).ok()?;
        self.procs.lock().unwrap().get(&pid).map(|(a, _)| a.clone())
    }

    fn apps_with_inner_pid(&self, pid: i64) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| *p == pid)
            .map(|(_, a)| a.clone())
            .collect()
    }

    fn processes(&self, instance: &str) -> Vec<i32> {
        self.procs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, (_, i))| i == instance)
            .map(|(p, _)| *p)
            .collect()
    }

    fn signal(&self, pid: i32, signal: i32) -> bool {
        let mut procs = self.procs.lock().unwrap();
        if !procs.contains_key(&pid) {
            return false;
        }
        self.sent.lock().unwrap().push((pid, signal));
        if signal == libc::SIGKILL || self.quit_on_term.lock().unwrap().contains(&pid) {
            procs.remove(&pid);
        }
        true
    }
}

#[derive(Default)]
struct Count(AtomicUsize);

impl Emitter for Count {
    fn changed(&self) -> BoxFuture<'_, ()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }
}

fn window(pid: i64, class: &str, focused: bool) -> Window {
    Window {
        pid,
        class: class.into(),
        focused,
        xwayland: false,
    }
}

fn x11(pid: i64, class: &str, focused: bool) -> Window {
    Window {
        xwayland: true,
        ..window(pid, class, focused)
    }
}

fn core(
    windows: Vec<Window>,
) -> (
    Arc<StateHub>,
    Arc<Background>,
    Arc<FakeWindows>,
    Arc<FakeSandbox>,
) {
    let hub = Arc::new(StateHub::new());
    let w = Arc::new(FakeWindows(Mutex::new(Ok(windows))));
    let s = Arc::new(FakeSandbox::default());
    let b = Background::new(hub.clone(), w.clone(), s.clone());
    (hub, b, w, s)
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot()
        .parts
        .get("background")
        .cloned()
        .unwrap_or(Value::Null)
}

fn app(id: &str, instance: &str, message: &str) -> App {
    App {
        app_id: id.into(),
        instance: instance.into(),
        message: message.into(),
    }
}

#[tokio::test]
async fn windows_map_to_their_flatpak_else_their_class() {
    let (_hub, b, _w, s) = core(vec![
        // A Flatpak whose class is not its id.
        window(10, "discord", false),
        window(11, "Alacritty", false),
        window(12, "org.gnome.Fractal", true),
        window(13, "org.gnome.Fractal", false),
        window(14, "  ", false),
    ]);
    {
        let mut p = s.procs.lock().unwrap();
        p.insert(10, ("com.discordapp.Discord".into(), "1".into()));
        p.insert(12, ("org.gnome.Fractal".into(), "2".into()));
        p.insert(13, ("org.gnome.Fractal".into(), "2".into()));
    }
    let states = b.app_states().await.unwrap();
    assert_eq!(
        states,
        BTreeMap::from([
            ("Alacritty".to_owned(), STATE_RUNNING),
            ("com.discordapp.Discord".to_owned(), STATE_RUNNING),
            // The focused window wins over the other.
            ("org.gnome.Fractal".to_owned(), STATE_ACTIVE),
        ])
    );
}

#[tokio::test]
async fn an_x11_window_counts_for_its_class_and_the_flatpaks_with_its_pid() {
    // Its pid is the app's own in its sandbox (2), not the host's, and
    // host pid 2 is not in a Flatpak.
    let (_hub, b, _w, s) = core(vec![x11(2, "discord", true)]);
    {
        let mut p = s.procs.lock().unwrap();
        p.insert(2, ("org.unrelated.App".into(), "8".into()));
        let mut inner = s.inner.lock().unwrap();
        inner.push((2, "com.discordapp.Discord".into()));
        // Another sandbox with a pid 2 counts too: missing an app could get
        // it killed, counting one only spares it a question.
        inner.push((2, "org.gnome.Fractal".into()));
        inner.push((3, "org.other.App".into()));
    }
    let states = b.app_states().await.unwrap();
    assert_eq!(
        states,
        BTreeMap::from([
            ("com.discordapp.Discord".to_owned(), STATE_ACTIVE),
            ("discord".to_owned(), STATE_ACTIVE),
            ("org.gnome.Fractal".to_owned(), STATE_ACTIVE),
        ])
    );
}

#[test]
fn the_inner_pid_is_the_last_of_nspid() {
    assert_eq!(inner_pid("Name:\tdiscord\nNSpid:\t48211\t2\n"), Some(2));
    assert_eq!(inner_pid("NSpid:\t48211\t9\t3\n"), Some(3));
    // Not in a namespace of its own.
    assert_eq!(inner_pid("NSpid:\t48211\n"), None);
    assert_eq!(inner_pid("Name:\tx\n"), None);
}

#[tokio::test]
async fn no_windows_is_an_error_not_an_empty_map() {
    let (_hub, b, w, _s) = core(vec![]);
    *w.0.lock().unwrap() = Err("no Hyprland".into());
    assert!(b.app_states().await.is_err());
}

#[test]
fn the_card_answers_its_choice_else_allow_once() {
    let answer = |response, result: Option<Value>| {
        let mut results = Map::new();
        if let Some(r) = result {
            results.insert("result".into(), r);
        }
        Answer { response, results }
    };
    assert_eq!(result(&answer(0, Some(json!(0)))), FORBID);
    assert_eq!(result(&answer(0, Some(json!(1)))), ALLOW);
    assert_eq!(result(&answer(0, Some(json!(2)))), ALLOW_ONCE);
    // Nothing chosen, or not a choice.
    assert_eq!(result(&answer(0, None)), ALLOW_ONCE);
    assert_eq!(result(&answer(0, Some(json!(3)))), ALLOW_ONCE);
    assert_eq!(result(&answer(0, Some(json!("0")))), ALLOW_ONCE);
    // Esc, or a shell that does not know the kind: never forbid.
    assert_eq!(result(&answer(1, Some(json!(0)))), ALLOW_ONCE);
    assert_eq!(result(&answer(2, Some(json!(0)))), ALLOW_ONCE);
    assert_eq!(result(&Answer::other()), ALLOW_ONCE);
}

#[test]
fn flatpak_info_gives_the_app_and_instance() {
    let text = "[Application]\nname=org.gnome.Fractal\nruntime=runtime/org.gnome.Platform\n\n[Instance]\ninstance-id=3792481925\napp-path=/x\n";
    assert_eq!(
        flatpak_info(text),
        (Some("org.gnome.Fractal".into()), Some("3792481925".into()))
    );
    // `name` elsewhere is not the app's.
    assert_eq!(
        flatpak_info("[Runtime]\nname=org.gnome.Platform\n"),
        (None, None)
    );
    assert_eq!(flatpak_info(""), (None, None));
}

#[test]
fn flatpak_devices_are_read_from_the_context() {
    let info = |devices: &str| {
        format!("[Application]\nname=a.b\n\n[Context]\nshared=network;\ndevices={devices}\n")
    };
    assert!(flatpak_all_devices(&info("all;")));
    assert!(flatpak_all_devices(&info("dri;all;")));
    assert!(!flatpak_all_devices(&info("dri;kvm;")));
    assert!(!flatpak_all_devices(&info("!all;")));
    assert!(!flatpak_all_devices("[Application]\nname=a.b\n"));
    // A condition may hold: see flatpak_all_devices.
    assert!(flatpak_all_devices(&info(
        "input;all;if:all:!has-input-device;"
    )));
    assert!(!flatpak_all_devices(&info(
        "dri;input;if:input:has-input-device;"
    )));
    // Only the context's.
    assert!(!flatpak_all_devices("[Other]\ndevices=all;\n"));
}

#[test]
fn background_apps_need_an_instance() {
    let entry = |pairs: &[(&str, &str)]| -> Map<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), json!(v)))
            .collect()
    };
    assert_eq!(
        apps(vec![
            entry(&[
                ("app_id", "org.gnome.Fractal"),
                ("instance", "1"),
                ("message", "Syncing")
            ]),
            entry(&[("app_id", "org.example.NoMessage"), ("instance", "2")]),
            entry(&[("app_id", "org.example.NoInstance")]),
        ]),
        vec![
            app("org.gnome.Fractal", "1", "Syncing"),
            app("org.example.NoMessage", "2", ""),
        ]
    );
}

#[tokio::test]
async fn the_part_lists_the_apps() {
    let (hub, b, _w, _s) = core(vec![]);
    assert_eq!(part(&hub), json!({ "apps": [] }));
    b.set_apps(vec![app("org.gnome.Fractal", "1", "Syncing")]);
    assert_eq!(
        part(&hub),
        json!({ "apps": [{
            "appId": "org.gnome.Fractal",
            "instance": "1",
            "message": "Syncing",
            "stopping": false,
        }] })
    );
}

#[tokio::test]
async fn only_a_listed_instance_can_be_stopped() {
    let (_hub, b, _w, s) = core(vec![]);
    s.procs
        .lock()
        .unwrap()
        .insert(40, ("org.example.App".into(), "9".into()));
    assert!(b.stop("9").is_err());
    assert!(s.sent.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn stopping_terms_then_kills_whatever_is_left() {
    let (hub, b, _w, s) = core(vec![]);
    {
        let mut p = s.procs.lock().unwrap();
        p.insert(40, ("org.gnome.Fractal".into(), "1".into()));
        p.insert(41, ("org.gnome.Fractal".into(), "1".into()));
        p.insert(50, ("org.other.App".into(), "2".into()));
    }
    // 40 quits on SIGTERM; 41 does not.
    s.quit_on_term.lock().unwrap().push(40);
    b.set_apps(vec![app("org.gnome.Fractal", "1", "")]);

    assert!(b.stop("1").unwrap());
    assert_eq!(part(&hub)["apps"][0]["stopping"], true);
    assert_eq!(
        *s.sent.lock().unwrap(),
        vec![(40, libc::SIGTERM), (41, libc::SIGTERM)]
    );
    // A second press changes nothing.
    assert!(b.stop("1").unwrap());
    assert_eq!(s.sent.lock().unwrap().len(), 2);

    tokio::time::sleep(STOP_GRACE + Duration::from_millis(10)).await;
    assert_eq!(
        *s.sent.lock().unwrap(),
        vec![
            (40, libc::SIGTERM),
            (41, libc::SIGTERM),
            (41, libc::SIGKILL)
        ]
    );
    // The other instance was left alone.
    assert!(s.procs.lock().unwrap().contains_key(&50));
    assert_eq!(part(&hub)["apps"][0]["stopping"], false);
}

#[tokio::test]
async fn nothing_to_stop_says_so() {
    let (hub, b, _w, s) = core(vec![]);
    b.set_apps(vec![app("org.gnome.Fractal", "1", "")]);
    assert!(!b.stop("1").unwrap());
    assert!(s.sent.lock().unwrap().is_empty());
    assert_eq!(part(&hub)["apps"][0]["stopping"], false);
}

#[tokio::test]
async fn an_instance_that_leaves_the_list_stops_stopping() {
    let (hub, b, _w, s) = core(vec![]);
    s.procs
        .lock()
        .unwrap()
        .insert(40, ("org.gnome.Fractal".into(), "1".into()));
    b.set_apps(vec![app("org.gnome.Fractal", "1", "")]);
    assert!(b.stop("1").unwrap());
    b.set_apps(vec![]);
    b.set_apps(vec![app("org.gnome.Fractal", "1", "")]);
    assert_eq!(part(&hub)["apps"][0]["stopping"], false);
}

fn event(name: &str) -> Signal {
    Signal::Event(Event {
        name: name.into(),
        data: String::new(),
    })
}

#[tokio::test(start_paused = true)]
async fn a_burst_of_window_events_is_one_signal() {
    let (_hub, b, _w, _s) = core(vec![]);
    let count = Arc::new(Count::default());
    b.attach(count.clone());
    let (tx, rx) = mpsc::channel(16);
    let follow = tokio::spawn(b.clone().follow(rx));

    for name in ["openwindow", "activewindowv2", "closewindow"] {
        tx.send(event(name)).await.unwrap();
    }
    tokio::time::sleep(SETTLE * 2).await;
    assert_eq!(count.0.load(Ordering::SeqCst), 1);

    // Events that change no app's state are not told.
    tx.send(event("workspace")).await.unwrap();
    tx.send(Signal::Disconnected).await.unwrap();
    tokio::time::sleep(SETTLE * 2).await;
    assert_eq!(count.0.load(Ordering::SeqCst), 1);

    // Hyprland back: windows may have changed meanwhile.
    tx.send(Signal::Connected).await.unwrap();
    tokio::time::sleep(SETTLE * 2).await;
    assert_eq!(count.0.load(Ordering::SeqCst), 2);

    drop(tx);
    follow.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn nothing_is_told_before_the_name_is_ours() {
    let (_hub, b, _w, _s) = core(vec![]);
    let (tx, rx) = mpsc::channel(16);
    let follow = tokio::spawn(b.clone().follow(rx));
    tx.send(event("openwindow")).await.unwrap();
    drop(tx);
    // No emitter: it just ends.
    follow.await.unwrap();
}

// The D-Bus side.

struct Nowhere;

impl Placer for Nowhere {
    fn monitor<'a>(&'a self, _app_id: &'a str) -> DialogFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
}

const BACKGROUND: &str = "org.freedesktop.impl.portal.Background";

async fn backend(
    address: &str,
    windows: Vec<Window>,
) -> (
    Arc<StateHub>,
    Arc<Dialogs>,
    Arc<Background>,
    crate::portal::Backend,
) {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Nowhere));
    let w = Arc::new(FakeWindows(Mutex::new(Ok(windows))));
    let b = Background::new(hub.clone(), w, Arc::new(FakeSandbox::default()));
    let builder = zbus::connection::Builder::address(address).unwrap();
    let backend = crate::portal::start(
        builder,
        hub.clone(),
        dialogs.clone(),
        Settings::new(PathBuf::new()),
        None,
        crate::portal::tests::FakeCapture::new(),
        None,
        Some(b.clone()),
        None,
        std::sync::Arc::new(crate::portal::chooser::Defaults { mimeapps: None }),
        None,
        crate::portal::tests::sandboxes(),
        Default::default(),
    )
    .await
    .unwrap();
    (hub, dialogs, b, backend)
}

async fn listed(hub: &StateHub) -> (u64, Value) {
    for _ in 0..200 {
        let dialogs = hub
            .snapshot()
            .parts
            .get("portalDialogs")
            .cloned()
            .unwrap_or(Value::Null);
        if let Some(id) = dialogs[0]["id"].as_u64() {
            return (id, dialogs[0].clone());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no dialog listed");
}

#[tokio::test]
async fn get_app_state_over_the_bus() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (_hub, _dialogs, _b, _backend) = backend(
        &address,
        vec![window(1, "Alacritty", true), window(2, "firefox", false)],
    )
    .await;
    let client = connect(&address).await;
    let proxy = zbus::Proxy::new(&client, NAME, PATH, BACKGROUND)
        .await
        .unwrap();
    let states: HashMap<String, OwnedValue> = proxy.call("GetAppState", &()).await.unwrap();
    let states: BTreeMap<String, u32> = states
        .into_iter()
        .map(|(k, v)| (k, u32::try_from(&*v).unwrap()))
        .collect();
    assert_eq!(
        states,
        BTreeMap::from([("Alacritty".into(), 2), ("firefox".into(), 1)])
    );
}

#[tokio::test]
async fn notify_background_asks_with_the_card() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (hub, dialogs, _b, _backend) = backend(&address, vec![]).await;
    let client = connect(&address).await;
    let proxy = zbus::Proxy::new(&client, NAME, PATH, BACKGROUND)
        .await
        .unwrap();
    let handle =
        OwnedObjectPath::try_from("/org/freedesktop/portal/desktop/notify/background1").unwrap();
    let call = {
        let proxy = proxy.clone();
        let handle = handle.clone();
        tokio::spawn(async move {
            proxy
                .call::<_, _, (u32, HashMap<String, OwnedValue>)>(
                    "NotifyBackground",
                    &(handle, "org.gnome.Fractal", "Fractal"),
                )
                .await
                .unwrap()
        })
    };
    let (id, view) = listed(&hub).await;
    assert_eq!(view["kind"], KIND);
    assert_eq!(view["appId"], "org.gnome.Fractal");
    assert_eq!(view["body"], json!({ "name": "Fractal" }));
    dialogs.shown(id).unwrap();
    let mut results = Map::new();
    results.insert("result".into(), json!(FORBID));
    assert!(dialogs.answer(id, 0, results).unwrap());
    let (code, results) = call.await.unwrap();
    assert_eq!(code, 0);
    assert_eq!(u32::try_from(&*results["result"]).unwrap(), FORBID);

    // Esc on the card: this time only.
    let call = tokio::spawn(async move {
        proxy
            .call::<_, _, (u32, HashMap<String, OwnedValue>)>(
                "NotifyBackground",
                &(handle, "org.gnome.Fractal", "Fractal"),
            )
            .await
            .unwrap()
    });
    let (id, _) = listed(&hub).await;
    dialogs.shown(id).unwrap();
    assert!(dialogs.answer(id, 1, Map::new()).unwrap());
    let (code, results) = call.await.unwrap();
    assert_eq!(code, 0);
    assert_eq!(u32::try_from(&*results["result"]).unwrap(), ALLOW_ONCE);
}

#[tokio::test]
async fn a_closed_request_still_says_this_time() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (hub, _dialogs, _b, _backend) = backend(&address, vec![]).await;
    let client = connect(&address).await;
    let proxy = zbus::Proxy::new(&client, NAME, PATH, BACKGROUND)
        .await
        .unwrap();
    let handle = "/org/freedesktop/portal/desktop/notify/background2";
    let call = tokio::spawn(async move {
        proxy
            .call::<_, _, (u32, HashMap<String, OwnedValue>)>(
                "NotifyBackground",
                &(
                    OwnedObjectPath::try_from(handle).unwrap(),
                    "org.gnome.Fractal",
                    "Fractal",
                ),
            )
            .await
            .unwrap()
    });
    listed(&hub).await;
    let request = zbus::Proxy::new(&client, NAME, handle, "org.freedesktop.impl.portal.Request")
        .await
        .unwrap();
    request.call::<_, _, ()>("Close", &()).await.unwrap();
    let (code, results) = call.await.unwrap();
    assert_eq!(code, 2);
    assert_eq!(u32::try_from(&*results["result"]).unwrap(), ALLOW_ONCE);
}

#[tokio::test]
async fn window_changes_reach_the_frontend() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (_hub, _dialogs, b, _backend) = backend(&address, vec![]).await;
    let client = connect(&address).await;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(BACKGROUND)
        .unwrap()
        .member("RunningApplicationsChanged")
        .unwrap()
        .build();
    let mut signals = zbus::MessageStream::for_match_rule(rule, &client, None)
        .await
        .unwrap();
    let (tx, rx) = mpsc::channel(4);
    tokio::spawn(b.follow(rx));
    tx.send(event("openwindow")).await.unwrap();
    let got = tokio::time::timeout(Duration::from_secs(5), signals.next()).await;
    assert!(matches!(got, Ok(Some(Ok(_)))));
}

/// The frontend's monitor, with what it lists.
struct Monitor(Vec<HashMap<String, OwnedValue>>);

#[zbus::interface(name = "org.freedesktop.background.Monitor")]
impl Monitor {
    #[zbus(property, name = "BackgroundApps")]
    fn background_apps(&self) -> Vec<HashMap<String, OwnedValue>> {
        self.0
            .iter()
            .map(|e| {
                e.iter()
                    .map(|(k, v)| (k.clone(), v.try_clone().unwrap()))
                    .collect()
            })
            .collect()
    }

    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

fn entry(app_id: &str, instance: &str, message: &str) -> HashMap<String, OwnedValue> {
    [
        ("app_id", app_id),
        ("instance", instance),
        ("message", message),
    ]
    .into_iter()
    .map(|(k, v)| {
        (
            k.to_owned(),
            OwnedValue::try_from(zbus::zvariant::Value::from(v)).unwrap(),
        )
    })
    .collect()
}

async fn part_becomes(hub: &StateHub, want: Value) {
    for _ in 0..300 {
        if part(hub)["apps"] == want {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("background part is {}, not {want}", part(hub));
}

#[tokio::test]
async fn the_list_follows_the_frontends_monitor() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (hub, _dialogs, _b, _backend) = backend(&address, vec![]).await;
    part_becomes(&hub, json!([])).await;

    // The frontend comes.
    let frontend = zbus::connection::Builder::address(address.as_str())
        .unwrap()
        .serve_at(
            dbus::MONITOR_PATH,
            Monitor(vec![entry("org.gnome.Fractal", "1", "Syncing")]),
        )
        .unwrap()
        .name(dbus::MONITOR_NAME)
        .unwrap()
        .build()
        .await
        .unwrap();
    part_becomes(
        &hub,
        json!([{ "appId": "org.gnome.Fractal", "instance": "1", "message": "Syncing", "stopping": false }]),
    )
    .await;

    // Its list changes.
    let iface = frontend
        .object_server()
        .interface::<_, Monitor>(dbus::MONITOR_PATH)
        .await
        .unwrap();
    iface.get_mut().await.0 = vec![];
    iface
        .get()
        .await
        .background_apps_changed(iface.signal_emitter())
        .await
        .unwrap();
    part_becomes(&hub, json!([])).await;

    iface.get_mut().await.0 = vec![entry("org.example.App", "7", "")];
    iface
        .get()
        .await
        .background_apps_changed(iface.signal_emitter())
        .await
        .unwrap();
    part_becomes(
        &hub,
        json!([{ "appId": "org.example.App", "instance": "7", "message": "", "stopping": false }]),
    )
    .await;

    // It goes: nothing is in the background any more.
    drop(iface);
    drop(frontend);
    part_becomes(&hub, json!([])).await;
}
