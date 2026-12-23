use std::collections::HashMap;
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
    let first = start(builder, hub.clone(), dialogs.clone(), None).await;
    assert!(first.is_some());
    assert_eq!(part(&hub, "portals"), json!({ "server": "owned" }));

    let other = Arc::new(StateHub::new());
    let builder = zbus::connection::Builder::address(address.as_str()).unwrap();
    assert!(start(builder, other.clone(), dialogs, None).await.is_none());
    assert_eq!(part(&other, "portals"), json!({ "server": "taken" }));
}
