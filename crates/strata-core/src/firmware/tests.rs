use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Mutex as StdMutex;

use serde_json::{json, Value};
use zbus::zvariant::{OwnedValue, Value as ZValue};

use super::dbus::{updatable, upgrade, Device, UPDATABLE};
use super::*;
use crate::state::StateHub;

#[derive(Default)]
struct Recorder {
    launches: StdMutex<Vec<Vec<String>>>,
}

impl Spawner for Recorder {
    fn spawn(&self, argv: &[String], _cwd: &Path) -> std::io::Result<i64> {
        let mut launches = self.launches.lock().unwrap();
        launches.push(argv.to_vec());
        Ok(1000 + launches.len() as i64)
    }
}

/// fwupd as a test wants it.
struct Fake {
    answer: StdMutex<Result<Vec<Upgrade>, String>>,
    asked: AtomicUsize,
}

impl Fake {
    fn new(upgrades: Vec<Upgrade>) -> Arc<Self> {
        Arc::new(Self {
            answer: StdMutex::new(Ok(upgrades)),
            asked: AtomicUsize::new(0),
        })
    }

    fn set(&self, answer: Result<Vec<Upgrade>, String>) {
        *self.answer.lock().unwrap() = answer;
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl Fwupd for Fake {
    fn upgrades(&self) -> BoxFuture<'_, Result<Vec<Upgrade>, String>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let answer = self.answer.lock().unwrap().clone();
        Box::pin(async move { answer })
    }
}

fn bios(version: &str) -> Upgrade {
    Upgrade {
        device_id: "f857".into(),
        device: "System Firmware".into(),
        vendor: "Framework".into(),
        current: "0.0.3.6".into(),
        appstream_id: "work.frame.Laptop13.BIOS.firmware".into(),
        name: "Laptop 13 BIOS".into(),
        version: version.into(),
        summary: "Framework Laptop 13 System Firmware".into(),
        issues: Vec::new(),
    }
}

fn dock() -> Upgrade {
    Upgrade {
        device_id: "8093".into(),
        device: "Hub".into(),
        vendor: "Genesys Logic, Inc.".into(),
        current: "10.1".into(),
        appstream_id: "com.genesys.hub.firmware".into(),
        name: "Hub".into(),
        version: "10.2".into(),
        summary: String::new(),
        issues: vec!["CVE-2026-1".into()],
    }
}

struct Fixture {
    hub: Arc<StateHub>,
    store: Store,
    router: Arc<Notifications>,
    spawner: Arc<Recorder>,
    now: Arc<AtomicI64>,
}

impl Fixture {
    fn new() -> Self {
        let hub = Arc::new(StateHub::new());
        let store = Store::open_in_memory().unwrap();
        let router = Notifications::new(store.clone(), hub.clone()).unwrap();
        Self {
            hub,
            store,
            router,
            spawner: Arc::new(Recorder::default()),
            now: Arc::new(AtomicI64::new(1_800_000_000_000)),
        }
    }

    /// A Firmware on the fixture's store (a new one is strata-core
    /// restarted).
    fn firmware(&self, security_only: bool) -> Arc<Firmware> {
        let now = self.now.clone();
        Firmware::with_clock(
            &FirmwareConfig {
                enable: true,
                security_only,
                fwupdmgr: "/run/current-system/sw/bin/fwupdmgr".into(),
            },
            self.router.clone(),
            self.store.clone(),
            Launcher {
                terminal: TerminalConfig {
                    command: vec!["alacritty".into()],
                    launcher: Vec::new(),
                    ..TerminalConfig::default()
                },
                spawner: self.spawner.clone(),
                fwupdmgr: "/run/current-system/sw/bin/fwupdmgr".into(),
            },
            Arc::new(move || now.load(Ordering::SeqCst)),
        )
    }

    fn history(&self) -> Vec<Value> {
        self.hub.snapshot().parts["notifications"]["history"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn launches(&self) -> Vec<Vec<String>> {
        std::mem::take(&mut *self.spawner.launches.lock().unwrap())
    }

    fn advance_days(&self, days: i64) {
        self.now
            .fetch_add(days * 24 * 60 * 60 * 1000, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn a_release_is_announced_once_and_not_again_after_a_restart() {
    let f = Fixture::new();
    let fwupd = Fake::new(vec![bios("0.0.3.8")]);
    let firmware = f.firmware(false);
    assert_eq!(firmware.check(fwupd.as_ref()).await.len(), 1);
    assert!(firmware.check(fwupd.as_ref()).await.is_empty());

    let history = f.history();
    assert_eq!(history.len(), 1);
    let n = &history[0];
    assert_eq!(n["app"], json!(APP));
    assert_eq!(n["summary"], json!("Framework System Firmware 0.0.3.8"));
    assert_eq!(n["urgency"], json!("low"));
    // Low urgency: the history, already read; never a toast.
    assert_eq!(f.hub.snapshot().parts["notifications"]["toasts"], json!([]));
    assert_eq!(f.hub.snapshot().parts["notifications"]["unread"], json!(0));

    // Restarted: the same release is remembered.
    let again = f.firmware(false);
    assert!(again.check(fwupd.as_ref()).await.is_empty());
    assert_eq!(f.history().len(), 1);
}

#[tokio::test]
async fn a_newer_release_replaces_the_open_notice_for_its_device() {
    let f = Fixture::new();
    let fwupd = Fake::new(vec![bios("0.0.3.7"), dock()]);
    let firmware = f.firmware(false);
    let first = firmware.check(fwupd.as_ref()).await;
    assert_eq!(first.len(), 2);

    fwupd.set(Ok(vec![bios("0.0.3.8"), dock()]));
    let second = firmware.check(fwupd.as_ref()).await;
    // Only the new release, in the BIOS notice's place.
    assert_eq!(second, vec![first[0]]);
    let summaries: Vec<Value> = f.history().iter().map(|n| n["summary"].clone()).collect();
    assert_eq!(summaries.len(), 2);
    assert!(summaries.contains(&json!("Framework System Firmware 0.0.3.8")));
    assert!(summaries.contains(&json!("Genesys Logic, Inc. Hub 10.2")));
}

#[tokio::test]
async fn security_only_skips_releases_without_issues() {
    let f = Fixture::new();
    let fwupd = Fake::new(vec![bios("0.0.3.8"), dock()]);
    let firmware = f.firmware(true);
    assert_eq!(firmware.check(fwupd.as_ref()).await.len(), 1);
    let history = f.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["summary"], json!("Genesys Logic, Inc. Hub 10.2"));

    // Skipped is not announced: without the filter it is still new.
    let all = f.firmware(false);
    assert_eq!(all.check(fwupd.as_ref()).await.len(), 1);
}

#[tokio::test]
async fn update_runs_fwupdmgr_in_the_terminal_and_dismiss_does_not() {
    let f = Fixture::new();
    let fwupd = Fake::new(vec![bios("0.0.3.8"), dock()]);
    let firmware = f.firmware(false);
    let ids = firmware.check(fwupd.as_ref()).await;

    firmware.on_outcome(
        ids[1],
        Outcome::Closed(crate::notifications::CloseReason::Dismissed),
    );
    assert!(f.launches().is_empty());

    firmware.on_outcome(ids[0], Outcome::Action(UPDATE.into()));
    let launches = f.launches();
    assert_eq!(launches.len(), 1);
    let argv = &launches[0];
    assert_eq!(argv[0], "alacritty");
    assert_eq!(
        argv[argv.len() - 2..],
        ["/run/current-system/sw/bin/fwupdmgr", "update"]
    );
    // Then the user's shell, so what fwupdmgr said stays.
    assert!(argv.iter().any(|a| a.contains("exec \"${SHELL")));

    // Once: the notice is done with.
    firmware.on_outcome(ids[0], Outcome::Action(UPDATE.into()));
    assert!(f.launches().is_empty());
}

#[tokio::test]
async fn clicking_the_notice_updates_too() {
    let f = Fixture::new();
    let fwupd = Fake::new(vec![bios("0.0.3.8")]);
    let firmware = f.firmware(false);
    let ids = firmware.check(fwupd.as_ref()).await;
    firmware.on_outcome(ids[0], Outcome::Action("default".into()));
    assert_eq!(f.launches().len(), 1);
}

#[tokio::test]
async fn without_fwupd_nothing_is_announced_until_it_answers() {
    let f = Fixture::new();
    let fwupd = Fake::new(Vec::new());
    fwupd.set(Err("org.freedesktop.DBus.Error.ServiceUnknown".into()));
    let firmware = f.firmware(false);
    assert!(firmware.check(fwupd.as_ref()).await.is_empty());
    assert!(firmware.lock().unreachable);
    assert!(firmware.check(fwupd.as_ref()).await.is_empty());
    assert!(f.history().is_empty());

    fwupd.set(Ok(vec![bios("0.0.3.8")]));
    assert_eq!(firmware.check(fwupd.as_ref()).await.len(), 1);
    assert!(!firmware.lock().unreachable);
}

#[tokio::test]
async fn a_release_not_offered_for_long_is_forgotten() {
    let f = Fixture::new();
    let fwupd = Fake::new(vec![bios("0.0.3.8"), dock()]);
    let firmware = f.firmware(false);
    firmware.check(fwupd.as_ref()).await;

    // The dock's release is still offered, and kept fresh; the BIOS's is
    // not (installed, say).
    fwupd.set(Ok(vec![dock()]));
    f.advance_days(100);
    firmware.check(fwupd.as_ref()).await;
    f.advance_days(100);
    firmware.check(fwupd.as_ref()).await;
    let rows: Vec<String> = {
        let conn = f.store.conn();
        let mut stmt = conn
            .prepare("SELECT release FROM firmware_announced ORDER BY release")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(rows, vec![dock().key()]);
}

#[test]
fn the_notice_says_what_and_why() {
    let mut u = dock();
    u.issues = (1..=5).map(|i| format!("CVE-2026-{i}")).collect();
    let n = notice(&u);
    assert_eq!(n.summary, "Genesys Logic, Inc. Hub 10.2");
    assert_eq!(
        n.body,
        "Installed: 10.1\nSecurity fixes: CVE-2026-1, CVE-2026-2, CVE-2026-3 and 2 more\nUpdate runs fwupdmgr update in a terminal."
    );
    assert_eq!(n.urgency, Urgency::Low);
    assert_eq!(n.source, Source::System);
    let keys: Vec<&str> = n.actions.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["default", UPDATE]);

    let n = notice(&bios("0.0.3.8"));
    assert_eq!(n.summary, "Framework System Firmware 0.0.3.8");
    assert!(n
        .body
        .starts_with("Framework Laptop 13 System Firmware\nInstalled: 0.0.3.6\n"));

    // The vendor is not said twice; a device without a name has the
    // release's.
    let mut u = bios("1");
    u.device = "Framework Laptop 13 EC".into();
    assert_eq!(notice(&u).summary, "Framework Laptop 13 EC 1");
    u.device = String::new();
    u.vendor = String::new();
    assert_eq!(notice(&u).summary, "Laptop 13 BIOS 1");
}

#[test]
fn a_release_is_known_by_its_appstream_id_or_its_device() {
    assert_eq!(bios("3").key(), "work.frame.Laptop13.BIOS.firmware@3");
    let mut u = bios("3");
    u.appstream_id = String::new();
    assert_eq!(u.key(), "f857@3");
}

fn dict(entries: Vec<(&str, ZValue<'static>)>) -> HashMap<String, OwnedValue> {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.try_to_owned().unwrap()))
        .collect()
}

#[test]
fn fwupd_dictionaries_are_read() {
    // As fwupd 2.1 gives them (busctl's view of a Framework machine).
    let firmware = dict(vec![
        ("DeviceId", ZValue::from("f8571b25")),
        ("Name", ZValue::from("System Firmware")),
        ("Vendor", ZValue::from("Framework")),
        ("Version", ZValue::from("0.0.3.6")),
        ("Flags", ZValue::from(570_425_643_u64)),
    ]);
    let cpu = dict(vec![
        ("DeviceId", ZValue::from("4bde70ba")),
        ("Name", ZValue::from("RYZEN AI MAX+ 395")),
        ("Flags", ZValue::from(1_u64)),
    ]);
    let no_id = dict(vec![("Flags", ZValue::from(UPDATABLE))]);
    assert_eq!(updatable(&cpu), None);
    assert_eq!(updatable(&no_id), None);
    let device = updatable(&firmware).unwrap();
    assert_eq!(
        device,
        Device {
            id: "f8571b25".into(),
            name: "System Firmware".into(),
            vendor: "Framework".into(),
            version: "0.0.3.6".into(),
        }
    );

    let release = dict(vec![
        (
            "AppstreamId",
            ZValue::from("work.frame.Desktop.BIOS.firmware"),
        ),
        ("Name", ZValue::from("Desktop Ryzen AI MAX 300")),
        ("Version", ZValue::from("0.0.3.7")),
        ("Summary", ZValue::from("Framework Desktop System Firmware")),
        ("Urgency", ZValue::from(3_u32)),
        ("Issues", ZValue::from(vec!["431093", "CVE-2026-6727", ""])),
    ]);
    let u = upgrade(&device, &release).unwrap();
    assert_eq!(u.device_id, "f8571b25");
    assert_eq!(u.current, "0.0.3.6");
    assert_eq!(u.version, "0.0.3.7");
    assert_eq!(u.issues, ["431093", "CVE-2026-6727"]);
    assert!(u.security());

    let unversioned = dict(vec![("Name", ZValue::from("x"))]);
    assert_eq!(upgrade(&device, &unversioned), None);
}

/// Lets the run task take what was sent.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn run_asks_after_start_after_changes_and_daily() {
    let f = Fixture::new();
    let fwupd = Fake::new(Vec::new());
    let firmware = f.firmware(false);
    let (tx, rx) = mpsc::channel(1);
    tokio::spawn(firmware.clone().run(fwupd.clone(), rx));

    settle().await;
    tokio::time::sleep(FIRST_CHECK - Duration::from_secs(1)).await;
    assert_eq!(fwupd.asked(), 0);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fwupd.asked(), 1);

    // A Changed right after strata's own look is its echo.
    tx.send(()).await.unwrap();
    settle().await;
    tokio::time::sleep(SETTLE * 2).await;
    assert_eq!(fwupd.asked(), 1);

    // Later, a burst of them is one look, SETTLE after the last.
    tokio::time::sleep(QUIET).await;
    tx.send(()).await.unwrap();
    settle().await;
    tokio::time::sleep(SETTLE / 2).await;
    tx.send(()).await.unwrap();
    settle().await;
    tokio::time::sleep(SETTLE / 2 + Duration::from_secs(1)).await;
    assert_eq!(fwupd.asked(), 1);
    tokio::time::sleep(SETTLE / 2).await;
    assert_eq!(fwupd.asked(), 2);

    // And daily without any.
    tokio::time::sleep(DAILY - Duration::from_secs(1)).await;
    assert_eq!(fwupd.asked(), 2);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fwupd.asked(), 3);
}

#[tokio::test(start_paused = true)]
async fn run_hears_the_notices_update() {
    let f = Fixture::new();
    let fwupd = Fake::new(vec![bios("0.0.3.8")]);
    let firmware = f.firmware(false);
    let (_tx, rx) = mpsc::channel(1);
    tokio::spawn(firmware.clone().run(fwupd.clone(), rx));
    tokio::time::sleep(FIRST_CHECK + Duration::from_secs(1)).await;
    let id = f.history()[0]["id"].as_u64().unwrap() as u32;
    f.router.invoke(id, UPDATE).unwrap();
    settle().await;
    assert_eq!(f.launches().len(), 1);
}
