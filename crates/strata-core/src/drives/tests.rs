use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex as StdMutex;

use serde_json::{json, Value};
use zbus::zvariant::{ObjectPath, OwnedValue, Value as ZValue};

use super::dbus::{drives as read_drives, Interfaces, Objects};
use super::rpc::respond_params;
use super::*;
use crate::state::StateHub;

#[derive(Default)]
struct Recorder {
    launches: StdMutex<Vec<(Vec<String>, PathBuf)>>,
}

impl Spawner for Recorder {
    fn spawn(&self, argv: &[String], cwd: &Path) -> std::io::Result<i64> {
        let mut launches = self.launches.lock().unwrap();
        launches.push((argv.to_vec(), cwd.to_path_buf()));
        Ok(1000 + launches.len() as i64)
    }
}

const CLEARTEXT: &str = "/org/freedesktop/UDisks2/block_devices/dm_2d0";

/// udisks as a test wants it: the calls change the drives as udisks would.
#[derive(Default)]
struct Fake {
    drives: StdMutex<Vec<Drive>>,
    calls: StdMutex<Vec<String>>,
    /// The next call of this method fails so.
    fail: StdMutex<HashMap<&'static str, UdisksError>>,
    /// An unlocked container holds no filesystem (LVM, say).
    no_filesystem: std::sync::atomic::AtomicBool,
}

impl Fake {
    fn new(drives: Vec<Drive>) -> Arc<Self> {
        let fake = Self::default();
        *fake.drives.lock().unwrap() = drives;
        Arc::new(fake)
    }

    fn set(&self, drives: Vec<Drive>) {
        *self.drives.lock().unwrap() = drives;
    }

    fn fail(&self, method: &'static str, err: UdisksError) {
        self.fail.lock().unwrap().insert(method, err);
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    fn call(&self, method: &'static str, arg: &str) -> Result<(), UdisksError> {
        self.calls.lock().unwrap().push(format!("{method} {arg}"));
        match self.fail.lock().unwrap().remove(method) {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn volume<R>(&self, f: impl Fn(&mut Volume) -> Option<R>) -> Option<R> {
        let mut drives = self.drives.lock().unwrap();
        drives
            .iter_mut()
            .flat_map(|d| d.volumes.iter_mut())
            .find_map(f)
    }
}

impl Udisks for Fake {
    fn drives(&self) -> BoxFuture<'_, Result<Vec<Drive>, String>> {
        let drives = self.drives.lock().unwrap().clone();
        Box::pin(async move { Ok(drives) })
    }

    fn mount<'a>(&'a self, fs: &'a str) -> BoxFuture<'a, Result<String, UdisksError>> {
        Box::pin(async move {
            self.call("mount", fs)?;
            Ok(self
                .volume(|v| {
                    (v.filesystem.as_deref() == Some(fs)).then(|| {
                        let at = format!("/run/media/alex/{}", v.label);
                        v.mounts = vec![at.clone()];
                        at
                    })
                })
                .unwrap_or_default())
        })
    }

    fn unmount<'a>(&'a self, fs: &'a str) -> BoxFuture<'a, Result<(), UdisksError>> {
        Box::pin(async move {
            self.call("unmount", fs)?;
            self.volume(|v| (v.filesystem.as_deref() == Some(fs)).then(|| v.mounts.clear()));
            Ok(())
        })
    }

    fn unlock<'a>(
        &'a self,
        block: &'a str,
        passphrase: &'a Secret,
    ) -> BoxFuture<'a, Result<String, UdisksError>> {
        Box::pin(async move {
            self.call("unlock", block)?;
            if passphrase.as_str() != "right" {
                return Err(UdisksError::new(
                    "org.freedesktop.UDisks2.Error.Failed",
                    "Error unlocking /dev/sdb1: Failed to activate device: Operation not permitted",
                ));
            }
            self.volume(|v| {
                (v.block == block).then(|| {
                    v.cleartext = Some(CLEARTEXT.into());
                    if !self.no_filesystem.load(std::sync::atomic::Ordering::SeqCst) {
                        v.filesystem = Some(CLEARTEXT.into());
                        v.inner_kind = "ext4".into();
                    }
                })
            });
            Ok(CLEARTEXT.into())
        })
    }

    fn lock<'a>(&'a self, block: &'a str) -> BoxFuture<'a, Result<(), UdisksError>> {
        Box::pin(async move {
            self.call("lock", block)?;
            self.volume(|v| {
                (v.block == block).then(|| {
                    v.cleartext = None;
                    v.filesystem = None;
                })
            });
            Ok(())
        })
    }

    fn power_off<'a>(&'a self, drive: &'a str) -> BoxFuture<'a, Result<(), UdisksError>> {
        Box::pin(async move {
            self.call("power_off", drive)?;
            self.drives.lock().unwrap().retain(|d| d.id != drive);
            Ok(())
        })
    }

    fn eject<'a>(&'a self, drive: &'a str) -> BoxFuture<'a, Result<(), UdisksError>> {
        Box::pin(async move { self.call("eject", drive) })
    }
}

const T7: &str = "/org/freedesktop/UDisks2/drives/Samsung_PSSD_T7_S6WB";
const T7_FS: &str = "/org/freedesktop/UDisks2/block_devices/sda1";
const KINGSTON: &str = "/org/freedesktop/UDisks2/drives/Kingston_DataTraveler";
const KINGSTON_LUKS: &str = "/org/freedesktop/UDisks2/block_devices/sdb1";

fn t7() -> Drive {
    Drive {
        id: T7.into(),
        vendor: "Samsung".into(),
        model: "PSSD T7".into(),
        size: 1_000_204_886_016,
        can_power_off: true,
        ejectable: false,
        volumes: vec![Volume {
            block: T7_FS.into(),
            device: "/dev/sda1".into(),
            label: "T7".into(),
            kind: "exfat".into(),
            size: 1_000_202_788_864,
            filesystem: Some(T7_FS.into()),
            ..Volume::default()
        }],
    }
}

fn kingston() -> Drive {
    Drive {
        id: KINGSTON.into(),
        vendor: "Kingston".into(),
        model: "DataTraveler 3.0".into(),
        size: 64_023_257_088,
        can_power_off: true,
        ejectable: false,
        volumes: vec![Volume {
            block: KINGSTON_LUKS.into(),
            device: "/dev/sdb1".into(),
            label: "secret".into(),
            kind: "crypto_LUKS".into(),
            size: 64_000_000_000,
            encrypted: true,
            ..Volume::default()
        }],
    }
}

struct Fixture {
    hub: Arc<StateHub>,
    spawner: Arc<Recorder>,
    drives: Arc<Drives>,
    fake: Arc<Fake>,
}

impl Fixture {
    /// Drives primed with `present`: those are there at the start.
    async fn new(present: Vec<Drive>) -> Self {
        let hub = Arc::new(StateHub::new());
        let store = crate::store::Store::open_in_memory().unwrap();
        let router = Notifications::new(store, hub.clone()).unwrap();
        let spawner = Arc::new(Recorder::default());
        let drives = Drives::with_free(
            hub.clone(),
            router,
            Launcher {
                terminal: TerminalConfig {
                    command: vec!["alacritty".into()],
                    launcher: Vec::new(),
                    ..TerminalConfig::default()
                },
                spawner: spawner.clone(),
            },
            Arc::new(|_: &Path| Some(412_000_000_000)),
        );
        let fake = Fake::new(present);
        drives.attach(Some(fake.clone()));
        drives.refresh().await;
        Self {
            hub,
            spawner,
            drives,
            fake,
        }
    }

    /// udisks now has `drives`.
    async fn change(&self, drives: Vec<Drive>) {
        self.fake.set(drives);
        self.drives.refresh().await;
    }

    fn part(&self) -> Value {
        self.hub.snapshot().parts[PART].clone()
    }

    fn history(&self) -> Vec<Value> {
        self.hub.snapshot().parts["notifications"]["history"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn summaries(&self) -> Vec<String> {
        self.history()
            .iter()
            .map(|n| n["summary"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// The open notice for the drive: its id and its actions' keys.
    fn notice(&self, drive: &str) -> (u32, Option<Act>) {
        let inner = self.drives.lock();
        let (id, n) = inner
            .notices
            .iter()
            .find(|(_, n)| n.drive == drive)
            .expect("a notice for the drive");
        (*id, n.default)
    }

    fn actions(&self, summary: &str) -> Vec<String> {
        let n = self
            .history()
            .into_iter()
            .find(|n| n["summary"] == json!(summary))
            .unwrap_or_else(|| panic!("no notice {summary:?} in {:?}", self.summaries()));
        n["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["key"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[tokio::test]
async fn drives_there_at_the_start_are_listed_without_a_notice() {
    let f = Fixture::new(vec![t7()]).await;
    assert!(f.history().is_empty());
    let part = f.part();
    assert_eq!(part["status"], json!("ready"));
    let d = &part["drives"][0];
    assert_eq!(d["id"], json!(T7));
    assert_eq!(d["label"], json!("Samsung PSSD T7"));
    assert_eq!(d["sizeText"], json!("1 TB"));
    assert_eq!(d["contents"], json!("exFAT \u{b7} \u{201c}T7\u{201d}"));
    assert_eq!(d["mounted"], json!(false));
    assert_eq!(d["mountable"], json!(true));
    assert_eq!(d["free"], Value::Null);
    assert_eq!(d["canEject"], json!(true));
    assert_eq!(d["busy"], json!(""));
}

#[tokio::test]
async fn plugging_in_asks_and_mount_mounts() {
    let f = Fixture::new(Vec::new()).await;
    f.change(vec![t7()]).await;
    assert_eq!(f.summaries(), vec!["Samsung PSSD T7 \u{b7} 1 TB"]);
    let n = &f.history()[0];
    assert_eq!(n["app"], json!(APP));
    assert_eq!(n["urgency"], json!("normal"));
    assert_eq!(n["body"], json!("exFAT \u{b7} \u{201c}T7\u{201d}"));
    assert_eq!(
        f.actions("Samsung PSSD T7 \u{b7} 1 TB"),
        vec!["default", "mount"]
    );
    // It toasts: normal, not low.
    assert_eq!(
        f.hub.snapshot().parts["notifications"]["toasts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Nothing mounted until asked.
    assert!(f.fake.calls().is_empty());

    let (id, default) = f.notice(T7);
    assert_eq!(default, Some(Act::Mount));
    let (act, drive) = f
        .drives
        .on_outcome(id, &Outcome::Action("mount".into()))
        .unwrap();
    assert_eq!((act, drive.as_str()), (Act::Mount, T7));
    f.drives.act(act, &drive).await;
    assert_eq!(f.fake.calls(), vec![format!("mount {T7_FS}")]);

    assert!(f
        .summaries()
        .contains(&"Samsung PSSD T7 mounted".to_owned()));
    assert_eq!(
        f.actions("Samsung PSSD T7 mounted"),
        vec!["default", "open", "eject"]
    );
    let d = &f.part()["drives"][0];
    assert_eq!(d["mounts"], json!(["/run/media/alex/T7"]));
    assert_eq!(d["freeText"], json!("412 GB"));
    assert_eq!(d["busy"], json!(""));
}

#[tokio::test]
async fn open_runs_the_terminal_at_the_mount_point() {
    let f = Fixture::new(vec![t7()]).await;
    assert_eq!(
        f.drives.open(T7),
        Err("Samsung PSSD T7 is not mounted".into())
    );
    f.drives.mount(T7).await.unwrap();
    f.drives.open(T7).unwrap();
    let launches = std::mem::take(&mut *f.spawner.launches.lock().unwrap());
    assert_eq!(launches.len(), 1);
    let (argv, cwd) = &launches[0];
    assert_eq!(
        argv,
        &vec![
            "alacritty".to_owned(),
            "--working-directory".into(),
            "/run/media/alex/T7".into()
        ]
    );
    assert_eq!(cwd, &PathBuf::from("/run/media/alex/T7"));
}

/// The summaries of the toasts shown since `events` was taken.
fn toasts(events: &mut tokio::sync::broadcast::Receiver<crate::state::Event>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(e) = events.try_recv() {
        if let Some(summary) = e.params.get("summary").and_then(Value::as_str) {
            out.push(summary.to_owned());
        }
    }
    out
}

#[tokio::test]
async fn eject_unmounts_then_powers_off() {
    let f = Fixture::new(vec![t7()]).await;
    f.drives.mount(T7).await.unwrap();
    f.fake.calls();
    let mut events = f.hub.events();
    f.drives.eject(T7).await.unwrap();
    // Powered off while ejecting: never taken for pulled, not even for a
    // moment.
    let shown = toasts(&mut events);
    assert!(
        shown.contains(&"Samsung PSSD T7 is safe to remove".to_owned()),
        "{shown:?}"
    );
    assert!(
        !shown.iter().any(|s| s.contains("without ejecting")),
        "{shown:?}"
    );
    assert_eq!(
        f.fake.calls(),
        vec![format!("unmount {T7_FS}"), format!("power_off {T7}")]
    );
    assert!(f
        .summaries()
        .contains(&"Samsung PSSD T7 is safe to remove".to_owned()));
    // Powered off: gone from udisks, and no warning for it.
    assert_eq!(f.part()["drives"], json!([]));
    assert!(!f.summaries().iter().any(|s| s.contains("without ejecting")));
}

#[tokio::test]
async fn a_drive_in_use_says_so_and_offers_eject_again() {
    let f = Fixture::new(vec![t7()]).await;
    f.drives.mount(T7).await.unwrap();
    f.fake.calls();
    f.fake.fail(
        "unmount",
        UdisksError::new(
            "org.freedesktop.UDisks2.Error.DeviceBusy",
            "Error unmounting /dev/sda1: target is busy",
        ),
    );
    assert_eq!(
        f.drives.eject(T7).await,
        Err("Samsung PSSD T7 is in use".into())
    );
    // Not powered off while mounted.
    assert_eq!(f.fake.calls(), vec![format!("unmount {T7_FS}")]);
    assert_eq!(
        f.actions("Samsung PSSD T7 is in use"),
        vec!["default", "eject"]
    );
    let n = f
        .history()
        .into_iter()
        .find(|n| n["summary"] == json!("Samsung PSSD T7 is in use"))
        .unwrap();
    assert_eq!(
        n["body"],
        json!("Close what has files open on /run/media/alex/T7, then eject again.")
    );
    assert_eq!(f.part()["drives"][0]["mounted"], json!(true));
}

#[tokio::test]
async fn pulled_while_mounted_warns_and_pulled_otherwise_says_nothing() {
    let f = Fixture::new(vec![t7(), kingston()]).await;
    f.drives.mount(T7).await.unwrap();
    f.change(vec![kingston()]).await;
    assert!(f
        .summaries()
        .contains(&"Samsung PSSD T7 was removed without ejecting".to_owned()));

    let before = f.history().len();
    f.change(Vec::new()).await;
    assert_eq!(f.history().len(), before);
}

#[tokio::test]
async fn pulling_an_unmounted_drive_takes_its_notice_back() {
    let f = Fixture::new(Vec::new()).await;
    f.change(vec![t7()]).await;
    assert_eq!(f.history().len(), 1);
    f.change(Vec::new()).await;
    assert!(f.history().is_empty());
}

#[tokio::test]
async fn an_encrypted_drive_asks_for_its_passphrase_in_the_palette() {
    let f = Fixture::new(Vec::new()).await;
    f.change(vec![kingston()]).await;
    let summary = "Kingston DataTraveler 3.0 \u{b7} 64 GB";
    assert_eq!(f.actions(summary), vec!["default", "unlock"]);
    assert_eq!(f.history()[0]["body"], json!("Encrypted"));
    assert_eq!(f.part()["drives"][0]["locked"], json!(true));

    // Mount on a drive that is only a locked container asks too.
    f.drives.mount(KINGSTON).await.unwrap();
    let requests = f.part()["requests"].clone();
    assert_eq!(
        requests,
        json!([{
            "id": "drive:1",
            "kind": "drive",
            "drive": KINGSTON,
            "subject": "Kingston DataTraveler 3.0",
            "fields": [{ "key": "passphrase", "label": "Passphrase", "secret": true }],
            "message": "Passphrase for Kingston DataTraveler 3.0",
            "retry": false,
        }])
    );
    // Asked again: still one request.
    f.drives.ask_unlock(KINGSTON).unwrap();
    assert_eq!(f.part()["requests"].as_array().unwrap().len(), 1);
    assert!(f.drives.shown("drive:1"));

    // Wrong: the same request again, under a new id, saying so.
    f.drives
        .respond("drive:1", Secret::new("wrong".into()))
        .await
        .unwrap();
    let r = &f.part()["requests"][0];
    assert_eq!(r["id"], json!("drive:2"));
    assert_eq!(r["retry"], json!(true));
    assert_eq!(
        r["message"],
        json!("Wrong passphrase for Kingston DataTraveler 3.0. Try again.")
    );
    assert_eq!(f.part()["drives"][0]["busy"], json!(""));
    assert!(!f.drives.shown("drive:1"));

    f.fake.calls();
    f.drives
        .respond("drive:2", Secret::new("right".into()))
        .await
        .unwrap();
    assert_eq!(
        f.fake.calls(),
        vec![
            format!("unlock {KINGSTON_LUKS}"),
            format!("mount {CLEARTEXT}")
        ]
    );
    assert_eq!(f.part()["requests"], json!([]));
    let d = &f.part()["drives"][0];
    assert_eq!(d["locked"], json!(false));
    assert_eq!(d["mounts"], json!(["/run/media/alex/secret"]));
    assert!(f
        .summaries()
        .contains(&"Kingston DataTraveler 3.0 mounted".to_owned()));

    // Eject locks it again before powering off.
    f.drives.eject(KINGSTON).await.unwrap();
    assert_eq!(
        f.fake.calls(),
        vec![
            format!("unmount {CLEARTEXT}"),
            format!("lock {KINGSTON_LUKS}"),
            format!("power_off {KINGSTON}"),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn an_unlocked_container_with_nothing_to_mount_says_unlocked() {
    let f = Fixture::new(vec![kingston()]).await;
    f.fake
        .no_filesystem
        .store(true, std::sync::atomic::Ordering::SeqCst);
    f.drives.ask_unlock(KINGSTON).unwrap();
    f.drives
        .respond("drive:1", Secret::new("right".into()))
        .await
        .unwrap();
    // Unlocked, waited for a filesystem, mounted nothing.
    assert_eq!(f.fake.calls(), vec![format!("unlock {KINGSTON_LUKS}")]);
    assert!(f
        .summaries()
        .contains(&"Kingston DataTraveler 3.0 unlocked".to_owned()));
    assert!(!f.summaries().iter().any(|s| s.starts_with("Couldn't")));
    assert_eq!(
        f.actions("Kingston DataTraveler 3.0 unlocked"),
        vec!["eject"]
    );
    assert_eq!(f.part()["requests"], json!([]));
    assert_eq!(f.part()["drives"][0]["busy"], json!(""));
}

#[tokio::test]
async fn the_passphrase_is_never_in_the_part() {
    let f = Fixture::new(vec![kingston()]).await;
    f.drives.ask_unlock(KINGSTON).unwrap();
    f.drives
        .respond("drive:1", Secret::new("hunter2-wrong".into()))
        .await
        .unwrap();
    assert!(!f
        .hub
        .snapshot()
        .to_json(None)
        .to_string()
        .contains("hunter2"));
}

#[tokio::test]
async fn cancel_drops_the_request() {
    let f = Fixture::new(vec![kingston()]).await;
    f.drives.ask_unlock(KINGSTON).unwrap();
    assert!(f.drives.cancel("drive:1"));
    assert!(!f.drives.cancel("drive:1"));
    assert_eq!(f.part()["requests"], json!([]));
    assert!(f
        .drives
        .respond("drive:1", Secret::new("right".into()))
        .await
        .is_err());
}

#[tokio::test]
async fn a_failed_mount_says_why() {
    let f = Fixture::new(vec![t7()]).await;
    f.fake.fail(
        "mount",
        UdisksError::new(
            "org.freedesktop.UDisks2.Error.NotAuthorizedDismissed",
            "Not authorized to perform operation",
        ),
    );
    assert_eq!(
        f.drives.mount(T7).await,
        Err("Authentication was cancelled".into())
    );
    assert!(f
        .summaries()
        .contains(&"Couldn't mount Samsung PSSD T7".to_owned()));
    assert_eq!(f.part()["drives"][0]["busy"], json!(""));
}

#[tokio::test]
async fn without_udisks_the_part_says_unavailable() {
    let f = Fixture::new(Vec::new()).await;
    f.drives.attach(None);
    assert_eq!(f.part()["status"], json!("unavailable"));
    assert_eq!(
        f.drives.mount(T7).await,
        Err("udisks is not available".into())
    );
}

#[test]
fn sizes_read_as_they_are_sold() {
    assert_eq!(size_text(0), "0 B");
    assert_eq!(size_text(512), "512 B");
    assert_eq!(size_text(1_000_204_886_016), "1 TB");
    assert_eq!(size_text(64_023_257_088), "64 GB");
    assert_eq!(size_text(31_440_000_000), "31 GB");
    assert_eq!(size_text(3_200_000_000), "3.2 GB");
    assert_eq!(size_text(2_000_000_000), "2 GB");
    assert_eq!(size_text(999_999_999), "1 GB");
}

#[test]
fn labels_do_not_say_the_vendor_twice() {
    let mut d = t7();
    assert_eq!(d.label(), "Samsung PSSD T7");
    d.model = "Samsung T7 Shield".into();
    assert_eq!(d.label(), "Samsung T7 Shield");
    d.vendor.clear();
    assert_eq!(d.label(), "Samsung T7 Shield");
    d.model.clear();
    assert_eq!(d.label(), "T7");
    d.volumes.clear();
    assert_eq!(d.label(), "Removable drive");
}

#[test]
fn respond_params_never_quote_the_passphrase() {
    let (id, secret) =
        respond_params(json!({ "id": "drive:3", "values": { "passphrase": "pw" } })).unwrap();
    assert_eq!(id, "drive:3");
    assert_eq!(secret.as_str(), "pw");
    for bad in [
        json!({ "id": 3, "values": { "passphrase": "hunter2" } }),
        json!({ "id": "drive:3", "values": { "passphrase": 7 } }),
        json!({ "id": "drive:3", "values": { "passphrase": "hunter2" }, "x": "hunter2" }),
        json!("hunter2"),
    ] {
        let Err(err) = respond_params(bad) else {
            panic!("accepted a bad call");
        };
        assert!(!err.message.contains("hunter2"), "{}", err.message);
    }
}

// --- reading udisks' objects ------------------------------------------------

fn v(value: ZValue<'_>) -> OwnedValue {
    OwnedValue::try_from(value).unwrap()
}

fn path(p: &str) -> OwnedValue {
    v(ZValue::ObjectPath(
        ObjectPath::try_from(p.to_owned()).unwrap(),
    ))
}

fn bytes(s: &str) -> ZValue<'static> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    ZValue::from(b)
}

fn dict(entries: Vec<(&str, OwnedValue)>) -> super::dbus::Dict {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
}

fn drive_object(removable: bool, bus: &str, vendor: &str, model: &str) -> Interfaces {
    HashMap::from([(
        "org.freedesktop.UDisks2.Drive".to_owned(),
        dict(vec![
            ("Vendor", v(vendor.into())),
            ("Model", v(model.into())),
            ("Size", v(1_000u64.into())),
            ("Removable", v(removable.into())),
            ("MediaRemovable", v(false.into())),
            ("Ejectable", v(false.into())),
            ("CanPowerOff", v(true.into())),
            ("ConnectionBus", v(bus.into())),
        ]),
    )])
}

fn block(drive: &str, device: &str, kind: &str, label: &str) -> super::dbus::Dict {
    dict(vec![
        ("Drive", path(drive)),
        ("Device", v(bytes(device))),
        ("Size", v(500u64.into())),
        ("IdType", v(kind.into())),
        ("IdLabel", v(label.into())),
        ("HintIgnore", v(false.into())),
        ("CryptoBackingDevice", path("/")),
    ])
}

fn filesystem(mounts: &[&str]) -> super::dbus::Dict {
    let points: Vec<Vec<u8>> = mounts
        .iter()
        .map(|m| {
            let mut b = m.as_bytes().to_vec();
            b.push(0);
            b
        })
        .collect();
    dict(vec![("MountPoints", v(ZValue::from(points)))])
}

#[test]
fn udisks_objects_read_as_removable_drives() {
    let usb = "/org/freedesktop/UDisks2/drives/T7";
    let nvme = "/org/freedesktop/UDisks2/drives/Samsung_990";
    let stick = "/org/freedesktop/UDisks2/drives/Kingston";
    let reader = "/org/freedesktop/UDisks2/drives/Reader";
    let bd = |n: &str| format!("/org/freedesktop/UDisks2/block_devices/{n}");
    let mut objects = Objects::new();
    objects.insert(usb.into(), drive_object(true, "usb", "Samsung", "PSSD T7"));
    objects.insert(nvme.into(), drive_object(false, "", "", "Samsung SSD 990"));
    objects.insert(
        stick.into(),
        drive_object(false, "usb", "Kingston", "DataTraveler"),
    );
    objects.insert(
        reader.into(),
        drive_object(true, "usb", "Generic", "SD Reader"),
    );
    // Built-in eMMC holding the root: "sdio", not removable, HintSystem.
    let emmc = "/org/freedesktop/UDisks2/drives/eMMC";
    objects.insert(emmc.into(), drive_object(false, "sdio", "", "BJTD4R"));
    let mut root = block(emmc, "/dev/mmcblk0p2", "ext4", "");
    root.insert("HintSystem".into(), v(true.into()));
    objects.insert(
        bd("mmcblk0p2"),
        HashMap::from([
            ("org.freedesktop.UDisks2.Block".to_owned(), root),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                filesystem(&["/"]),
            ),
        ]),
    );
    // An SD card in the slot: "sdio" too, but its media is removable.
    let sd = "/org/freedesktop/UDisks2/drives/SD_Card";
    let mut card = drive_object(false, "sdio", "", "SD64G");
    card.get_mut("org.freedesktop.UDisks2.Drive")
        .unwrap()
        .insert("MediaRemovable".into(), v(true.into()));
    objects.insert(sd.into(), card);
    objects.insert(
        bd("mmcblk1p1"),
        HashMap::from([
            (
                "org.freedesktop.UDisks2.Block".to_owned(),
                block(sd, "/dev/mmcblk1p1", "exfat", "CARD"),
            ),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                filesystem(&[]),
            ),
        ]),
    );
    // The T7: its partition table (neither filesystem nor container), a
    // mounted exFAT and an ignored one.
    objects.insert(
        bd("sda"),
        HashMap::from([(
            "org.freedesktop.UDisks2.Block".to_owned(),
            block(usb, "/dev/sda", "", ""),
        )]),
    );
    objects.insert(
        bd("sda1"),
        HashMap::from([
            (
                "org.freedesktop.UDisks2.Block".to_owned(),
                block(usb, "/dev/sda1", "exfat", "T7"),
            ),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                filesystem(&["/run/media/alex/T7"]),
            ),
        ]),
    );
    let mut ignored = block(usb, "/dev/sda2", "vfat", "EFI");
    ignored.insert("HintIgnore".into(), v(true.into()));
    objects.insert(
        bd("sda2"),
        HashMap::from([
            ("org.freedesktop.UDisks2.Block".to_owned(), ignored),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                filesystem(&[]),
            ),
        ]),
    );
    // The internal disk's root: not removable.
    objects.insert(
        bd("nvme0n1p2"),
        HashMap::from([
            (
                "org.freedesktop.UDisks2.Block".to_owned(),
                block(nvme, "/dev/nvme0n1p2", "ext4", ""),
            ),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                filesystem(&["/"]),
            ),
        ]),
    );
    // The Kingston: an unlocked container, its cleartext mounted.
    objects.insert(
        bd("sdb1"),
        HashMap::from([
            (
                "org.freedesktop.UDisks2.Block".to_owned(),
                block(stick, "/dev/sdb1", "crypto_LUKS", ""),
            ),
            ("org.freedesktop.UDisks2.Encrypted".to_owned(), dict(vec![])),
        ]),
    );
    let mut clear = block("/", "/dev/dm-0", "ext4", "secret");
    clear.insert("CryptoBackingDevice".into(), path(&bd("sdb1")));
    objects.insert(
        bd("dm_2d0"),
        HashMap::from([
            ("org.freedesktop.UDisks2.Block".to_owned(), clear),
            (
                "org.freedesktop.UDisks2.Filesystem".to_owned(),
                filesystem(&["/run/media/alex/secret"]),
            ),
        ]),
    );

    let drives = read_drives(&objects);
    // By label; the reader has no card, the NVMe and the eMMC are the
    // system's.
    let ids: Vec<&str> = drives.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, vec![stick, usb, sd]);

    let t7 = &drives[1];
    assert_eq!(t7.label(), "Samsung PSSD T7");
    assert!(t7.can_power_off);
    assert_eq!(t7.volumes.len(), 1);
    assert_eq!(
        t7.volumes[0],
        Volume {
            block: bd("sda1"),
            device: "/dev/sda1".into(),
            label: "T7".into(),
            kind: "exfat".into(),
            size: 500,
            filesystem: Some(bd("sda1")),
            mounts: vec!["/run/media/alex/T7".into()],
            ..Volume::default()
        }
    );

    let k = &drives[0].volumes[0];
    assert!(k.encrypted);
    assert!(!k.locked());
    assert_eq!(k.cleartext.as_deref(), Some(bd("dm_2d0").as_str()));
    assert_eq!(k.filesystem.as_deref(), Some(bd("dm_2d0").as_str()));
    assert_eq!(k.label, "secret");
    assert_eq!(k.kind_label(), "ext4");
    assert_eq!(k.mounts, vec!["/run/media/alex/secret".to_owned()]);
}
