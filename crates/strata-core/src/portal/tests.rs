use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Map, Value};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::Connection;

use super::dialog::{Answer, Ask, BoxFuture, Dialogs, Placer};
use super::request::{self, Response};
use super::session::Sessions;
use super::*;
use crate::notifications::tests::{connect, private_bus};
use crate::state::StateHub;

struct Fixed(Option<&'static str>);

impl Placer for Fixed {
    fn monitor<'a>(&'a self, _app_id: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move { self.0.map(str::to_owned) })
    }
}

fn dialogs() -> (Arc<StateHub>, Arc<Dialogs>) {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Fixed(Some("eDP-1"))));
    (hub, dialogs)
}

fn part(hub: &StateHub, name: &str) -> Value {
    hub.snapshot()
        .parts
        .get(name)
        .cloned()
        .unwrap_or(Value::Null)
}

fn access(app_id: &str) -> Ask {
    Ask {
        kind: "access".into(),
        app_id: app_id.into(),
        parent: "wayland:abc".into(),
        body: json!({ "title": "Allow?" }),
    }
}

/// Waits until the part lists a dialog, and returns its id.
async fn listed(hub: &StateHub) -> u64 {
    for _ in 0..100 {
        if let Some(id) = part(hub, "portalDialogs")[0]["id"].as_u64() {
            return id;
        }
        tokio::task::yield_now().await;
    }
    panic!("no dialog listed");
}

#[tokio::test]
async fn a_dialog_is_listed_until_answered() {
    let (hub, dialogs) = dialogs();
    assert_eq!(part(&hub, "portalDialogs"), json!([]));
    let d = dialogs.clone();
    let asked = tokio::spawn(async move { d.ask(access("org.example.App")).await });
    let id = listed(&hub).await;
    let view = &part(&hub, "portalDialogs")[0];
    assert_eq!(view["kind"], "access");
    assert_eq!(view["appId"], "org.example.App");
    assert_eq!(view["parent"], "wayland:abc");
    assert_eq!(view["monitor"], "eDP-1");
    assert_eq!(view["body"], json!({ "title": "Allow?" }));

    dialogs.shown(id).unwrap();
    let mut results = Map::new();
    results.insert("choice".into(), json!("yes"));
    assert!(dialogs.answer(id, 0, results.clone()).unwrap());
    assert_eq!(
        asked.await.unwrap(),
        Answer {
            response: 0,
            results
        }
    );
    assert_eq!(part(&hub, "portalDialogs"), json!([]));
    // The first answer won.
    assert!(!dialogs.answer(id, 1, Map::new()).unwrap());
}

#[tokio::test]
async fn an_answer_before_shown_counts() {
    // A shell that does not know the kind answers 2 without showing it.
    let (hub, dialogs) = dialogs();
    let d = dialogs.clone();
    let asked = tokio::spawn(async move { d.ask(access("")).await });
    let id = listed(&hub).await;
    assert!(dialogs.answer(id, 2, Map::new()).unwrap());
    assert_eq!(asked.await.unwrap(), Answer::other());
}

#[tokio::test(start_paused = true)]
async fn a_dialog_nobody_shows_is_answered_other() {
    let (hub, dialogs) = dialogs();
    let answer = dialogs.ask(access("")).await;
    assert_eq!(answer, Answer::other());
    assert_eq!(part(&hub, "portalDialogs"), json!([]));
}

#[tokio::test(start_paused = true)]
async fn a_shown_dialog_waits_past_the_timeout() {
    let (hub, dialogs) = dialogs();
    let d = dialogs.clone();
    let asked = tokio::spawn(async move { d.ask(access("")).await });
    let id = listed(&hub).await;
    dialogs.shown(id).unwrap();
    tokio::time::sleep(dialog::SHOWN_TIMEOUT * 3).await;
    assert!(!asked.is_finished());
    assert!(dialogs.answer(id, 1, Map::new()).unwrap());
    assert_eq!(asked.await.unwrap().response, 1);
}

#[tokio::test]
async fn dropping_the_call_takes_the_dialog_down() {
    let (hub, dialogs) = dialogs();
    let d = dialogs.clone();
    let asked = tokio::spawn(async move { d.ask(access("")).await });
    let id = listed(&hub).await;
    asked.abort();
    let _ = asked.await;
    assert_eq!(part(&hub, "portalDialogs"), json!([]));
    assert!(!dialogs.answer(id, 0, Map::new()).unwrap());
    assert!(dialogs.shown(id).is_err());
}

#[tokio::test]
async fn bad_responses_are_refused() {
    let (_hub, dialogs) = dialogs();
    assert!(dialogs.answer(1, 3, Map::new()).is_err());
    assert!(!dialogs.answer(1, 0, Map::new()).unwrap());
}

#[test]
fn responses_carry_their_codes() {
    let mut results = HashMap::new();
    results.insert("uri".to_owned(), OwnedValue::from(7u32));
    assert_eq!(
        Response::Success(results.clone()).into_reply(),
        (0, results)
    );
    assert_eq!(Response::Cancelled.into_reply(), (1, HashMap::new()));
    assert_eq!(Response::Other.into_reply(), (2, HashMap::new()));
}

// Over a private bus (skipped without dbus-daemon).

fn path(s: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(s).unwrap()
}

async fn call(client: &Connection, server: &Connection, at: &str, iface: &str) -> zbus::Result<()> {
    client
        .call_method(
            Some(server.unique_name().unwrap().as_str()),
            at,
            Some(iface),
            "Close",
            &(),
        )
        .await
        .map(|_| ())
}

/// Calls Close until the object is there to take it.
async fn close_when_exported(client: &Connection, server: &Connection, at: &str, iface: &str) {
    for _ in 0..200 {
        if call(client, server, at, iface).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("{at} was never exported");
}

const REQUEST: &str = "org.freedesktop.impl.portal.Request";
const SESSION: &str = "org.freedesktop.impl.portal.Session";

#[tokio::test]
async fn close_ends_a_request() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let server = connect(&address).await;
    let client = connect(&address).await;
    let stranger = connect(&address).await;
    let owner = client.unique_name().unwrap().to_string();
    let handle = "/org/freedesktop/portal/desktop/request/1_1/t";
    let s = server.clone();
    let running = tokio::spawn(async move {
        request::run(
            s.object_server(),
            path(handle),
            Some(owner),
            std::future::pending::<Response>(),
        )
        .await
    });
    // Another connection's Close is ignored.
    close_when_exported(&stranger, &server, handle, REQUEST).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!running.is_finished());
    close_when_exported(&client, &server, handle, REQUEST).await;
    assert_eq!(running.await.unwrap(), Response::Other);
    // The object is gone with the call.
    assert!(call(&client, &server, handle, REQUEST).await.is_err());
}

#[tokio::test]
async fn a_finished_request_is_unexported() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let server = connect(&address).await;
    let client = connect(&address).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/u";
    let response = request::run(server.object_server(), path(handle), None, async {
        Response::Cancelled
    })
    .await;
    assert_eq!(response, Response::Cancelled);
    assert!(call(&client, &server, handle, REQUEST).await.is_err());
}

#[tokio::test]
async fn sessions_close_from_the_frontend_and_from_strata() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let server = connect(&address).await;
    let client = connect(&address).await;
    let sessions = Sessions::new(server.clone());
    let ended = Arc::new(AtomicUsize::new(0));
    let counter = |ended: &Arc<AtomicUsize>| {
        let ended = ended.clone();
        Box::new(move || {
            ended.fetch_add(1, Ordering::SeqCst);
        })
    };

    // Closed by the frontend: on_close runs, the object goes.
    let a = "/org/freedesktop/portal/desktop/session/1_1/a";
    assert!(sessions.create(path(a), None, counter(&ended)).await);
    assert!(!sessions.create(path(a), None, counter(&ended)).await);
    call(&client, &server, a, SESSION).await.unwrap();
    assert_eq!(ended.load(Ordering::SeqCst), 1);
    assert!(!sessions.contains(&path(a)));
    assert!(call(&client, &server, a, SESSION).await.is_err());

    // Only the connection that made it closes it.
    let owned = "/org/freedesktop/portal/desktop/session/1_1/owned";
    let owner = client.unique_name().unwrap().to_string();
    assert!(
        sessions
            .create(path(owned), Some(owner), counter(&ended))
            .await
    );
    let stranger = connect(&address).await;
    call(&stranger, &server, owned, SESSION).await.unwrap();
    assert!(sessions.contains(&path(owned)));
    call(&client, &server, owned, SESSION).await.unwrap();
    assert!(!sessions.contains(&path(owned)));
    assert_eq!(ended.load(Ordering::SeqCst), 2);

    // Ended by strata: Closed first.
    let b = "/org/freedesktop/portal/desktop/session/1_1/b";
    assert!(sessions.create(path(b), None, counter(&ended)).await);
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(SESSION)
        .unwrap()
        .member("Closed")
        .unwrap()
        .path(b)
        .unwrap()
        .build();
    let mut signals = zbus::MessageStream::for_match_rule(rule, &client, None)
        .await
        .unwrap();
    sessions.end(&path(b)).await;
    let signal = tokio::time::timeout(Duration::from_secs(5), signals.next())
        .await
        .expect("no Closed")
        .unwrap()
        .unwrap();
    assert_eq!(signal.header().path().unwrap().as_str(), b);
    assert_eq!(ended.load(Ordering::SeqCst), 3);
    assert!(!sessions.contains(&path(b)));
}

#[tokio::test]
async fn a_frontend_that_leaves_takes_its_sessions() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let server = connect(&address).await;
    let frontend = connect(&address).await;
    let owner = frontend.unique_name().unwrap().to_string();
    let sessions = Sessions::new(server.clone());
    tokio::spawn(sessions.clone().follow_peers());
    let ended = Arc::new(AtomicUsize::new(0));
    let e = ended.clone();
    let c = "/org/freedesktop/portal/desktop/session/1_1/c";
    assert!(
        sessions
            .create(
                path(c),
                Some(owner),
                Box::new(move || {
                    e.fetch_add(1, Ordering::SeqCst);
                })
            )
            .await
    );
    // Give the follower time to subscribe before the frontend goes.
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(frontend);
    for _ in 0..200 {
        if ended.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(ended.load(Ordering::SeqCst), 1);
    assert!(!sessions.contains(&path(c)));
}

#[tokio::test]
async fn the_name_is_owned_once() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Fixed(None)));
    let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
    let settings = settings::Settings::new(PathBuf::new());
    let first = start(
        builder,
        hub.clone(),
        dialogs.clone(),
        settings.clone(),
        None,
    )
    .await;
    assert!(first.is_some());
    assert_eq!(part(&hub, "portals"), json!({ "server": "owned" }));

    let other = Arc::new(StateHub::new());
    let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
    assert!(start(builder, other.clone(), dialogs, settings, None)
        .await
        .is_none());
    assert_eq!(part(&other, "portals"), json!({ "server": "taken" }));
}

// Settings (#287).

use super::settings::{matches, Appearance, Settings, APPEARANCE};

/// theme.json as mkThemeJson writes it, cut down to what matters here.
fn theme_json(scheme: &str, accent: &str, reduced_motion: bool) -> String {
    json!({
        "colours": { "accent": accent },
        "scale": 1,
        "appearance": {
            "colorScheme": scheme,
            "accent": accent,
            "contrast": "normal",
            "reducedMotion": reduced_motion,
        },
    })
    .to_string()
}

#[test]
fn appearance_comes_from_the_theme_file() {
    let a = Appearance::parse(&theme_json("dark", "#89b4fa", false)).unwrap();
    assert_eq!(a.color_scheme, 1);
    assert_eq!(a.contrast, 0);
    assert_eq!(a.reduced_motion, 0);
    let (r, g, b) = a.accent;
    // The issue's numbers for the default palette.
    assert_eq!(
        (
            (r * 1000.0).round(),
            (g * 1000.0).round(),
            (b * 1000.0).round()
        ),
        (537.0, 706.0, 980.0)
    );

    let a = Appearance::parse(&theme_json("light", "#1e66f5", true)).unwrap();
    assert_eq!(a.color_scheme, 2);
    assert_eq!(a.reduced_motion, 1);
    let keys: Vec<_> = a.values().into_iter().map(|(k, _)| k).collect();
    assert_eq!(
        keys,
        ["color-scheme", "accent-color", "contrast", "reduced-motion"]
    );
}

#[test]
fn a_bad_appearance_is_refused() {
    assert!(Appearance::parse(&theme_json("dark", "89b4fa", false)).is_err());
    assert!(Appearance::parse(&theme_json("dark", "#89b4f", false)).is_err());
    assert!(Appearance::parse(&theme_json("dusk", "#89b4fa", false)).is_err());
    assert!(Appearance::parse(r#"{ "colours": {} }"#).is_err());
    let mut extra: Value = serde_json::from_str(&theme_json("dark", "#89b4fa", false)).unwrap();
    extra["appearance"]["sparkle"] = json!(true);
    assert!(Appearance::parse(&extra.to_string()).is_err());
}

#[test]
fn namespaces_match_as_the_frontend_matches_them() {
    let m = |patterns: &[&str]| {
        let patterns: Vec<String> = patterns.iter().map(|p| p.to_string()).collect();
        matches(APPEARANCE, &patterns)
    };
    assert!(m(&[]));
    assert!(m(&[""]));
    assert!(m(&["*"]));
    assert!(m(&["org.freedesktop.*"]));
    assert!(m(&["org.gnome.*", "org.freedesktop.appearance"]));
    assert!(!m(&["org.gnome.*"]));
    assert!(!m(&["org.freedesktop"]));
    assert!(!m(&["org.freedesktop.appearance.more"]));
}

/// A backend on a private bus serving `theme` (written to a temp file), and
/// a client's proxy for its Settings.
async fn settings_backend(
    address: &str,
    theme: Option<&str>,
) -> (
    tempfile::TempDir,
    Arc<Settings>,
    Backend,
    zbus::Proxy<'static>,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("theme.json");
    if let Some(theme) = theme {
        std::fs::write(&path, theme).unwrap();
    }
    let settings = Settings::new(path);
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Fixed(None)));
    let builder = zbus::connection::Builder::address(address).unwrap();
    let backend = start(builder, hub, dialogs, settings.clone(), None)
        .await
        .unwrap();
    let client = connect(address).await;
    let proxy = zbus::Proxy::new_owned(client, NAME, PATH, "org.freedesktop.impl.portal.Settings")
        .await
        .unwrap();
    (dir, settings, backend, proxy)
}

type All = HashMap<String, HashMap<String, OwnedValue>>;

async fn read_all(proxy: &zbus::Proxy<'_>, namespaces: &[&str]) -> All {
    proxy.call("ReadAll", &(namespaces,)).await.unwrap()
}

#[tokio::test]
async fn settings_answer_for_appearance_alone() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let theme = theme_json("dark", "#89b4fa", false);
    let (_theme_dir, _settings, _backend, proxy) = settings_backend(&address, Some(&theme)).await;

    let all = read_all(&proxy, &["org.freedesktop.*"]).await;
    let appearance = &all[APPEARANCE];
    assert_eq!(appearance.len(), 4);
    assert_eq!(u32::try_from(&appearance["color-scheme"]).unwrap(), 1);
    assert_eq!(u32::try_from(&appearance["reduced-motion"]).unwrap(), 0);
    let accent: (f64, f64, f64) = appearance["accent-color"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert!((accent.2 - 250.0 / 255.0).abs() < 1e-9);
    assert!(read_all(&proxy, &[]).await.contains_key(APPEARANCE));
    assert!(read_all(&proxy, &["org.gnome.*"]).await.is_empty());

    let scheme: OwnedValue = proxy
        .call("Read", &(APPEARANCE, "color-scheme"))
        .await
        .unwrap();
    assert_eq!(u32::try_from(&scheme).unwrap(), 1);

    // Anything else is gtk's: NotFound sends the frontend on to it.
    for (namespace, key) in [
        ("org.gnome.desktop.interface", "font-name"),
        (APPEARANCE, "sparkle"),
    ] {
        let err = proxy
            .call::<_, _, OwnedValue>("Read", &(namespace, key))
            .await
            .unwrap_err();
        let zbus::Error::MethodError(name, _, _) = err else {
            panic!("not a method error: {err}");
        };
        assert_eq!(name.as_str(), "org.freedesktop.portal.Error.NotFound");
    }

    let version: u32 = proxy.get_property("version").await.unwrap();
    assert_eq!(version, 1);
}

#[tokio::test]
async fn a_reload_signals_what_changed() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let theme = theme_json("dark", "#89b4fa", false);
    let (theme_dir, settings, _backend, proxy) = settings_backend(&address, Some(&theme)).await;
    let mut changes = proxy.receive_signal("SettingChanged").await.unwrap();

    // Nothing changed: nothing is signalled.
    assert!(settings.reload().await.unwrap().is_empty());

    // A light palette: the scheme and the accent change, nothing else.
    let path = theme_dir.path().join("theme.json");
    std::fs::write(&path, theme_json("light", "#1e66f5", false)).unwrap();
    assert_eq!(
        settings.reload().await.unwrap(),
        ["color-scheme", "accent-color"]
    );
    let mut seen = Vec::new();
    for _ in 0..2 {
        let message = tokio::time::timeout(Duration::from_secs(5), changes.next())
            .await
            .expect("a SettingChanged")
            .unwrap();
        let (namespace, key, value): (String, String, OwnedValue) =
            message.body().deserialize().unwrap();
        assert_eq!(namespace, APPEARANCE);
        seen.push((key, value));
    }
    assert_eq!(seen[0].0, "color-scheme");
    assert_eq!(u32::try_from(&seen[0].1).unwrap(), 2);
    assert_eq!(seen[1].0, "accent-color");
    let all = read_all(&proxy, &[APPEARANCE]).await;
    assert_eq!(u32::try_from(&all[APPEARANCE]["color-scheme"]).unwrap(), 2);

    // A broken file leaves the values as they were.
    std::fs::write(&path, "{").unwrap();
    assert!(settings.reload().await.is_err());
    let all = read_all(&proxy, &[APPEARANCE]).await;
    assert_eq!(u32::try_from(&all[APPEARANCE]["color-scheme"]).unwrap(), 2);
}

#[tokio::test]
async fn without_a_theme_file_settings_serve_nothing() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (theme_dir, settings, _backend, proxy) = settings_backend(&address, None).await;
    assert!(read_all(&proxy, &[]).await.is_empty());
    assert!(proxy
        .call::<_, _, OwnedValue>("Read", &(APPEARANCE, "color-scheme"))
        .await
        .is_err());

    // The file appears (the first switch): every key is new.
    std::fs::write(
        theme_dir.path().join("theme.json"),
        theme_json("dark", "#89b4fa", true),
    )
    .unwrap();
    assert_eq!(settings.reload().await.unwrap().len(), 4);
    let all = read_all(&proxy, &[]).await;
    assert_eq!(
        u32::try_from(&all[APPEARANCE]["reduced-motion"]).unwrap(),
        1
    );
}
