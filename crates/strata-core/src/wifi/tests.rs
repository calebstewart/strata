use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use zbus::zvariant::Value as ZValue;

use super::dbus::settings;
use super::*;

const DEVICE: &str = "/org/freedesktop/NetworkManager/Devices/3";
const AP: &str = "/org/freedesktop/NetworkManager/AccessPoint/12";
const PROFILE: &str = "/org/freedesktop/NetworkManager/Settings/9";
const ACTIVE: &str = "/org/freedesktop/NetworkManager/ActiveConnection/4";

/// NetworkManager as a script: what `find` returns and how activation
/// ends. Records every call.
struct Fake {
    found: Result<Found, String>,
    end: End,
    calls: Mutex<Vec<String>>,
    profiles: Mutex<Vec<Profile>>,
}

impl Fake {
    fn new(found: Result<Found, String>, end: End) -> Arc<Self> {
        Arc::new(Self {
            found,
            end,
            calls: Mutex::new(Vec::new()),
            profiles: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn call(&self, what: String) {
        self.calls.lock().unwrap().push(what);
    }
}

impl Backend for Arc<Fake> {
    fn find(&self, ssid: &str) -> Reply<'_, Found> {
        self.call(format!("find {ssid}"));
        let found = self.found.clone();
        Box::pin(async move { found })
    }

    fn add_and_activate(
        &self,
        profile: &Profile,
        device: &str,
        ap: Option<&str>,
    ) -> Reply<'_, (String, String)> {
        self.call(format!("add {device} {}", ap.unwrap_or("/")));
        self.profiles.lock().unwrap().push(profile.clone());
        Box::pin(async { Ok((PROFILE.to_owned(), ACTIVE.to_owned())) })
    }

    fn activate(&self, path: &str, device: &str) -> Reply<'_, String> {
        self.call(format!("activate {path} {device}"));
        Box::pin(async { Ok(ACTIVE.to_owned()) })
    }

    fn wait(&self, active: &str) -> Reply<'_, End> {
        self.call(format!("wait {active}"));
        let end = self.end;
        Box::pin(async move { Ok(end) })
    }

    fn save(&self, path: &str) -> Reply<'_, ()> {
        self.call(format!("save {path}"));
        Box::pin(async { Ok(()) })
    }

    fn delete(&self, path: &str) -> Reply<'_, ()> {
        self.call(format!("delete {path}"));
        Box::pin(async { Ok(()) })
    }
}

fn found(security: Option<Security>, saved: Option<&str>) -> Result<Found, String> {
    Ok(Found {
        device: DEVICE.into(),
        access_point: security.map(|security| AccessPoint {
            path: AP.into(),
            security,
        }),
        saved: saved.map(str::to_owned),
    })
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot()
        .parts
        .get(PART)
        .cloned()
        .unwrap_or(Value::Null)
}

/// Joins `ssid` and waits for the join to end; the part after.
async fn join(fake: &Arc<Fake>, ssid: &str, hidden: bool) -> Value {
    let hub = Arc::new(StateHub::new());
    let service = WifiService::new(hub.clone(), Box::new(fake.clone()), "caleb".into());
    assert_eq!(
        service.join(ssid, hidden).unwrap(),
        json!({"joining": true, "attempt": 1})
    );
    assert_eq!(part(&hub)["joining"], ssid);
    assert_eq!(part(&hub)["attempt"], 1);
    for _ in 0..200 {
        if part(&hub)["joining"] == "" {
            return part(&hub);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the join never ended: {}", part(&hub));
}

#[tokio::test]
async fn a_new_network_is_saved_once_it_is_up() {
    let fake = Fake::new(found(Some(Security::Psk), None), End::Up);
    let after = join(&fake, "Café Lumen", false).await;
    assert_eq!(after, json!({"joining": "", "errors": {}, "attempt": 1}));
    assert_eq!(
        fake.calls(),
        [
            "find Café Lumen".to_owned(),
            format!("add {DEVICE} {AP}"),
            format!("wait {ACTIVE}"),
            format!("save {PROFILE}"),
        ]
    );
    let profile = fake.profiles.lock().unwrap()[0].clone();
    assert_eq!(
        profile,
        Profile {
            ssid: "Café Lumen".into(),
            security: Security::Psk,
            hidden: false,
            user: "caleb".into(),
        }
    );
}

#[tokio::test]
async fn a_failed_join_leaves_nothing_saved() {
    let fake = Fake::new(found(Some(Security::Sae), None), End::Failed(9));
    let after = join(&fake, "Café Lumen", false).await;
    assert_eq!(after["errors"]["Café Lumen"], "no password given");
    assert_eq!(fake.calls().last().unwrap(), &format!("delete {PROFILE}"));
    assert!(!fake.calls().iter().any(|c| c.starts_with("save")));
}

#[tokio::test]
async fn a_saved_network_is_brought_up_instead() {
    let fake = Fake::new(found(Some(Security::Psk), Some(PROFILE)), End::Up);
    join(&fake, "Office", false).await;
    assert_eq!(
        fake.calls(),
        [
            "find Office".to_owned(),
            format!("activate {PROFILE} {DEVICE}"),
            format!("wait {ACTIVE}"),
        ]
    );
}

#[tokio::test]
async fn enterprise_and_unseen_networks_are_refused() {
    let fake = Fake::new(found(Some(Security::Enterprise), None), End::Up);
    let after = join(&fake, "eduroam", false).await;
    assert_eq!(
        after["errors"]["eduroam"],
        "an enterprise network: set it up with nmcli"
    );
    assert_eq!(fake.calls(), ["find eduroam"]);

    let fake = Fake::new(found(None, None), End::Up);
    let after = join(&fake, "Gone", false).await;
    assert_eq!(after["errors"]["Gone"], "not in range");
}

#[tokio::test]
async fn a_hidden_network_out_of_sight_is_taken_for_wpa() {
    let fake = Fake::new(found(None, None), End::Up);
    join(&fake, "Attic", true).await;
    let profile = fake.profiles.lock().unwrap()[0].clone();
    assert_eq!(profile.security, Security::Psk);
    assert!(profile.hidden);
    assert!(fake.calls().contains(&format!("add {DEVICE} /")));
}

#[tokio::test]
async fn one_join_at_a_time_and_names_are_checked() {
    let hub = Arc::new(StateHub::new());
    let fake = Fake::new(Err("no Wi-Fi device".into()), End::Up);
    let service = WifiService::new(hub.clone(), Box::new(fake.clone()), "caleb".into());
    assert!(service.join("", false).is_err());
    assert!(service.join(&"x".repeat(33), false).is_err());
    service.join("A", false).unwrap();
    // Still joining (the task has not run yet on this thread).
    assert!(service.join("B", false).is_err());
}

#[test]
fn security_from_the_access_points_flags() {
    assert_eq!(Security::from_ap(0, 0, 0), Security::Open);
    assert_eq!(Security::from_ap(0x1, 0, 0), Security::Wep);
    assert_eq!(Security::from_ap(0x1, 0, 0x100), Security::Psk);
    assert_eq!(Security::from_ap(0x1, 0, 0x500), Security::Psk);
    assert_eq!(Security::from_ap(0x1, 0, 0x400), Security::Sae);
    assert_eq!(Security::from_ap(0, 0, 0x800), Security::Owe);
    assert_eq!(Security::from_ap(0x1, 0x200, 0), Security::Enterprise);
    assert_eq!(Security::from_ap(0x1, 0, 0x2000), Security::Enterprise);
}

#[test]
fn the_profile_is_the_users_with_no_secret() {
    let profile = Profile {
        ssid: "Café".into(),
        security: Security::Psk,
        hidden: true,
        user: "caleb".into(),
    };
    let s = settings(&profile);
    assert_eq!(s["connection"]["id"], ZValue::from("Café"));
    assert_eq!(s["connection"]["type"], ZValue::from("802-11-wireless"));
    assert_eq!(
        s["connection"]["permissions"],
        ZValue::from(vec!["user:caleb:".to_owned()])
    );
    assert_eq!(
        s["802-11-wireless"]["ssid"],
        ZValue::from("Café".as_bytes().to_vec())
    );
    assert_eq!(s["802-11-wireless"]["hidden"], ZValue::from(true));
    assert_eq!(
        s["802-11-wireless-security"]["key-mgmt"],
        ZValue::from("wpa-psk")
    );
    assert_eq!(
        s["802-11-wireless-security"]["psk-flags"],
        ZValue::from(0u32)
    );
    assert!(!s["802-11-wireless-security"].contains_key("psk"));

    let open = settings(&Profile {
        security: Security::Open,
        hidden: false,
        ..profile
    });
    assert!(!open.contains_key("802-11-wireless-security"));
    assert!(!open["802-11-wireless"].contains_key("hidden"));
}

#[test]
fn end_reasons_read_as_people_say_them() {
    assert_eq!(end_text(9), "no password given");
    assert_eq!(end_text(6), "no answer");
    assert_eq!(end_text(3), "couldn't connect");
}
