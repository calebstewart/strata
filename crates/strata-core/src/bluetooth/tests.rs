use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::Semaphore;

use super::*;

const PHONE: &str = "AA:BB:CC:DD:EE:01";
const PHONE_PATH: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01";
const KEYS: &str = "AA:BB:CC:DD:EE:02";
const KEYS_PATH: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_02";
const OTHER_PATH: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_09";

/// BlueZ, in memory: `Pair()` waits until the test lets it end (`finish`)
/// or it is cancelled, and every call is recorded.
struct Fake {
    devices: Mutex<Vec<Device>>,
    calls: Mutex<Vec<String>>,
    /// What the pairing ends with.
    outcome: Mutex<Result<(), BluezError>>,
    gate: Semaphore,
    connect_fails: bool,
}

impl Fake {
    fn new() -> Arc<Self> {
        Self::with(false)
    }

    fn with(connect_fails: bool) -> Arc<Self> {
        let device = |path: &str, address: &str, name: &str, icon: &str, paired| Device {
            path: path.into(),
            address: address.into(),
            name: name.into(),
            icon: icon.into(),
            paired,
        };
        Arc::new(Self {
            devices: Mutex::new(vec![
                device(PHONE_PATH, PHONE, "Pixel 8", "phone", false),
                device(KEYS_PATH, KEYS, "MX Keys", "input-keyboard", false),
                device(OTHER_PATH, "AA:BB:CC:DD:EE:09", "Old", "", true),
            ]),
            calls: Mutex::new(Vec::new()),
            outcome: Mutex::new(Ok(())),
            gate: Semaphore::new(0),
            connect_fails,
        })
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn record(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    /// The pairing in progress ends with `outcome`.
    fn finish(&self, outcome: Result<(), BluezError>) {
        *self.outcome.lock().unwrap() = outcome;
        self.gate.add_permits(1);
    }
}

impl Bluez for Fake {
    fn find<'a>(&'a self, address: &'a str) -> BoxFuture<'a, Result<Option<Device>, BluezError>> {
        Box::pin(async move {
            Ok(self
                .devices
                .lock()
                .unwrap()
                .iter()
                .find(|d| d.address == address)
                .cloned())
        })
    }

    fn pair<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>> {
        Box::pin(async move {
            self.record(format!("pair {path}"));
            self.gate.acquire().await.unwrap().forget();
            self.outcome.lock().unwrap().clone()
        })
    }

    fn cancel_pairing<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>> {
        Box::pin(async move {
            self.record(format!("cancel {path}"));
            self.finish(Err(BluezError::new(
                "org.bluez.Error.AuthenticationCanceled",
                "Authentication Canceled",
            )));
            Ok(())
        })
    }

    fn trust<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>> {
        Box::pin(async move {
            self.record(format!("trust {path}"));
            Ok(())
        })
    }

    fn connect<'a>(&'a self, path: &'a str) -> BoxFuture<'a, Result<(), BluezError>> {
        Box::pin(async move {
            self.record(format!("connect {path}"));
            if self.connect_fails {
                Err(BluezError::new(
                    "org.bluez.Error.Failed",
                    "br-connection-profile-unavailable",
                ))
            } else {
                Ok(())
            }
        })
    }
}

fn setup(fake: &Arc<Fake>) -> (Arc<StateHub>, Arc<Agent>) {
    let hub = Arc::new(StateHub::new());
    let agent = Agent::new(hub.clone(), Status::Registered);
    agent.attach(Some(fake.clone()));
    (hub, agent)
}

fn part(hub: &StateHub) -> Value {
    hub.snapshot()
        .parts
        .get(PART)
        .cloned()
        .unwrap_or(Value::Null)
}

/// Waits (in virtual time, or a few real yields) for `f` to hold.
async fn until(hub: &StateHub, f: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        let p = part(hub);
        if f(&p) {
            return p;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("timed out; part is {}", part(hub));
}

fn request_id(p: &Value) -> u64 {
    p["request"]["id"].as_u64().unwrap()
}

/// Starts pairing `address` on a task, and waits for it to be in the part.
async fn start(
    hub: &Arc<StateHub>,
    agent: &Arc<Agent>,
    address: &'static str,
) -> tokio::task::JoinHandle<Result<bool, String>> {
    let a = agent.clone();
    let task = tokio::spawn(async move { a.pair(address).await });
    until(hub, |p| p["pairing"]["address"] == address).await;
    task
}

#[tokio::test]
async fn publishes_the_status_and_nothing_else() {
    let hub = Arc::new(StateHub::new());
    let agent = Agent::new(hub.clone(), Status::Off);
    assert_eq!(
        part(&hub),
        json!({ "agent": "off", "pairing": null, "request": null })
    );
    agent.set_status(Status::Registered);
    assert_eq!(part(&hub)["agent"], "registered");
}

#[tokio::test]
async fn pairs_then_trusts_and_connects() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    let p = part(&hub);
    assert_eq!(p["pairing"]["name"], "Pixel 8");
    assert_eq!(p["pairing"]["icon"], "phone");
    fake.finish(Ok(()));
    assert_eq!(task.await.unwrap(), Ok(true));
    assert_eq!(
        fake.calls(),
        vec![
            format!("pair {PHONE_PATH}"),
            format!("trust {PHONE_PATH}"),
            format!("connect {PHONE_PATH}"),
        ]
    );
    assert_eq!(part(&hub)["pairing"], Value::Null);
}

#[tokio::test]
async fn paired_but_not_connected_still_succeeds() {
    let fake = Fake::with(true);
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    fake.finish(Ok(()));
    assert_eq!(task.await.unwrap(), Ok(false));
}

#[tokio::test]
async fn already_exists_counts_as_paired() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    fake.finish(Err(BluezError::new(
        "org.bluez.Error.AlreadyExists",
        "Already Exists",
    )));
    assert_eq!(task.await.unwrap(), Ok(true));
    assert!(fake.calls().contains(&format!("trust {PHONE_PATH}")));
}

#[tokio::test]
async fn a_failed_pairing_says_why_and_trusts_nothing() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    fake.finish(Err(BluezError::new(
        "org.bluez.Error.AuthenticationFailed",
        "Authentication Failed",
    )));
    assert_eq!(
        task.await.unwrap(),
        Err("The codes didn't match, or the device refused".into())
    );
    assert_eq!(fake.calls(), vec![format!("pair {PHONE_PATH}")]);
    assert_eq!(part(&hub)["pairing"], Value::Null);
}

#[tokio::test]
async fn refuses_unknown_paired_and_second_pairings() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    assert_eq!(
        agent.pair("00:00:00:00:00:00").await,
        Err("The device is gone".into())
    );
    assert_eq!(
        agent.pair("AA:BB:CC:DD:EE:09").await,
        Err("Already paired".into())
    );
    let task = start(&hub, &agent, PHONE).await;
    assert_eq!(
        agent.pair(KEYS).await,
        Err("Already pairing a device".into())
    );
    fake.finish(Ok(()));
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn without_bluez_nothing_pairs() {
    let hub = Arc::new(StateHub::new());
    let agent = Agent::new(hub, Status::Unavailable);
    assert_eq!(
        agent.pair(PHONE).await,
        Err("Bluetooth is not available".into())
    );
}

#[tokio::test]
async fn a_confirmed_code_is_answered() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    let a = agent.clone();
    let ask = tokio::spawn(async move { a.ask(PHONE_PATH, Ask::Confirm(48_213)).await });
    let p = until(&hub, |p| !p["request"].is_null()).await;
    assert_eq!(p["request"]["kind"], "confirm");
    // Six digits, as both devices show it.
    assert_eq!(p["request"]["code"], "048213");
    assert_eq!(p["request"]["name"], "Pixel 8");
    let id = request_id(&p);
    assert!(agent.shown(id));
    assert!(agent.confirm(id));
    assert_eq!(ask.await.unwrap(), Ok(Reply::Yes));
    assert_eq!(part(&hub)["request"], Value::Null);
    fake.finish(Ok(()));
    task.await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_request_no_shell_shows_is_rejected() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    let outcome = agent.ask(PHONE_PATH, Ask::Confirm(1)).await;
    assert!(matches!(outcome, Err(Refusal::Rejected(_))), "{outcome:?}");
    assert_eq!(part(&hub)["request"], Value::Null);
    fake.finish(Ok(()));
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn requests_for_other_pairings_are_rejected_at_once() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    // No pairing at all: a device pairing to this machine.
    let outcome = agent.ask(PHONE_PATH, Ask::Authorize).await;
    assert!(matches!(outcome, Err(Refusal::Rejected(_))));
    assert!(!agent.show(PHONE_PATH, Show::Pin("0000".into())));
    // strata pairs one device; another asks.
    let task = start(&hub, &agent, PHONE).await;
    let outcome = agent.ask(KEYS_PATH, Ask::Pin).await;
    assert!(matches!(outcome, Err(Refusal::Rejected(_))));
    assert_eq!(part(&hub)["request"], Value::Null);
    fake.finish(Ok(()));
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_typed_pin_goes_to_bluez_and_never_into_the_part() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    let a = agent.clone();
    let ask = tokio::spawn(async move { a.ask(PHONE_PATH, Ask::Pin).await });
    let p = until(&hub, |p| !p["request"].is_null()).await;
    assert_eq!(p["request"]["kind"], "pin");
    assert_eq!(p["request"]["code"], Value::Null);
    let id = request_id(&p);
    assert!(agent.shown(id));
    // Confirming is not an answer to a PIN request.
    assert!(!agent.confirm(id));
    assert_eq!(
        agent.respond(id, Secret::new(String::new())),
        Responded::Invalid("a PIN is 1 to 16 characters")
    );
    assert_eq!(
        agent.respond(id, Secret::new("8264".into())),
        Responded::Sent
    );
    assert_eq!(
        ask.await.unwrap(),
        Ok(Reply::Pin(Pin(Secret::new("8264".into()))))
    );
    assert!(!part(&hub).to_string().contains("8264"));
    fake.finish(Ok(()));
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_typed_passkey_must_be_six_digits_at_most() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    let a = agent.clone();
    let ask = tokio::spawn(async move { a.ask(PHONE_PATH, Ask::Passkey).await });
    let p = until(&hub, |p| !p["request"].is_null()).await;
    let id = request_id(&p);
    assert!(agent.shown(id));
    for bad in ["1234567", "12a4", ""] {
        assert_eq!(
            agent.respond(id, Secret::new(bad.into())),
            Responded::Invalid("a passkey is up to 6 digits"),
            "{bad:?}"
        );
    }
    assert_eq!(
        agent.respond(id, Secret::new(" 004821 ".into())),
        Responded::Sent
    );
    assert_eq!(ask.await.unwrap(), Ok(Reply::Passkey(4821)));
    fake.finish(Ok(()));
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_code_to_type_on_the_device_follows_the_keys_and_ends_with_the_pairing() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, KEYS).await;
    assert!(agent.show(
        KEYS_PATH,
        Show::Passkey {
            passkey: 482_913,
            entered: 0
        }
    ));
    let p = part(&hub);
    assert_eq!(p["request"]["kind"], "displayPasskey");
    assert_eq!(p["request"]["code"], "482913");
    assert_eq!(p["request"]["entered"], 0);
    let id = request_id(&p);
    assert!(agent.show(
        KEYS_PATH,
        Show::Passkey {
            passkey: 482_913,
            entered: 3
        }
    ));
    let p = part(&hub);
    // The same request, changed in place.
    assert_eq!(request_id(&p), id);
    assert_eq!(p["request"]["entered"], 3);
    // Nothing to answer.
    assert!(!agent.confirm(id));
    fake.finish(Ok(()));
    task.await.unwrap().unwrap();
    assert_eq!(part(&hub)["request"], Value::Null);
}

#[tokio::test]
async fn cancelling_rejects_the_request_and_stops_the_pairing() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    let a = agent.clone();
    let ask = tokio::spawn(async move { a.ask(PHONE_PATH, Ask::Confirm(7)).await });
    let p = until(&hub, |p| !p["request"].is_null()).await;
    assert!(agent.shown(request_id(&p)));
    assert!(agent.cancel().await);
    assert!(matches!(ask.await.unwrap(), Err(Refusal::Canceled(_))));
    assert_eq!(task.await.unwrap(), Err("Cancelled".into()));
    assert!(fake.calls().contains(&format!("cancel {PHONE_PATH}")));
    assert_eq!(
        part(&hub),
        json!({ "agent": "registered", "pairing": null, "request": null })
    );
    // Nothing left to cancel.
    assert!(!agent.cancel().await);
}

#[tokio::test]
async fn bluez_cancelling_takes_the_request_down() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    let task = start(&hub, &agent, PHONE).await;
    let a = agent.clone();
    let ask = tokio::spawn(async move { a.ask(PHONE_PATH, Ask::Confirm(7)).await });
    let p = until(&hub, |p| !p["request"].is_null()).await;
    let id = request_id(&p);
    assert!(agent.shown(id));
    agent.bluez_cancel();
    assert!(matches!(ask.await.unwrap(), Err(Refusal::Canceled(_))));
    assert_eq!(part(&hub)["request"], Value::Null);
    assert!(!agent.confirm(id));
    fake.finish(Err(BluezError::new(
        "org.bluez.Error.AuthenticationCanceled",
        "",
    )));
    assert_eq!(task.await.unwrap(), Err("Cancelled".into()));
}

#[tokio::test]
async fn services_are_authorized_only_for_the_device_pairing() {
    let fake = Fake::new();
    let (hub, agent) = setup(&fake);
    // Paired but untrusted (BlueZ asks only then): not strata's to allow.
    assert!(!agent.authorize_service(OTHER_PATH));
    assert!(!agent.authorize_service(PHONE_PATH));
    let task = start(&hub, &agent, PHONE).await;
    assert!(agent.authorize_service(PHONE_PATH));
    assert!(!agent.authorize_service(KEYS_PATH));
    fake.finish(Ok(()));
    task.await.unwrap().unwrap();
}

#[test]
fn errors_are_explained() {
    let e = |name: &str| BluezError::new(format!("org.bluez.Error.{name}"), "raw").explain();
    assert_eq!(e("AuthenticationRejected"), "Rejected by the device");
    assert_eq!(
        e("AuthenticationTimeout"),
        "The device didn't answer in time"
    );
    assert_eq!(
        e("ConnectionAttemptFailed"),
        "Couldn't reach the device. Is it in pairing mode?"
    );
    assert_eq!(e("SomethingNew"), "raw");
    assert_eq!(BluezError::new("x", "").explain(), "Pairing failed");
}

#[test]
fn a_pin_is_never_printed() {
    assert_eq!(
        format!("{:?}", Reply::Pin(Pin(Secret::new("8264".into())))),
        "Pin(Pin(…))"
    );
}

#[test]
fn passkeys_and_pins() {
    assert_eq!(parse_passkey("000000"), Some(0));
    assert_eq!(parse_passkey("999999"), Some(999_999));
    assert_eq!(parse_passkey("1000000"), None);
    assert_eq!(parse_passkey("-1"), None);
    assert!(valid_pin("0000"));
    assert!(valid_pin("sixteen-chars-ok"));
    assert!(!valid_pin("seventeen-chars-x"));
    assert!(!valid_pin("a\nb"));
}
