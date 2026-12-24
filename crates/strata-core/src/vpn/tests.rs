use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use zbus::zvariant::{OwnedValue, Value as ZValue};

use super::dbus::{parse_active, parse_saved};
use super::{
    call_text, end_text, plugin_kind, Active, Backend, Reading, Reply, Saved, State, VpnService,
    PART,
};
use crate::state::StateHub;

/// Records what was asked of NetworkManager; refuses while `refuse` is set.
#[derive(Clone, Default)]
struct Fake {
    calls: Arc<Mutex<Vec<String>>>,
    refuse: Arc<AtomicBool>,
}

impl Fake {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl Backend for Fake {
    fn activate(&self, path: &str) -> Reply<'_, String> {
        let refuse = self.refuse.load(Ordering::SeqCst);
        self.calls.lock().unwrap().push(format!("up {path}"));
        Box::pin(async move {
            if refuse {
                Err("org.freedesktop.NetworkManager.PermissionDenied: Not authorized".into())
            } else {
                Ok("/org/freedesktop/NetworkManager/ActiveConnection/7".into())
            }
        })
    }

    fn deactivate(&self, path: &str) -> Reply<'_, ()> {
        let refuse = self.refuse.load(Ordering::SeqCst);
        self.calls.lock().unwrap().push(format!("down {path}"));
        Box::pin(async move {
            if refuse {
                Err("not active".into())
            } else {
                Ok(())
            }
        })
    }
}

fn setup() -> (Arc<VpnService>, Fake, Arc<StateHub>) {
    let fake = Fake::default();
    let hub = Arc::new(StateHub::new());
    let service = VpnService::new(hub.clone(), Box::new(fake.clone()));
    (service, fake, hub)
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot().parts[PART].clone()
}

fn saved(uuid: &str, name: &str, kind: &str) -> Saved {
    Saved {
        uuid: uuid.into(),
        name: name.into(),
        kind: kind.into(),
        last_used: 100,
        path: format!("/org/freedesktop/NetworkManager/Settings/{uuid}"),
    }
}

fn active(n: u32, uuid: &str, state: State) -> Active {
    Active {
        path: format!("/org/freedesktop/NetworkManager/ActiveConnection/{n}"),
        uuid: uuid.into(),
        state,
    }
}

fn reading(active: Vec<Active>) -> Option<Reading> {
    Some(Reading {
        saved: vec![
            saved("w", "work", "OpenVPN"),
            saved("h", "home-wg", "WireGuard"),
        ],
        active,
    })
}

fn connection<'a>(part: &'a Value, uuid: &str) -> &'a Value {
    part["connections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["uuid"] == uuid)
        .unwrap()
}

#[tokio::test]
async fn starts_without_network_manager() {
    let (service, _, hub) = setup();
    assert_eq!(
        part(&hub),
        json!({"networkManager": false, "connections": []})
    );
    assert!(service.up("w").await.is_err());
}

#[tokio::test]
async fn publishes_the_saved_connections_by_name_with_their_state() {
    let (service, _, hub) = setup();
    service
        .set_reading(reading(vec![active(3, "w", State::Activated)]))
        .await;
    assert_eq!(
        part(&hub),
        json!({"networkManager": true, "connections": [
            {"uuid": "h", "name": "home-wg", "kind": "WireGuard", "state": "off",
             "lastUsed": 100, "pending": "", "error": ""},
            {"uuid": "w", "name": "work", "kind": "OpenVPN", "state": "activated",
             "lastUsed": 100, "pending": "", "error": ""},
        ]})
    );
    service.set_reading(None).await;
    assert_eq!(part(&hub)["networkManager"], false);
}

#[tokio::test]
async fn up_activates_and_shows_it_on_its_way() {
    let (service, fake, hub) = setup();
    service.set_reading(reading(vec![])).await;
    service.up("w").await.unwrap();
    assert_eq!(
        fake.take(),
        ["up /org/freedesktop/NetworkManager/Settings/w"]
    );
    assert_eq!(connection(&part(&hub), "w")["state"], "activating");
    assert_eq!(connection(&part(&hub), "w")["pending"], "");
    // Already on its way: nothing more to ask.
    service.up("w").await.unwrap();
    assert!(fake.take().is_empty());
    assert!(service.up("nope").await.is_err());
}

#[tokio::test]
async fn a_failed_activation_is_the_connections_error_until_the_next_try() {
    let (service, _, hub) = setup();
    service.set_reading(reading(vec![])).await;
    service.up("h").await.unwrap();
    // NetworkManager lists it, then it ends for want of secrets.
    let path = "/org/freedesktop/NetworkManager/ActiveConnection/7";
    service
        .set_reading(reading(vec![active(7, "h", State::Activating)]))
        .await;
    service.active_changed(path, 4, 9).await;
    let h = connection(&part(&hub), "h").clone();
    assert_eq!(h["state"], "off");
    assert_eq!(h["error"], "needs a password");
    // A stale reading still without it keeps the error.
    service.set_reading(reading(vec![])).await;
    assert_eq!(connection(&part(&hub), "h")["error"], "needs a password");
    // Trying again clears it.
    service.up("h").await.unwrap();
    assert_eq!(connection(&part(&hub), "h")["error"], "");
}

#[tokio::test]
async fn an_end_before_it_is_listed_is_still_put_down_to_it() {
    let (service, _, hub) = setup();
    service.set_reading(reading(vec![])).await;
    service.up("w").await.unwrap();
    // A reading from before the call does not forget it.
    service.set_reading(reading(vec![])).await;
    service
        .active_changed("/org/freedesktop/NetworkManager/ActiveConnection/7", 4, 10)
        .await;
    assert_eq!(connection(&part(&hub), "w")["error"], "login failed");
}

#[tokio::test]
async fn an_end_before_the_call_returns_is_claimed_by_it() {
    let (service, _, hub) = setup();
    service.set_reading(reading(vec![])).await;
    // NetworkManager ends it (no secrets) before ActivateConnection's
    // reply is in.
    service
        .active_changed("/org/freedesktop/NetworkManager/ActiveConnection/7", 4, 9)
        .await;
    service.up("h").await.unwrap();
    let h = connection(&part(&hub), "h").clone();
    assert_eq!(h["error"], "needs a password");
    assert_eq!(h["state"], "off");
}

#[tokio::test]
async fn one_brought_up_and_never_listed_fails_after_two_readings() {
    let (service, _, hub) = setup();
    service.set_reading(reading(vec![])).await;
    service.up("w").await.unwrap();
    service.set_reading(reading(vec![])).await;
    assert_eq!(connection(&part(&hub), "w")["error"], "");
    service.set_reading(reading(vec![])).await;
    assert_eq!(connection(&part(&hub), "w")["error"], "couldn't connect");
    // Forgotten: a late end changes nothing.
    service
        .active_changed("/org/freedesktop/NetworkManager/ActiveConnection/7", 4, 9)
        .await;
    assert_eq!(connection(&part(&hub), "w")["error"], "couldn't connect");
}

#[tokio::test]
async fn a_refused_call_says_why() {
    let (service, fake, hub) = setup();
    service.set_reading(reading(vec![])).await;
    fake.refuse.store(true, Ordering::SeqCst);
    let err = service.up("w").await.unwrap_err();
    assert!(err.message.contains("Not authorized"), "{}", err.message);
    let w = connection(&part(&hub), "w").clone();
    assert_eq!(w["error"], "not allowed");
    assert_eq!(w["pending"], "");
    assert_eq!(w["state"], "off");
}

#[tokio::test]
async fn down_deactivates_the_active_connection() {
    let (service, fake, hub) = setup();
    service
        .set_reading(reading(vec![active(3, "w", State::Activated)]))
        .await;
    // Not up: nothing to do.
    service.down("h").await.unwrap();
    assert!(fake.take().is_empty());
    service.down("w").await.unwrap();
    assert_eq!(
        fake.take(),
        ["down /org/freedesktop/NetworkManager/ActiveConnection/3"]
    );
    assert_eq!(connection(&part(&hub), "w")["state"], "deactivating");
    // Asked for: its end is no error.
    service
        .active_changed("/org/freedesktop/NetworkManager/ActiveConnection/3", 4, 2)
        .await;
    let w = connection(&part(&hub), "w").clone();
    assert_eq!(w["state"], "off");
    assert_eq!(w["error"], "");
}

#[tokio::test]
async fn a_dropped_connection_is_lost_and_coming_up_clears_it() {
    let (service, _, hub) = setup();
    let path = "/org/freedesktop/NetworkManager/ActiveConnection/3";
    service
        .set_reading(reading(vec![active(3, "w", State::Activated)]))
        .await;
    service.active_changed(path, 4, 3).await;
    assert_eq!(connection(&part(&hub), "w")["error"], "connection lost");
    service
        .set_reading(reading(vec![active(4, "w", State::Activated)]))
        .await;
    assert_eq!(connection(&part(&hub), "w")["error"], "");
}

#[tokio::test]
async fn an_unknown_path_changes_nothing() {
    let (service, _, hub) = setup();
    service.set_reading(reading(vec![])).await;
    let before = part(&hub);
    service
        .active_changed("/org/freedesktop/NetworkManager/ActiveConnection/99", 4, 9)
        .await;
    assert_eq!(part(&hub), before);
}

#[test]
fn end_and_call_texts() {
    assert_eq!(end_text(State::Activating, 9), Some("needs a password"));
    assert_eq!(end_text(State::Activating, 6), Some("no answer"));
    assert_eq!(end_text(State::Activating, 1), Some("couldn't connect"));
    assert_eq!(end_text(State::Activating, 2), None);
    assert_eq!(end_text(State::Activated, 11), None);
    assert_eq!(end_text(State::Activated, 1), None);
    assert_eq!(end_text(State::Activated, 4), Some("connection lost"));
    assert_eq!(
        call_text("The VPN service 'org.freedesktop.NetworkManager.foo' was not installed."),
        "plugin not installed"
    );
    assert_eq!(call_text("No secrets were provided"), "needs a password");
    assert_eq!(call_text("something else"), "couldn't connect");
}

#[test]
fn plugin_kinds() {
    assert_eq!(
        plugin_kind("org.freedesktop.NetworkManager.openvpn"),
        "OpenVPN"
    );
    assert_eq!(
        plugin_kind("org.freedesktop.NetworkManager.openconnect"),
        "OpenConnect"
    );
    assert_eq!(plugin_kind("com.example.mystery"), "VPN");
    assert_eq!(plugin_kind(""), "VPN");
}

fn value(v: ZValue<'_>) -> OwnedValue {
    v.try_to_owned().unwrap()
}

fn settings(
    groups: &[(&str, &[(&str, ZValue<'_>)])],
) -> HashMap<String, HashMap<String, OwnedValue>> {
    groups
        .iter()
        .map(|(g, keys)| {
            (
                (*g).to_owned(),
                keys.iter()
                    .map(|(k, v)| ((*k).to_owned(), value(v.clone())))
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn parses_vpn_and_wireguard_settings_and_skips_the_rest() {
    let vpn = settings(&[
        (
            "connection",
            &[
                ("type", ZValue::from("vpn")),
                ("id", ZValue::from("work")),
                ("uuid", ZValue::from("w")),
                ("timestamp", ZValue::from(1_766_000_000u64)),
            ],
        ),
        (
            "vpn",
            &[(
                "service-type",
                ZValue::from("org.freedesktop.NetworkManager.openvpn"),
            )],
        ),
    ]);
    assert_eq!(
        parse_saved("/s/1", &vpn),
        Some(Saved {
            uuid: "w".into(),
            name: "work".into(),
            kind: "OpenVPN".into(),
            last_used: 1_766_000_000,
            path: "/s/1".into(),
        })
    );

    let wg = settings(&[(
        "connection",
        &[
            ("type", ZValue::from("wireguard")),
            ("id", ZValue::from("home-wg")),
            ("uuid", ZValue::from("h")),
        ],
    )]);
    let parsed = parse_saved("/s/2", &wg).unwrap();
    assert_eq!(parsed.kind, "WireGuard");
    assert_eq!(parsed.last_used, 0);

    let wifi = settings(&[(
        "connection",
        &[
            ("type", ZValue::from("802-11-wireless")),
            ("id", ZValue::from("Larkspur")),
            ("uuid", ZValue::from("x")),
        ],
    )]);
    assert_eq!(parse_saved("/s/3", &wifi), None);
}

#[test]
fn parses_an_active_connection() {
    let props: HashMap<String, OwnedValue> = [
        ("Uuid".to_owned(), value(ZValue::from("w"))),
        ("State".to_owned(), value(ZValue::from(2u32))),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        parse_active("/a/3", &props),
        Some(Active {
            path: "/a/3".into(),
            uuid: "w".into(),
            state: State::Activated,
        })
    );
    assert_eq!(parse_active("/a/4", &HashMap::new()), None);
}
