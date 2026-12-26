use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use zbus::zvariant::{OwnedValue, Value as ZValue};

use super::dbus::parse_connection;
use super::vpn::{dialog_input, parse_external_ui, parse_name_file};
use super::*;

const PASSWORD: &str = "correct horse battery staple";

/// A VPN plugin's dialog that answers with `plan`, recording each ask.
struct FakeDialogs {
    plan: Option<Plan>,
    asked: Mutex<Vec<(String, Vec<String>, bool)>>,
}

impl Dialogs for FakeDialogs {
    fn fields<'a>(
        &'a self,
        c: &'a Connection,
        hints: &'a [String],
        retry: bool,
    ) -> BoxFuture<'a, Option<Plan>> {
        self.asked
            .lock()
            .unwrap()
            .push((c.uuid.clone(), hints.to_vec(), retry));
        let plan = self.plan.clone();
        Box::pin(async move { plan })
    }
}

fn setup(plan: Option<Plan>) -> (Arc<StateHub>, Arc<Agent>, Arc<FakeDialogs>) {
    let hub = Arc::new(StateHub::new());
    let dialogs = Arc::new(FakeDialogs {
        plan,
        asked: Mutex::new(Vec::new()),
    });
    let agent = Agent::new(hub.clone(), dialogs.clone(), Status::Registered);
    (hub, agent, dialogs)
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot()
        .parts
        .get(PART)
        .cloned()
        .unwrap_or(Value::Null)
}

/// Waits until the part lists a request, and returns it.
async fn first(hub: &StateHub) -> Value {
    for _ in 0..200 {
        let r = part(hub)["requests"][0].clone();
        if !r.is_null() {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no request; part: {}", part(hub));
}

fn wifi(key_mgmt: &str) -> Connection {
    Connection {
        id: "Café Lumen".into(),
        uuid: "u-1".into(),
        kind: "802-11-wireless".into(),
        ssid: "Café Lumen".into(),
        key_mgmt: key_mgmt.into(),
        ..Connection::default()
    }
}

fn request(connection: Connection, setting: &str, hints: &[&str], flags: u32) -> Request {
    Request {
        connection,
        path: "/org/freedesktop/NetworkManager/Settings/7".into(),
        setting: setting.into(),
        hints: hints.iter().map(|h| (*h).to_owned()).collect(),
        flags,
    }
}

fn values(pairs: &[(&str, &str)]) -> HashMap<String, Secret> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Secret::new((*v).to_owned())))
        .collect()
}

fn keys(fields: &[Field]) -> Vec<&str> {
    fields.iter().map(|f| f.key.as_str()).collect()
}

#[test]
fn starts_published_with_no_requests() {
    let (hub, _agent, _) = setup(None);
    assert_eq!(part(&hub), json!({"agent": "registered", "requests": []}));
}

#[tokio::test]
async fn answers_a_wifi_password_and_never_publishes_it() {
    let (hub, agent, _) = setup(None);
    let a = agent.clone();
    let call = tokio::spawn(async move {
        a.get_secrets(request(
            wifi("wpa-psk"),
            "802-11-wireless-security",
            &[],
            ALLOW_INTERACTION,
        ))
        .await
    });
    let r = first(&hub).await;
    assert_eq!(r["kind"], "wifi");
    assert_eq!(r["ssid"], "Café Lumen");
    assert_eq!(r["connection"], "Café Lumen");
    assert_eq!(r["setting"], "802-11-wireless-security");
    assert_eq!(r["retry"], false);
    assert_eq!(
        r["fields"],
        json!([{"key": "psk", "label": "Password", "secret": true}])
    );
    let id = r["id"].as_u64().unwrap();
    assert!(agent.shown(id));
    assert!(agent.respond(id, values(&[("psk", PASSWORD)])));
    let outcome = call.await.unwrap();
    assert!(!format!("{outcome:?}").contains(PASSWORD));
    let Outcome::Secrets {
        setting,
        values,
        vpn,
    } = outcome
    else {
        panic!("not answered: {outcome:?}");
    };
    assert_eq!(setting, "802-11-wireless-security");
    assert!(!vpn);
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].0, "psk");
    assert_eq!(values[0].1.as_str(), PASSWORD);
    // Gone from the part, which never held it.
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[tokio::test]
async fn a_retry_says_so() {
    let (hub, agent, _) = setup(None);
    let a = agent.clone();
    let call = tokio::spawn(async move {
        a.get_secrets(request(
            wifi("sae"),
            "802-11-wireless-security",
            &[],
            ALLOW_INTERACTION | REQUEST_NEW,
        ))
        .await
    });
    let r = first(&hub).await;
    assert_eq!(r["retry"], true);
    assert!(agent.cancel(r["id"].as_u64().unwrap()));
    assert!(matches!(call.await.unwrap(), Outcome::Cancelled));
}

#[tokio::test]
async fn without_interaction_there_is_nothing_to_give() {
    let (hub, agent, _) = setup(None);
    let outcome = agent
        .get_secrets(request(wifi("wpa-psk"), "802-11-wireless-security", &[], 0))
        .await;
    assert!(matches!(outcome, Outcome::NoSecrets(_)));
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[tokio::test(start_paused = true)]
async fn a_request_no_shell_shows_fails() {
    let (hub, agent, _) = setup(None);
    let outcome = agent
        .get_secrets(request(
            wifi("wpa-psk"),
            "802-11-wireless-security",
            &[],
            ALLOW_INTERACTION,
        ))
        .await;
    assert!(matches!(outcome, Outcome::NoSecrets(_)));
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[tokio::test]
async fn an_answer_missing_a_field_is_dropped() {
    let (hub, agent, _) = setup(None);
    let a = agent.clone();
    let call = tokio::spawn(async move {
        a.get_secrets(request(
            wifi("wpa-psk"),
            "802-11-wireless-security",
            &[],
            ALLOW_INTERACTION,
        ))
        .await
    });
    let id = first(&hub).await["id"].as_u64().unwrap();
    assert!(agent.shown(id));
    assert!(agent.respond(id, values(&[("password", PASSWORD)])));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!call.is_finished());
    assert!(agent.respond(id, values(&[("psk", PASSWORD)])));
    assert!(matches!(call.await.unwrap(), Outcome::Secrets { .. }));
}

#[tokio::test]
async fn network_manager_withdraws_by_path_and_setting() {
    let (hub, agent, _) = setup(None);
    let a = agent.clone();
    let call = tokio::spawn(async move {
        a.get_secrets(request(
            wifi("wpa-psk"),
            "802-11-wireless-security",
            &[],
            ALLOW_INTERACTION,
        ))
        .await
    });
    let id = first(&hub).await["id"].as_u64().unwrap();
    assert!(agent.shown(id));
    let path = "/org/freedesktop/NetworkManager/Settings/7";
    assert!(!agent.cancel_for(path, "802-1x"));
    assert!(!agent.cancel_for("/other", "802-11-wireless-security"));
    assert!(agent.cancel_for(path, "802-11-wireless-security"));
    assert!(matches!(call.await.unwrap(), Outcome::Cancelled));
    assert!(!agent.shown(id));
}

#[tokio::test]
async fn a_vpn_plugin_asks_through_its_dialog() {
    let plan = Plan {
        kind: "vpn",
        fields: vec![
            Field {
                key: "username".into(),
                label: "Username".into(),
                secret: false,
            },
            Field {
                key: "otp".into(),
                label: "One-time code".into(),
                secret: true,
            },
        ],
        message: "".into(),
    };
    let (hub, agent, dialogs) = setup(Some(plan));
    let connection = Connection {
        id: "work".into(),
        uuid: "vpn-1".into(),
        kind: "vpn".into(),
        vpn_service: "org.freedesktop.NetworkManager.openvpn".into(),
        ..Connection::default()
    };
    let a = agent.clone();
    let call = tokio::spawn(async move {
        a.get_secrets(request(
            connection,
            "vpn",
            &["x-vpn-message:Enter your code"],
            ALLOW_INTERACTION | REQUEST_NEW,
        ))
        .await
    });
    let r = first(&hub).await;
    assert_eq!(r["kind"], "vpn");
    assert_eq!(r["message"], "Enter your code");
    assert_eq!(r["fields"][0]["secret"], false);
    assert_eq!(
        *dialogs.asked.lock().unwrap(),
        vec![(
            "vpn-1".to_owned(),
            vec!["x-vpn-message:Enter your code".to_owned()],
            true
        )]
    );
    let id = r["id"].as_u64().unwrap();
    agent.shown(id);
    agent.respond(id, values(&[("otp", "123456"), ("username", "caleb")]));
    let Outcome::Secrets { values, vpn, .. } = call.await.unwrap() else {
        panic!("not answered");
    };
    assert!(vpn);
    // In the fields' order.
    assert_eq!(
        values.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        ["username", "otp"]
    );
}

#[tokio::test]
async fn a_vpn_plugin_without_a_dialog_asks_for_a_password() {
    let (hub, agent, _) = setup(None);
    let connection = Connection {
        id: "home".into(),
        kind: "vpn".into(),
        ..Connection::default()
    };
    let a = agent.clone();
    let call = tokio::spawn(async move {
        a.get_secrets(request(connection, "vpn", &[], ALLOW_INTERACTION))
            .await
    });
    let r = first(&hub).await;
    assert_eq!(
        r["fields"],
        json!([{"key": "password", "label": "Password", "secret": true}])
    );
    agent.cancel(r["id"].as_u64().unwrap());
    call.await.unwrap();
}

#[test]
fn what_each_setting_asks_for() {
    let plan = |c: Connection, setting: &str, hints: &[&str]| {
        fields::plan(&request(c, setting, hints, ALLOW_INTERACTION))
    };
    let wifi_keys = |key_mgmt: &str| {
        plan(wifi(key_mgmt), "802-11-wireless-security", &[]).map(|p| keys(&p.fields).join(","))
    };
    assert_eq!(wifi_keys("wpa-psk").unwrap(), "psk");
    assert_eq!(wifi_keys("sae").unwrap(), "psk");
    assert_eq!(wifi_keys("none").unwrap(), "wep-key0");
    assert!(wifi_keys("owe").is_err());
    let mut wep = wifi("none");
    wep.wep_index = 2;
    assert_eq!(
        keys(&plan(wep, "802-11-wireless-security", &[]).unwrap().fields),
        ["wep-key2"]
    );
    let mut leap = wifi("none");
    leap.auth_alg = "leap".into();
    assert_eq!(
        keys(&plan(leap, "802-11-wireless-security", &[]).unwrap().fields),
        ["leap-password"]
    );

    let mut eap = wifi("wpa-eap");
    eap.eap = vec!["peap".into()];
    let p = plan(eap.clone(), "802-1x", &[]).unwrap();
    assert_eq!((p.kind, keys(&p.fields)), ("8021x", vec!["password"]));
    eap.eap = vec!["tls".into()];
    assert_eq!(
        keys(&plan(eap.clone(), "802-1x", &[]).unwrap().fields),
        ["private-key-password"]
    );
    // NetworkManager's hints win.
    let p = plan(eap, "802-1x", &["phase2-private-key-password"]).unwrap();
    assert_eq!(p.fields[0].label, "Private key password");

    let wg = Connection {
        kind: "wireguard".into(),
        ..Connection::default()
    };
    assert_eq!(
        keys(&plan(wg.clone(), "wireguard", &[]).unwrap().fields),
        ["private-key"]
    );
    assert!(plan(wg, "wireguard", &["peers.abc=.preshared-key"]).is_err());
    let gsm = Connection {
        kind: "gsm".into(),
        ..Connection::default()
    };
    let p = plan(gsm, "gsm", &["pin"]).unwrap();
    assert_eq!((p.kind, p.fields[0].label.as_str()), ("other", "PIN"));
    assert!(plan(Connection::default(), "bond", &[]).is_err());
}

#[test]
fn reads_the_connection_network_manager_sends() {
    let owned = |v: ZValue<'_>| OwnedValue::try_from(v).unwrap();
    let settings: dbus::Settings = HashMap::from([
        (
            "connection".to_owned(),
            HashMap::from([
                ("id".to_owned(), owned(ZValue::from("Café"))),
                ("uuid".to_owned(), owned(ZValue::from("u-9"))),
                ("type".to_owned(), owned(ZValue::from("802-11-wireless"))),
            ]),
        ),
        (
            "802-11-wireless".to_owned(),
            HashMap::from([(
                "ssid".to_owned(),
                owned(ZValue::from("Café".as_bytes().to_vec())),
            )]),
        ),
        (
            "802-11-wireless-security".to_owned(),
            HashMap::from([
                ("key-mgmt".to_owned(), owned(ZValue::from("none"))),
                ("wep-tx-keyidx".to_owned(), owned(ZValue::from(1u32))),
            ]),
        ),
        (
            "vpn".to_owned(),
            HashMap::from([(
                "data".to_owned(),
                owned(ZValue::from(HashMap::from([("remote", "vpn.example")]))),
            )]),
        ),
    ]);
    let c = parse_connection(&settings);
    assert_eq!(c.id, "Café");
    assert_eq!(c.uuid, "u-9");
    assert_eq!(c.ssid, "Café");
    assert_eq!(c.key_mgmt, "none");
    assert_eq!(c.wep_index, 1);
    assert_eq!(
        c.vpn_data.get("remote").map(String::as_str),
        Some("vpn.example")
    );
}

#[test]
fn reads_a_plugins_name_file() {
    let text = "[VPN Connection]\nname=openvpn\nservice=org.freedesktop.NetworkManager.openvpn\n\
                program=/nix/store/x/libexec/nm-openvpn-service\n\n[libnm]\nplugin=x.so\n\n\
                [GNOME]\nauth-dialog=/nix/store/x/libexec/nm-openvpn-auth-dialog\n\
                supports-external-ui-mode=true\n";
    let p = parse_name_file(text).unwrap();
    assert_eq!(p.service, "org.freedesktop.NetworkManager.openvpn");
    assert_eq!(p.auth_dialog, "/nix/store/x/libexec/nm-openvpn-auth-dialog");
    assert!(p.external_ui);
    assert!(
        !parse_name_file("[VPN Connection]\nservice=x\n[GNOME]\nauth-dialog=/d\n")
            .unwrap()
            .external_ui
    );
    assert!(parse_name_file("[VPN Connection]\nservice=x\n").is_none());
}

#[test]
fn reads_a_dialogs_external_ui() {
    let text =
        "[VPN Plugin UI]\nVersion=2\nDescription=You need to authenticate to access\\s“work”.\n\
                Title=Authenticate VPN work\n\n[username]\nValue=caleb\nLabel=Username\n\
                IsSecret=false\nShouldAsk=true\n\n[password]\nValue=\nLabel=Password\n\
                IsSecret=true\nShouldAsk=true\n\n[cert-pass]\nValue=\nLabel=Certificate password\n\
                IsSecret=true\nShouldAsk=false\n";
    let p = parse_external_ui(text).unwrap();
    assert_eq!(p.message, "You need to authenticate to access “work”.");
    assert_eq!(keys(&p.fields), ["username", "password"]);
    assert!(!p.fields[0].secret);
    assert!(p.fields[1].secret);
    assert!(parse_external_ui("garbage").is_none());
}

#[test]
fn the_dialog_reads_the_data_then_done() {
    let c = Connection {
        vpn_data: [
            ("remote".to_owned(), "vpn.example".to_owned()),
            ("bad".to_owned(), "two\nlines".to_owned()),
        ]
        .into(),
        vpn_secrets: [("password".to_owned(), "saved".to_owned())].into(),
        ..Connection::default()
    };
    // The secrets NetworkManager has go too, so the dialog does not ask
    // for them again; a value the line format cannot carry is left out.
    assert_eq!(
        dialog_input(&c),
        "DATA_KEY=remote\nDATA_VAL=vpn.example\n\nSECRET_KEY=password\nSECRET_VAL=saved\n\nDONE\n\n"
    );
    assert!(!format!("{c:?}").contains("saved"));
}

#[tokio::test]
async fn a_vpn_dialog_with_nothing_to_ask_answers_at_once() {
    let empty = Plan {
        kind: "vpn",
        fields: Vec::new(),
        message: String::new(),
    };
    let (hub, agent, _) = setup(Some(empty));
    let connection = Connection {
        kind: "vpn".into(),
        ..Connection::default()
    };
    let outcome = agent
        .get_secrets(request(connection, "vpn", &[], ALLOW_INTERACTION))
        .await;
    let Outcome::Secrets { values, vpn, .. } = outcome else {
        panic!("not answered: {outcome:?}");
    };
    assert!(vpn && values.is_empty());
    assert_eq!(part(&hub)["requests"], json!([]));
}

#[test]
fn respond_errors_never_quote_the_values() {
    let bad = [
        json!({"id": 1, "values": {"psk": 42}}),
        json!({"id": 1, "values": PASSWORD}),
        json!({"id": 1, "values": {"psk": PASSWORD}, "extra": PASSWORD}),
        json!({"values": {"psk": PASSWORD}}),
        json!(PASSWORD),
    ];
    for params in bad {
        let err = rpc::respond_params(params).err().expect("refused");
        assert!(!err.message.contains(PASSWORD), "{}", err.message);
        assert!(!err.message.contains("42"));
    }
    let (id, values) = rpc::respond_params(json!({"id": 3, "values": {"psk": PASSWORD}})).unwrap();
    assert_eq!(id, 3);
    assert_eq!(values["psk"].as_str(), PASSWORD);
}
