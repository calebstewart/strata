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

/// "Always use this" kept nowhere.
fn no_defaults() -> Arc<chooser::Defaults> {
    Arc::new(chooser::Defaults { mimeapps: None })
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

/// Which apps are sandboxed: not by what this machine has installed.
pub(crate) fn sandboxes() -> SandboxOf {
    Arc::new(|app| match app {
        "" | "discord" => Sandbox::No,
        "org.example.Gone" => Sandbox::Unknown,
        _ => Sandbox::Yes,
    })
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

#[tokio::test(start_paused = true)]
async fn a_shell_that_goes_away_leaves_the_dialog_to_the_timeout() {
    let (hub, dialogs) = dialogs();
    let d = dialogs.clone();
    let asked = tokio::spawn(async move { d.ask(access("")).await });
    let id = listed(&hub).await;
    let shell = dialog::open_peer();
    dialogs.take(id, shell.clone()).unwrap();
    tokio::time::sleep(dialog::SHOWN_TIMEOUT * 3).await;
    assert!(!asked.is_finished());
    // `systemctl --user stop strata-shell`: nobody shows it any more.
    shell.close();
    tokio::time::sleep(dialog::SHOWN_TIMEOUT / 2).await;
    assert!(!asked.is_finished());
    tokio::time::sleep(dialog::SHOWN_TIMEOUT).await;
    assert!(asked.is_finished());
    assert_eq!(asked.await.unwrap(), Answer::other());
    assert_eq!(part(&hub, "portalDialogs"), json!([]));
}

#[tokio::test(start_paused = true)]
async fn a_shell_that_comes_back_in_time_takes_the_dialog_again() {
    let (hub, dialogs) = dialogs();
    let d = dialogs.clone();
    let asked = tokio::spawn(async move { d.ask(access("")).await });
    let id = listed(&hub).await;
    let crashed = dialog::open_peer();
    dialogs.take(id, crashed.clone()).unwrap();
    tokio::task::yield_now().await;
    crashed.close();
    tokio::time::sleep(dialog::SHOWN_TIMEOUT / 2).await;
    dialogs.take(id, dialog::open_peer()).unwrap();
    tokio::time::sleep(dialog::SHOWN_TIMEOUT * 3).await;
    assert!(!asked.is_finished());
    assert!(dialogs.answer(id, 1, Map::new()).unwrap());
    assert_eq!(asked.await.unwrap().response, 1);
}

#[tokio::test(start_paused = true)]
async fn a_dialog_stays_taken_while_any_taker_is_connected() {
    let (hub, dialogs) = dialogs();
    let d = dialogs.clone();
    let asked = tokio::spawn(async move { d.ask(access("")).await });
    let id = listed(&hub).await;
    let (first, second) = (dialog::open_peer(), dialog::open_peer());
    dialogs.take(id, first.clone()).unwrap();
    dialogs.take(id, second.clone()).unwrap();
    // Taking it twice changes nothing.
    dialogs.take(id, first.clone()).unwrap();
    tokio::task::yield_now().await;
    first.close();
    tokio::time::sleep(dialog::SHOWN_TIMEOUT * 3).await;
    assert!(!asked.is_finished());
    second.close();
    tokio::time::sleep(dialog::SHOWN_TIMEOUT * 2).await;
    assert_eq!(asked.await.unwrap(), Answer::other());
}

#[tokio::test(start_paused = true)]
async fn a_closed_client_does_not_take_a_dialog() {
    let (hub, dialogs) = dialogs();
    let d = dialogs.clone();
    let asked = tokio::spawn(async move { d.ask(access("")).await });
    let id = listed(&hub).await;
    let gone = dialog::open_peer();
    gone.close();
    dialogs.take(id, gone).unwrap();
    tokio::time::sleep(dialog::SHOWN_TIMEOUT * 2).await;
    assert_eq!(asked.await.unwrap(), Answer::other());
}

#[tokio::test(start_paused = true)]
async fn visible_before_shown_takes_the_dialog() {
    let (hub, dialogs) = dialogs();
    let d = dialogs.clone();
    let asked = tokio::spawn(async move { d.ask(access("")).await });
    let id = listed(&hub).await;
    let shell = dialog::open_peer();
    assert!(!dialogs.is_visible(id));
    dialogs.visible(id, true, shell.clone()).unwrap();
    assert!(dialogs.is_visible(id));
    tokio::time::sleep(dialog::SHOWN_TIMEOUT * 3).await;
    assert!(!asked.is_finished());
    // Out of sight (behind a newer card) is still taken.
    dialogs.visible(id, false, shell.clone()).unwrap();
    assert!(!dialogs.is_visible(id));
    tokio::time::sleep(dialog::SHOWN_TIMEOUT * 3).await;
    assert!(!asked.is_finished());
    assert!(dialogs.visible(id + 1, true, shell).is_err());
    assert!(dialogs.answer(id, 1, Map::new()).unwrap());
    assert_eq!(asked.await.unwrap().response, 1);
}

#[tokio::test(start_paused = true)]
async fn on_shown_runs_once_a_shell_takes_the_dialog() {
    let (hub, dialogs) = dialogs();
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let d = dialogs.clone();
    let asked = tokio::spawn(async move {
        d.ask_watched(
            access(""),
            |_| {},
            move || {
                c.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
    });
    let id = listed(&hub).await;
    tokio::task::yield_now().await;
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let crashed = dialog::open_peer();
    dialogs.take(id, crashed.clone()).unwrap();
    tokio::task::yield_now().await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    crashed.close();
    tokio::task::yield_now().await;
    dialogs.take(id, dialog::open_peer()).unwrap();
    tokio::task::yield_now().await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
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
    let capture = FakeCapture::new();
    let first = start(
        builder,
        hub.clone(),
        dialogs.clone(),
        settings.clone(),
        None,
        capture.clone(),
        None,
        None,
        None,
        no_defaults(),
        None,
        sandboxes(),
        Default::default(),
    )
    .await;
    assert!(first.is_some());
    assert_eq!(part(&hub, "portals"), json!({ "server": "owned" }));

    let other = Arc::new(StateHub::new());
    let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
    assert!(start(
        builder,
        other.clone(),
        dialogs,
        settings,
        None,
        capture,
        None,
        None,
        None,
        no_defaults(),
        None,
        sandboxes(),
        Default::default(),
    )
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
    let backend = start(
        builder,
        hub,
        dialogs,
        settings.clone(),
        None,
        FakeCapture::new(),
        None,
        None,
        None,
        no_defaults(),
        None,
        sandboxes(),
        Default::default(),
    )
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

// Screenshot (#292).

use super::screenshot::{parse_rgb, picked, target, Capture, Rgb, AVAILABLE_TARGETS, VERSION};
use crate::screenshot::Target;
use std::sync::Mutex;

/// What a fake capture answers, and what it was asked for.
pub(crate) struct FakeCapture {
    shot: Mutex<Result<Option<String>, String>>,
    color: Mutex<Result<Option<Rgb>, String>>,
    asked: Mutex<Vec<Target>>,
    /// Never answers: for Close.
    hang: std::sync::atomic::AtomicBool,
}

impl FakeCapture {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            shot: Mutex::new(Ok(Some(
                "file:///run/user/1000/strata/screenshots/a.png".into(),
            ))),
            color: Mutex::new(Ok(Some((1.0, 0.5, 0.0)))),
            asked: Mutex::new(Vec::new()),
            hang: Default::default(),
        })
    }
}

impl Capture for FakeCapture {
    fn screenshot(&self, target: Target) -> BoxFuture<'_, Result<Option<String>, String>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push(target);
            if self.hang.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            self.shot.lock().unwrap().clone()
        })
    }

    fn pick_color(&self) -> BoxFuture<'_, Result<Option<Rgb>, String>> {
        Box::pin(async move { self.color.lock().unwrap().clone() })
    }
}

fn options(pairs: &[(&str, OwnedValue)]) -> HashMap<String, OwnedValue> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.try_clone().unwrap()))
        .collect()
}

#[test]
fn targets_come_from_the_options() {
    let t = |pairs: &[(&str, OwnedValue)]| target(&options(pairs));
    assert_eq!(t(&[]), Some(Target::Screen));
    assert_eq!(t(&[("interactive", false.into())]), Some(Target::Screen));
    assert_eq!(t(&[("interactive", true.into())]), Some(Target::Region));
    assert_eq!(t(&[("target", 1u32.into())]), Some(Target::Screen));
    assert_eq!(t(&[("target", 2u32.into())]), Some(Target::Region));
    assert_eq!(t(&[("target", 4u32.into())]), Some(Target::Region));
    assert_eq!(t(&[("target", 8u32.into())]), Some(Target::Window));
    // The target wins over interactive.
    assert_eq!(
        t(&[("interactive", true.into()), ("target", 8u32.into())]),
        Some(Target::Window)
    );
    assert_eq!(t(&[("target", 3u32.into())]), None);
    assert_eq!(t(&[("target", 16u32.into())]), None);
    assert_eq!(
        t(&[(
            "target",
            OwnedValue::try_from(zbus::zvariant::Value::from("screen")).unwrap()
        )]),
        None
    );
}

#[test]
fn hyprpicker_output_is_read_as_srgb() {
    assert_eq!(parse_rgb("255 0 51\n"), Some((1.0, 0.0, 0.2)));
    assert_eq!(parse_rgb("[LOG] picking\n0 255 0\n"), Some((0.0, 1.0, 0.0)));
    assert_eq!(parse_rgb(""), None);
    assert_eq!(parse_rgb("256 0 0\n"), None);
    assert_eq!(parse_rgb("1 2\n"), None);
    assert_eq!(parse_rgb("#ff0000\n"), None);
}

#[test]
fn hyprpickers_exit_says_picked_cancelled_or_failed() {
    assert_eq!(picked(Some(0), "255 0 51\n"), Ok(Some((1.0, 0.0, 0.2))));
    // Escape.
    assert_eq!(picked(Some(2), ""), Ok(None));
    assert_eq!(picked(Some(0), ""), Ok(None));
    // Its errors (no Wayland display, no screencopy), or a signal.
    assert_eq!(picked(Some(1), ""), Err(()));
    assert_eq!(picked(None, ""), Err(()));
}

async fn screenshot_backend(address: &str, capture: Arc<FakeCapture>) -> (Backend, Connection) {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Fixed(None)));
    let builder = zbus::connection::Builder::address(address).unwrap();
    let backend = start(
        builder,
        hub,
        dialogs,
        Settings::new(PathBuf::new()),
        None,
        capture,
        None,
        None,
        None,
        no_defaults(),
        None,
        sandboxes(),
        Default::default(),
    )
    .await
    .unwrap();
    (backend, connect(address).await)
}

const SCREENSHOT: &str = "org.freedesktop.impl.portal.Screenshot";

async fn shoot(
    client: &Connection,
    method: &str,
    handle: &str,
    opts: HashMap<String, OwnedValue>,
) -> (u32, HashMap<String, OwnedValue>) {
    let proxy = zbus::Proxy::new(client, NAME, PATH, SCREENSHOT)
        .await
        .unwrap();
    proxy
        .call(method, &(path(handle), "org.example.App", "", opts))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_screenshot_returns_its_uri() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let capture = FakeCapture::new();
    let (backend, client) = screenshot_backend(&address, capture.clone()).await;
    let proxy = zbus::Proxy::new(&client, NAME, PATH, SCREENSHOT)
        .await
        .unwrap();
    assert_eq!(
        proxy.get_property::<u32>("AvailableTargets").await.unwrap(),
        AVAILABLE_TARGETS
    );
    assert_eq!(proxy.get_property::<u32>("version").await.unwrap(), VERSION);

    let handle = "/org/freedesktop/portal/desktop/request/1_1/s";
    let (code, results) = shoot(
        &client,
        "Screenshot",
        handle,
        options(&[("target", 8u32.into())]),
    )
    .await;
    assert_eq!(code, 0);
    assert_eq!(
        String::try_from(results["uri"].try_clone().unwrap()).unwrap(),
        "file:///run/user/1000/strata/screenshots/a.png"
    );
    assert_eq!(*capture.asked.lock().unwrap(), vec![Target::Window]);
    assert_eq!(told(&backend, &client).as_deref(), Some("org.example.App"));
    // The request went with the call.
    assert!(call(&client, &backend.connection, handle, REQUEST)
        .await
        .is_err());

    *capture.shot.lock().unwrap() = Ok(None);
    let (code, results) = shoot(&client, "Screenshot", handle, options(&[])).await;
    assert_eq!((code, results.len()), (1, 0));

    *capture.shot.lock().unwrap() = Err("busy".into());
    let (code, _) = shoot(&client, "Screenshot", handle, options(&[])).await;
    assert_eq!(code, 2);

    // A target strata does not offer is not captured.
    capture.asked.lock().unwrap().clear();
    let (code, _) = shoot(
        &client,
        "Screenshot",
        handle,
        options(&[("target", 16u32.into())]),
    )
    .await;
    assert_eq!(code, 2);
    assert!(capture.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn close_ends_a_screenshot() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let capture = FakeCapture::new();
    capture.hang.store(true, Ordering::SeqCst);
    let (backend, client) = screenshot_backend(&address, capture).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/c";
    let c = client.clone();
    let shot = tokio::spawn(async move { shoot(&c, "Screenshot", handle, options(&[])).await });
    close_when_exported(&client, &backend.connection, handle, REQUEST).await;
    assert_eq!(shot.await.unwrap().0, 2);
}

#[tokio::test]
async fn pick_color_returns_the_colour() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let capture = FakeCapture::new();
    let (backend, client) = screenshot_backend(&address, capture.clone()).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/p";
    let (code, results) = shoot(&client, "PickColor", handle, options(&[])).await;
    assert_eq!(code, 0);
    assert_eq!(told(&backend, &client).as_deref(), Some("org.example.App"));
    let color: (f64, f64, f64) = results["color"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(color, (1.0, 0.5, 0.0));

    *capture.color.lock().unwrap() = Ok(None);
    assert_eq!(shoot(&client, "PickColor", handle, options(&[])).await.0, 1);
    *capture.color.lock().unwrap() = Err("no hyprpicker".into());
    assert_eq!(shoot(&client, "PickColor", handle, options(&[])).await.0, 2);
}

// Access (#291).

use super::access::{Choice, Dialog};
use super::permissions::sandbox::{Sandbox, SandboxOf};

type RawChoices = Vec<(String, String, Vec<(String, String)>, String)>;

fn s(v: &str) -> String {
    v.to_owned()
}

fn owned(v: zbus::zvariant::Value<'_>) -> OwnedValue {
    OwnedValue::try_from(v).unwrap()
}

fn access_options(choices: RawChoices) -> HashMap<String, OwnedValue> {
    let mut options = HashMap::new();
    options.insert(s("grant_label"), owned("Allow".into()));
    options.insert(s("deny_label"), owned("Don't Allow".into()));
    options.insert(s("icon"), owned("camera-web-symbolic".into()));
    options.insert(s("modal"), owned(false.into()));
    options.insert(s("choices"), owned(choices.into()));
    options
}

fn remember_and_scope() -> RawChoices {
    vec![
        (s("remember"), s("Remember this choice"), vec![], s("true")),
        (
            s("scope"),
            s("Apply to"),
            vec![
                (s("session"), s("This session")),
                (s("always"), s("Always")),
            ],
            s("always"),
        ),
    ]
}

#[test]
fn an_access_dialog_reads_its_options() {
    let d = Dialog::new(
        s("Allow?"),
        s("Sub"),
        s("Body"),
        &access_options(remember_and_scope()),
    );
    assert_eq!(d.grant_label, "Allow");
    assert_eq!(d.deny_label, "Don't Allow");
    assert_eq!(d.icon, "camera-web-symbolic");
    assert!(!d.modal);
    assert_eq!(d.choices.len(), 2);
    assert_eq!(
        d.view(),
        json!({
            "title": "Allow?", "subtitle": "Sub", "body": "Body",
            "grantLabel": "Allow", "denyLabel": "Don't Allow",
            "icon": "camera-web-symbolic", "modal": false,
            "choices": [
                { "id": "remember", "label": "Remember this choice", "options": [], "initial": "true" },
                { "id": "scope", "label": "Apply to", "options": [
                    { "id": "session", "label": "This session" },
                    { "id": "always", "label": "Always" }
                ], "initial": "always" }
            ],
            "advisory": false
        })
    );

    // Without options: the defaults, and no choices.
    let bare = Dialog::new(s("T"), s(""), s(""), &HashMap::new());
    assert_eq!(
        (bare.grant_label.as_str(), bare.deny_label.as_str()),
        ("Allow", "Deny")
    );
    assert!(bare.modal);
    assert!(bare.choices.is_empty());
}

#[test]
fn access_initial_values_are_ones_the_choice_allows() {
    let d = Dialog::new(
        s("T"),
        s(""),
        s(""),
        &access_options(vec![
            (s("a"), s("A"), vec![], s("")),
            (
                s("b"),
                s("B"),
                vec![(s("x"), s("X")), (s("y"), s("Y"))],
                s("nope"),
            ),
            // The same id again is dropped.
            (s("a"), s("Again"), vec![], s("true")),
        ]),
    );
    assert_eq!(
        d.choices,
        vec![
            Choice {
                id: s("a"),
                label: s("A"),
                options: vec![],
                initial: s("false")
            },
            Choice {
                id: s("b"),
                label: s("B"),
                options: vec![(s("x"), s("X")), (s("y"), s("Y"))],
                initial: s("x"),
            },
        ]
    );
}

#[test]
fn access_answers_are_checked() {
    let d = Dialog::new(s("T"), s(""), s(""), &access_options(remember_and_scope()));
    let results = |v: Value| v.as_object().unwrap().clone();
    // Unanswered choices keep their initial values.
    assert_eq!(
        d.chosen(&Map::new()),
        vec![(s("remember"), s("true")), (s("scope"), s("always"))]
    );
    assert_eq!(
        d.chosen(&results(
            json!({ "choices": { "remember": "false", "scope": "session" } })
        )),
        vec![(s("remember"), s("false")), (s("scope"), s("session"))]
    );
    // Values the choice does not allow, and ids it did not send, are not taken.
    assert_eq!(
        d.chosen(&results(
            json!({ "choices": { "remember": "yes", "scope": "forever", "other": "x" } })
        )),
        vec![(s("remember"), s("true")), (s("scope"), s("always"))]
    );

    let granted = d.response(Answer {
        response: 0,
        results: Map::new(),
    });
    let Response::Success(r) = granted else {
        panic!("not granted")
    };
    let chosen: Vec<(String, String)> = r["choices"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(
        chosen,
        vec![(s("remember"), s("true")), (s("scope"), s("always"))]
    );
    assert_eq!(
        d.response(Answer {
            response: 1,
            results: Map::new()
        }),
        Response::Cancelled
    );
    assert_eq!(d.response(Answer::other()), Response::Other);
    // No choices, no `choices` result.
    let bare = Dialog::new(s("T"), s(""), s(""), &HashMap::new());
    assert_eq!(
        bare.response(Answer {
            response: 0,
            results: Map::new()
        }),
        Response::Success(HashMap::new())
    );
}

/// A backend on a private bus, the hub its dialogs are listed in, and a
/// client connection.
async fn access_backend(address: &str) -> (Arc<StateHub>, Arc<Dialogs>, Backend, Connection) {
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Fixed(Some("DP-1"))));
    let builder = zbus::connection::Builder::address(address).unwrap();
    let backend = start(
        builder,
        hub.clone(),
        dialogs.clone(),
        Settings::new(PathBuf::new()),
        None,
        FakeCapture::new(),
        None,
        None,
        None,
        no_defaults(),
        None,
        sandboxes(),
        Default::default(),
    )
    .await
    .unwrap();
    (hub, dialogs, backend, connect(address).await)
}

type Reply = (u32, HashMap<String, OwnedValue>);

/// The app id a call from `frontend` told of the connection its handle
/// names, `:1.1` in these tests.
fn told(backend: &Backend, frontend: &Connection) -> Option<String> {
    backend
        .callers
        .get(frontend.unique_name().unwrap().as_str(), ":1.1")
}

/// As [`listed`], for a dialog asked over the bus: waits in time, not
/// turns, since the call crosses dbus-daemon.
async fn listed_from_bus(hub: &StateHub) -> u64 {
    for _ in 0..400 {
        if let Some(id) = part(hub, "portalDialogs")[0]["id"].as_u64() {
            return id;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no dialog listed");
}

async fn access_dialog(client: Connection, handle: &'static str, choices: RawChoices) -> Reply {
    access_dialog_from(client, handle, "org.chromium.Chromium", choices).await
}

async fn access_dialog_from(
    client: Connection,
    handle: &'static str,
    app_id: &'static str,
    choices: RawChoices,
) -> Reply {
    let proxy = zbus::Proxy::new_owned(client, NAME, PATH, "org.freedesktop.impl.portal.Access")
        .await
        .unwrap();
    proxy
        .call(
            "AccessDialog",
            &(
                path(handle),
                app_id,
                "wayland:abc",
                "Allow Chromium to Use the Camera?",
                "Chromium wants to access camera devices.",
                "",
                access_options(choices),
            ),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn an_access_dialog_is_answered_through_the_shell() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (hub, dialogs, backend, client) = access_backend(&address).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/cam";
    let call = tokio::spawn(access_dialog(client.clone(), handle, remember_and_scope()));
    let id = listed_from_bus(&hub).await;
    // Known while the card is still up.
    assert_eq!(
        told(&backend, &client).as_deref(),
        Some("org.chromium.Chromium")
    );
    let view = &part(&hub, "portalDialogs")[0];
    assert_eq!(view["kind"], "access");
    assert_eq!(view["appId"], "org.chromium.Chromium");
    assert_eq!(view["monitor"], "DP-1");
    assert_eq!(view["body"]["title"], "Allow Chromium to Use the Camera?");
    assert_eq!(view["body"]["choices"][1]["initial"], "always");

    dialogs.shown(id).unwrap();
    let results = json!({ "choices": { "remember": "false" } });
    assert!(dialogs
        .answer(id, 0, results.as_object().unwrap().clone())
        .unwrap());
    let (code, results) = call.await.unwrap();
    assert_eq!(code, 0);
    let chosen: Vec<(String, String)> = results["choices"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(
        chosen,
        vec![(s("remember"), s("false")), (s("scope"), s("always"))]
    );
    assert_eq!(part(&hub, "portalDialogs"), json!([]));
}

#[tokio::test]
async fn an_access_dialog_says_when_a_denial_does_not_bind_the_app() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (hub, dialogs, _backend, client) = access_backend(&address).await;
    for (app, handle, advisory) in [
        (
            "org.chromium.Chromium",
            "/org/freedesktop/portal/desktop/request/1_1/flatpak",
            false,
        ),
        (
            "discord",
            "/org/freedesktop/portal/desktop/request/1_1/host",
            true,
        ),
        // Every host app the portal cannot identify.
        (
            "",
            "/org/freedesktop/portal/desktop/request/1_1/unidentified",
            true,
        ),
        // Not known to be sandboxed: not promised to be held.
        (
            "org.example.Gone",
            "/org/freedesktop/portal/desktop/request/1_1/gone",
            true,
        ),
    ] {
        let call = tokio::spawn(access_dialog_from(client.clone(), handle, app, vec![]));
        let id = listed_from_bus(&hub).await;
        let view = &part(&hub, "portalDialogs")[0];
        assert_eq!(view["appId"], app);
        assert_eq!(view["body"]["advisory"], advisory, "{app}");
        // The frontend's words are left as they are.
        assert_eq!(view["body"]["body"], "", "{app}");
        assert!(dialogs.answer(id, 1, Map::new()).unwrap());
        // The answer is the same: only the card says more.
        assert_eq!(call.await.unwrap(), (1, HashMap::new()));
    }
}

#[tokio::test]
async fn a_denied_access_dialog_answers_1() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (hub, dialogs, _backend, client) = access_backend(&address).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/deny";
    let call = tokio::spawn(access_dialog(client, handle, vec![]));
    let id = listed_from_bus(&hub).await;
    dialogs.shown(id).unwrap();
    assert!(dialogs.answer(id, 1, Map::new()).unwrap());
    assert_eq!(call.await.unwrap(), (1, HashMap::new()));
}

#[tokio::test]
async fn closing_an_access_request_takes_the_card_down() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let (hub, dialogs, backend, client) = access_backend(&address).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/close";
    let call = tokio::spawn(access_dialog(client.clone(), handle, vec![]));
    let id = listed_from_bus(&hub).await;
    dialogs.shown(id).unwrap();
    close_when_exported(&client, &backend.connection, handle, REQUEST).await;
    assert_eq!(call.await.unwrap().0, 2);
    assert_eq!(part(&hub, "portalDialogs"), json!([]));
    assert!(!dialogs.answer(id, 0, Map::new()).unwrap());
}

// --- GlobalShortcuts (#293), over the bus ---------------------------------

struct NoBinds;

impl shortcuts::Binder for NoBinds {
    fn binds(&self) -> shortcuts::BoxFuture<'_, Result<Vec<shortcuts::LiveBind>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn bind<'a>(
        &'a self,
        _name: u64,
        _trigger: &'a shortcuts::keys::Trigger,
        _description: &'a str,
    ) -> shortcuts::BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn unbind<'a>(
        &'a self,
        _name: u64,
        _trigger: &'a shortcuts::keys::Trigger,
    ) -> shortcuts::BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn capture(&self, _on: bool) -> shortcuts::BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

struct NoKeys;

impl shortcuts::Keys for NoKeys {
    fn register(&self, _name: u64, _description: &str, _trigger: &str) {}
    fn unregister(&self, _name: u64) {}
    fn connected(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn global_shortcuts_are_bound_and_activated_over_the_bus() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Fixed(None)));
    let core = shortcuts::Shortcuts::new(None, hub.clone(), Arc::new(NoBinds), Arc::new(NoKeys));
    let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
    let backend = start(
        builder,
        hub.clone(),
        dialogs.clone(),
        Settings::new(PathBuf::new()),
        None,
        FakeCapture::new(),
        Some(core.clone()),
        None,
        None,
        no_defaults(),
        None,
        sandboxes(),
        Default::default(),
    )
    .await
    .unwrap();
    let client = connect(&address).await;
    let proxy = zbus::Proxy::new_owned(
        client.clone(),
        NAME,
        PATH,
        "org.freedesktop.impl.portal.GlobalShortcuts",
    )
    .await
    .unwrap();
    assert_eq!(proxy.get_property::<u32>("version").await.unwrap(), 2);

    let session = "/org/freedesktop/portal/desktop/session/1_1/gs";
    let created: Reply = proxy
        .call(
            "CreateSession",
            &(
                path("/org/freedesktop/portal/desktop/request/1_1/c"),
                path(session),
                "",
                HashMap::<String, OwnedValue>::new(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(created.0, 0);
    // An app the frontend found no id for.
    assert_eq!(told(&backend, &client).as_deref(), Some(""));

    let mut options: HashMap<String, OwnedValue> = HashMap::new();
    options.insert(
        "description".into(),
        OwnedValue::try_from(zbus::zvariant::Value::from("Push to talk")).unwrap(),
    );
    options.insert(
        "preferred_trigger".into(),
        OwnedValue::try_from(zbus::zvariant::Value::from("CTRL+SHIFT+m")).unwrap(),
    );
    let shortcuts_arg = vec![("ptt".to_owned(), options)];
    let p = proxy.clone();
    let call = tokio::spawn(async move {
        let reply: Reply = p
            .call(
                "BindShortcuts",
                &(
                    path("/org/freedesktop/portal/desktop/request/1_1/b"),
                    path(session),
                    shortcuts_arg,
                    "",
                    HashMap::<String, OwnedValue>::new(),
                ),
            )
            .await
            .unwrap();
        reply
    });
    let id = listed_from_bus(&hub).await;
    assert_eq!(part(&hub, "portalDialogs")[0]["kind"], "shortcuts");
    dialogs.shown(id).unwrap();
    let mut results = Map::new();
    results.insert("shortcuts".into(), json!({ "ptt": "CTRL + SHIFT + M" }));
    dialogs.answer(id, 0, results).unwrap();
    let (response, results) = call.await.unwrap();
    assert_eq!(response, 0);
    let bound: Vec<(String, HashMap<String, OwnedValue>)> = results["shortcuts"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(bound[0].0, "ptt");
    let trigger: String = bound[0].1["trigger_description"]
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(trigger, "Ctrl+Shift+M");

    let listed: Reply = proxy
        .call(
            "ListShortcuts",
            &(
                path("/org/freedesktop/portal/desktop/request/1_1/l"),
                path(session),
            ),
        )
        .await
        .unwrap();
    assert_eq!(listed.0, 0);

    // A press: Activated, to the client listening.
    let mut activated = proxy.receive_signal("Activated").await.unwrap();
    let name = core.find("", Some("ptt"))[0];
    core.key(name, true, 42).await;
    let msg = tokio::time::timeout(Duration::from_secs(5), activated.next())
        .await
        .unwrap()
        .unwrap();
    let (s, id, ts, _): (OwnedObjectPath, String, u64, HashMap<String, OwnedValue>) =
        msg.body().deserialize().unwrap();
    assert_eq!((s.as_str(), id.as_str(), ts), (session, "ptt", 42));
}

// --- AppChooser (#294) ------------------------------------------------------

fn chooser_options(pairs: &[(&str, &str)]) -> HashMap<String, OwnedValue> {
    pairs
        .iter()
        .map(|(k, v)| (s(k), owned((*v).into())))
        .collect()
}

fn pdf_options() -> HashMap<String, OwnedValue> {
    chooser_options(&[
        ("content_type", "application/pdf"),
        ("filename", "report.pdf"),
        ("uri", "file:///home/me/report.pdf"),
        ("last_choice", "org.gnome.Papers"),
    ])
}

fn answer(response: u32, results: Value) -> Answer {
    Answer {
        response,
        results: results.as_object().cloned().unwrap_or_default(),
    }
}

#[test]
fn a_chooser_reads_its_options() {
    let choices = vec![
        s("org.gnome.Papers"),
        s("firefox.desktop"),
        s("firefox"),
        s(""),
        s("okular"),
    ];
    let c = chooser::Chooser::new(choices, &pdf_options(), |t| format!("label of {t}"));
    assert_eq!(
        c.view(),
        json!({
            "choices": ["org.gnome.Papers", "firefox", "okular"],
            "lastChoice": "org.gnome.Papers",
            "contentType": "application/pdf",
            "typeLabel": "label of application/pdf",
            "filename": "report.pdf",
            "uri": "file:///home/me/report.pdf",
        })
    );
    // Wrong types and missing keys are empty; no type, no label.
    let mut odd = HashMap::new();
    odd.insert(s("filename"), owned(3u32.into()));
    let c = chooser::Chooser::new(vec![], &odd, |_| s("never"));
    assert_eq!(c.filename, "");
    assert_eq!(c.type_label, "");
}

#[test]
fn a_chooser_answer_names_an_app_it_can_open() {
    use chooser::{chosen, response};
    let a = answer(0, json!({ "choice": "org.gnome.Papers", "always": true }));
    assert_eq!(chosen(&a), Some((s("org.gnome.Papers"), true)));
    let Response::Success(results) = response(&a) else {
        panic!("not a success");
    };
    let choice: String = results["choice"].try_clone().unwrap().try_into().unwrap();
    assert_eq!(choice, "org.gnome.Papers");
    assert_eq!(results.len(), 1);
    // `.desktop` is dropped; `always` must be true itself.
    assert_eq!(
        chosen(&answer(
            0,
            json!({ "choice": "firefox.desktop", "always": "yes" })
        )),
        Some((s("firefox"), false))
    );
    // No app, or one that is no desktop id, is no answer.
    for bad in [
        json!({}),
        json!({ "choice": "" }),
        json!({ "choice": "../../bin/sh" }),
        json!({ "choice": "a b" }),
        json!({ "choice": 3 }),
    ] {
        let a = answer(0, bad);
        assert_eq!(chosen(&a), None);
        assert_eq!(response(&a), Response::Other);
    }
    assert_eq!(
        response(&answer(1, json!({ "choice": "firefox" }))),
        Response::Cancelled
    );
    assert_eq!(chosen(&answer(1, json!({ "choice": "firefox" }))), None);
    assert_eq!(response(&Answer::other()), Response::Other);
}

#[test]
fn a_type_is_named_by_shared_mime_info() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    std::fs::create_dir_all(second.join("mime/application")).unwrap();
    std::fs::write(
        second.join("mime/application/pdf.xml"),
        r#"<?xml version="1.0" encoding="utf-8"?>
<mime-type xmlns="http://www.freedesktop.org/standards/shared-mime-info" type="application/pdf">
  <!--Created automatically by update-mime-database. DO NOT EDIT!-->
  <comment>PDF document</comment>
  <comment xml:lang="de">PDF-Dokument</comment>
</mime-type>"#,
    )
    .unwrap();
    let dirs = vec![first, second];
    assert_eq!(
        chooser::type_label("application/pdf", &dirs),
        "PDF document"
    );
    assert_eq!(
        chooser::type_label("x-scheme-handler/zoommtg", &dirs),
        "zoommtg link"
    );
    // Unknown, or no `type/subtype`: the type itself.
    assert_eq!(
        chooser::type_label("text/x-unknown", &dirs),
        "text/x-unknown"
    );
    assert_eq!(
        chooser::type_label("../../etc/passwd", &dirs),
        "../../etc/passwd"
    );
    assert_eq!(
        chooser::type_label("application/../pdf", &dirs),
        "application/../pdf"
    );
}

#[test]
fn a_default_is_set_and_everything_else_kept() {
    use chooser::set_default;
    assert_eq!(
        set_default("", "application/pdf", "papers.desktop"),
        "[Default Applications]\napplication/pdf=papers.desktop;\n"
    );
    // Replaced in place, the other entries and sections kept.
    let text = "# mine\n[Added Associations]\napplication/pdf=gimp.desktop;\n\n[Default Applications]\ntext/plain=zed.desktop;\napplication/pdf=okular.desktop;\n";
    assert_eq!(
        set_default(text, "application/pdf", "papers.desktop"),
        "# mine\n[Added Associations]\napplication/pdf=gimp.desktop;\n\n[Default Applications]\ntext/plain=zed.desktop;\napplication/pdf=papers.desktop;\n"
    );
    // Added at the end of the section, before the next one.
    let text = "[Default Applications]\ntext/plain=zed.desktop;\n\n[Removed Associations]\nimage/png=gimp.desktop;\n";
    assert_eq!(
        set_default(text, "image/png", "loupe.desktop"),
        "[Default Applications]\ntext/plain=zed.desktop;\nimage/png=loupe.desktop;\n\n[Removed Associations]\nimage/png=gimp.desktop;\n"
    );
    // A section of its own after the others.
    assert_eq!(
        set_default("[Added Associations]\nimage/png=gimp.desktop;\n\n", "image/png", "loupe.desktop"),
        "[Added Associations]\nimage/png=gimp.desktop;\n\n[Default Applications]\nimage/png=loupe.desktop;\n"
    );
}

#[test]
fn a_default_is_written_to_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config/strata-mimeapps.list");
    chooser::write_default(&path, "application/pdf", "org.gnome.Papers").unwrap();
    chooser::write_default(&path, "text/plain", "zed").unwrap();
    chooser::write_default(&path, "application/pdf", "okular").unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[Default Applications]\napplication/pdf=okular.desktop;\ntext/plain=zed.desktop;\n"
    );
    assert!(!path.with_extension("list.tmp").exists());
}

type SetCall = (String, bool, String, String, Vec<String>);

/// The permission store, as the frontend's xdg-permission-store serves it.
struct FakeStore {
    existing: HashMap<String, Vec<String>>,
    set: Arc<std::sync::Mutex<Vec<SetCall>>>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.PermissionStore")]
impl FakeStore {
    async fn lookup(
        &self,
        _table: String,
        _id: String,
    ) -> zbus::fdo::Result<(HashMap<String, Vec<String>>, OwnedValue)> {
        if self.existing.is_empty() {
            return Err(zbus::fdo::Error::Failed("No entry".into()));
        }
        Ok((self.existing.clone(), owned(0u32.into())))
    }

    async fn set_permission(
        &self,
        table: String,
        create: bool,
        id: String,
        app: String,
        permissions: Vec<String>,
    ) {
        self.set
            .lock()
            .unwrap()
            .push((table, create, id, app, permissions));
    }
}

struct ChooserBackend {
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    backend: Backend,
    client: Connection,
    set: Arc<std::sync::Mutex<Vec<SetCall>>>,
    mimeapps: PathBuf,
    _store: Connection,
    _dir: tempfile::TempDir,
}

async fn chooser_backend(address: &str, existing: HashMap<String, Vec<String>>) -> ChooserBackend {
    let dir = tempfile::tempdir().unwrap();
    let mimeapps = dir.path().join("strata-mimeapps.list");
    let set = Arc::new(std::sync::Mutex::new(Vec::new()));
    let store = zbus::connection::Builder::address(address)
        .unwrap()
        .name("org.freedesktop.impl.portal.PermissionStore")
        .unwrap()
        .serve_at(
            "/org/freedesktop/impl/portal/PermissionStore",
            FakeStore {
                existing,
                set: set.clone(),
            },
        )
        .unwrap()
        .build()
        .await
        .unwrap();
    let hub = Arc::new(StateHub::new());
    let dialogs = Dialogs::new(hub.clone(), Arc::new(Fixed(Some("DP-1"))));
    let builder = zbus::connection::Builder::address(address).unwrap();
    let backend = start(
        builder,
        hub.clone(),
        dialogs.clone(),
        Settings::new(PathBuf::new()),
        None,
        FakeCapture::new(),
        None,
        None,
        None,
        Arc::new(chooser::Defaults {
            mimeapps: Some(mimeapps.clone()),
        }),
        None,
        sandboxes(),
        Default::default(),
    )
    .await
    .unwrap();
    ChooserBackend {
        hub,
        dialogs,
        backend,
        client: connect(address).await,
        set,
        mimeapps,
        _store: store,
        _dir: dir,
    }
}

async fn choose_application(
    client: Connection,
    handle: &'static str,
    choices: Vec<String>,
) -> Reply {
    let proxy =
        zbus::Proxy::new_owned(client, NAME, PATH, "org.freedesktop.impl.portal.AppChooser")
            .await
            .unwrap();
    proxy
        .call(
            "ChooseApplication",
            &(
                path(handle),
                "org.gnome.Nautilus",
                "wayland:abc",
                choices,
                pdf_options(),
            ),
        )
        .await
        .unwrap()
}

fn reply_choice(reply: &Reply) -> String {
    reply.1["choice"].try_clone().unwrap().try_into().unwrap()
}

#[tokio::test]
async fn an_app_is_chosen_in_the_palette() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let b = chooser_backend(&address, HashMap::new()).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/open";
    let call = tokio::spawn(choose_application(
        b.client.clone(),
        handle,
        vec![s("org.gnome.Papers"), s("firefox")],
    ));
    let id = listed_from_bus(&b.hub).await;
    let view = &part(&b.hub, "portalDialogs")[0];
    assert_eq!(view["kind"], "appChooser");
    assert_eq!(
        told(&b.backend, &b.client).as_deref(),
        Some("org.gnome.Nautilus")
    );
    assert_eq!(view["appId"], "org.gnome.Nautilus");
    assert_eq!(view["monitor"], "DP-1");
    assert_eq!(
        view["body"]["choices"],
        json!(["org.gnome.Papers", "firefox"])
    );
    assert_eq!(view["body"]["filename"], "report.pdf");
    assert_eq!(view["body"]["lastChoice"], "org.gnome.Papers");

    // An app installed meanwhile: the part follows.
    let proxy = zbus::Proxy::new(
        &b.client,
        NAME,
        PATH,
        "org.freedesktop.impl.portal.AppChooser",
    )
    .await
    .unwrap();
    proxy
        .call::<_, _, ()>(
            "UpdateChoices",
            &(
                path(handle),
                vec![s("org.gnome.Papers"), s("firefox"), s("okular")],
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        part(&b.hub, "portalDialogs")[0]["body"]["choices"],
        json!(["org.gnome.Papers", "firefox", "okular"])
    );

    b.dialogs.shown(id).unwrap();
    let results = json!({ "choice": "okular" });
    assert!(b
        .dialogs
        .answer(id, 0, results.as_object().unwrap().clone())
        .unwrap());
    let reply = call.await.unwrap();
    assert_eq!(reply.0, 0);
    assert_eq!(reply_choice(&reply), "okular");
    assert_eq!(part(&b.hub, "portalDialogs"), json!([]));
    // Not "always": nothing kept.
    assert!(b.set.lock().unwrap().is_empty());
    assert!(!b.mimeapps.exists());
}

#[tokio::test]
async fn always_use_this_keeps_the_choice() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let b = chooser_backend(&address, HashMap::new()).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/always";
    let call = tokio::spawn(choose_application(
        b.client.clone(),
        handle,
        vec![s("firefox")],
    ));
    let id = listed_from_bus(&b.hub).await;
    b.dialogs.shown(id).unwrap();
    let results = json!({ "choice": "org.gnome.Papers.desktop", "always": true });
    assert!(b
        .dialogs
        .answer(id, 0, results.as_object().unwrap().clone())
        .unwrap());
    let reply = call.await.unwrap();
    assert_eq!(reply_choice(&reply), "org.gnome.Papers");
    // At the frontend's threshold, so it opens with it without asking.
    assert_eq!(
        *b.set.lock().unwrap(),
        vec![(
            s("desktop-used-apps"),
            true,
            s("application/pdf"),
            s("org.gnome.Nautilus"),
            vec![s("org.gnome.Papers"), s("3"), s("3")]
        )]
    );
    assert_eq!(
        std::fs::read_to_string(&b.mimeapps).unwrap(),
        "[Default Applications]\napplication/pdf=org.gnome.Papers.desktop;\n"
    );
}

#[tokio::test]
async fn always_keeps_the_entrys_own_threshold() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let mut existing = HashMap::new();
    existing.insert(s("org.gnome.Nautilus"), vec![s("firefox"), s("1"), s("5")]);
    existing.insert(s("org.other.App"), vec![s("gimp"), s("9"), s("9")]);
    let b = chooser_backend(&address, existing).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/threshold";
    let call = tokio::spawn(choose_application(b.client.clone(), handle, vec![]));
    let id = listed_from_bus(&b.hub).await;
    b.dialogs.shown(id).unwrap();
    let results = json!({ "choice": "okular", "always": true });
    assert!(b
        .dialogs
        .answer(id, 0, results.as_object().unwrap().clone())
        .unwrap());
    call.await.unwrap();
    assert_eq!(
        b.set.lock().unwrap()[0].4,
        vec![s("okular"), s("5"), s("5")]
    );
}

#[tokio::test]
async fn a_cancelled_or_closed_chooser_opens_nothing() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let b = chooser_backend(&address, HashMap::new()).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/esc";
    let call = tokio::spawn(choose_application(
        b.client.clone(),
        handle,
        vec![s("firefox")],
    ));
    let id = listed_from_bus(&b.hub).await;
    b.dialogs.shown(id).unwrap();
    assert!(b.dialogs.answer(id, 1, Map::new()).unwrap());
    assert_eq!(call.await.unwrap(), (1, HashMap::new()));

    let handle = "/org/freedesktop/portal/desktop/request/1_1/gone";
    let call = tokio::spawn(choose_application(
        b.client.clone(),
        handle,
        vec![s("firefox")],
    ));
    let id = listed_from_bus(&b.hub).await;
    b.dialogs.shown(id).unwrap();
    close_when_exported(&b.client, &b.backend.connection, handle, REQUEST).await;
    assert_eq!(call.await.unwrap().0, 2);
    assert_eq!(part(&b.hub, "portalDialogs"), json!([]));
    // Choices for a call that ended change nothing.
    let proxy = zbus::Proxy::new(
        &b.client,
        NAME,
        PATH,
        "org.freedesktop.impl.portal.AppChooser",
    )
    .await
    .unwrap();
    proxy
        .call::<_, _, ()>("UpdateChoices", &(path(handle), vec![s("okular")]))
        .await
        .unwrap();
    assert!(b.set.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_second_call_on_a_waiting_handle_is_refused() {
    let Some((_dir, _bus, address)) = private_bus().await else {
        eprintln!("no dbus-daemon, skipping");
        return;
    };
    let b = chooser_backend(&address, HashMap::new()).await;
    let handle = "/org/freedesktop/portal/desktop/request/1_1/twice";
    let first = tokio::spawn(choose_application(
        b.client.clone(),
        handle,
        vec![s("firefox")],
    ));
    let id = listed_from_bus(&b.hub).await;
    let other = connect(&address).await;
    assert_eq!(
        choose_application(other, handle, vec![s("gimp")]).await.0,
        2
    );
    // The first is still waiting, and still follows its choices.
    let proxy = zbus::Proxy::new(
        &b.client,
        NAME,
        PATH,
        "org.freedesktop.impl.portal.AppChooser",
    )
    .await
    .unwrap();
    proxy
        .call::<_, _, ()>("UpdateChoices", &(path(handle), vec![s("okular")]))
        .await
        .unwrap();
    assert_eq!(
        part(&b.hub, "portalDialogs")[0]["body"]["choices"],
        json!(["okular"])
    );
    b.dialogs.shown(id).unwrap();
    let results = json!({ "choice": "okular" });
    assert!(b
        .dialogs
        .answer(id, 0, results.as_object().unwrap().clone())
        .unwrap());
    assert_eq!(reply_choice(&first.await.unwrap()), "okular");
}
