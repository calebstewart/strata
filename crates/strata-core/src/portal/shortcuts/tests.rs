use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};
use zbus::zvariant::OwnedObjectPath;

use super::keys::Trigger;
use super::*;
use crate::portal::dialog::{BoxFuture as DialogFuture, Dialogs, Placer};
use crate::state::StateHub;
use crate::store::Store;

struct Nowhere;

impl Placer for Nowhere {
    fn monitor<'a>(&'a self, _app_id: &'a str) -> DialogFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
}

#[derive(Default)]
struct FakeHypr {
    binds: Mutex<Vec<LiveBind>>,
    log: Mutex<Vec<String>>,
}

impl FakeHypr {
    fn with(binds: Vec<LiveBind>) -> Arc<Self> {
        Arc::new(Self {
            binds: Mutex::new(binds),
            log: Mutex::new(Vec::new()),
        })
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn ours(&self) -> Vec<String> {
        self.binds
            .lock()
            .unwrap()
            .iter()
            .filter(|b| b.ours().is_some())
            .map(|b| format!("{}:{}", b.modmask, b.key))
            .collect()
    }

    /// A config reload: every runtime bind goes.
    fn reload(&self, binds: Vec<LiveBind>) {
        *self.binds.lock().unwrap() = binds;
    }
}

impl Binder for FakeHypr {
    fn binds(&self) -> BoxFuture<'_, Result<Vec<LiveBind>, String>> {
        Box::pin(async { Ok(self.binds.lock().unwrap().clone()) })
    }

    fn bind<'a>(
        &'a self,
        _name: u64,
        trigger: &'a Trigger,
        description: &'a str,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.log
                .lock()
                .unwrap()
                .push(format!("bind {}", trigger.combo()));
            self.binds.lock().unwrap().push(LiveBind {
                modmask: trigger.mods,
                key: trigger.key.clone(),
                description: description.to_owned(),
                ..Default::default()
            });
            Ok(())
        })
    }

    fn unbind<'a>(&'a self, name: u64, trigger: &'a Trigger) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let mut binds = self.binds.lock().unwrap();
            let ours =
                |b: &LiveBind| b.ours() == Some(name) && trigger.taken_by(b.modmask, &b.key, false);
            // As Hyprland's: only sent while the bind there is this one's.
            if binds.iter().any(ours) {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("unbind {}", trigger.combo()));
                binds.retain(|b| !ours(b));
            }
            Ok(())
        })
    }

    fn capture(&self, on: bool) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            self.log.lock().unwrap().push(format!("capture {on}"));
            Ok(())
        })
    }
}

#[derive(Default)]
struct FakeKeys(
    Mutex<BTreeMap<u64, (String, String)>>,
    /// Not registered with Hyprland.
    std::sync::atomic::AtomicBool,
);

impl Keys for FakeKeys {
    fn register(&self, name: u64, description: &str, trigger: &str) {
        self.0
            .lock()
            .unwrap()
            .insert(name, (description.to_owned(), trigger.to_owned()));
    }
    fn unregister(&self, name: u64) {
        self.0.lock().unwrap().remove(&name);
    }
    fn connected(&self) -> bool {
        !self.1.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[derive(Default)]
struct FakeSignals(Mutex<Vec<String>>);

impl Emitter for FakeSignals {
    fn activated<'a>(
        &'a self,
        session: &'a OwnedObjectPath,
        id: &'a str,
        timestamp: u64,
        down: bool,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let what = if down { "Activated" } else { "Deactivated" };
            self.0
                .lock()
                .unwrap()
                .push(format!("{what} {session} {id} {timestamp}"));
        })
    }
    fn changed<'a>(
        &'a self,
        session: &'a OwnedObjectPath,
        shortcuts: Vec<Bound>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let list: Vec<String> = shortcuts
                .iter()
                .map(|b| format!("{}={}", b.id, b.trigger))
                .collect();
            self.0
                .lock()
                .unwrap()
                .push(format!("ShortcutsChanged {session} [{}]", list.join(", ")));
        })
    }
}

fn nix(modmask: u32, key: &str, name: &str) -> LiveBind {
    LiveBind {
        modmask,
        key: key.into(),
        description: format!("strata:{name}"),
        ..Default::default()
    }
}

struct Fixture {
    hub: Arc<StateHub>,
    dialogs: Arc<Dialogs>,
    hypr: Arc<FakeHypr>,
    keys: Arc<FakeKeys>,
    signals: Arc<FakeSignals>,
    store: Store,
    core: Arc<Shortcuts>,
}

impl Fixture {
    fn new(binds: Vec<LiveBind>) -> Self {
        Self::with_store(Store::open_in_memory().unwrap(), FakeHypr::with(binds))
    }

    fn with_store(store: Store, hypr: Arc<FakeHypr>) -> Self {
        let hub = Arc::new(StateHub::new());
        let dialogs = Dialogs::new(hub.clone(), Arc::new(Nowhere));
        let keys = Arc::new(FakeKeys::default());
        let signals = Arc::new(FakeSignals::default());
        let core = Shortcuts::new(Some(store.clone()), hub.clone(), hypr.clone(), keys.clone());
        core.attach(signals.clone());
        Self {
            hub,
            dialogs,
            hypr,
            keys,
            signals,
            store,
            core,
        }
    }

    fn session(&self, n: u32, app: &str) -> OwnedObjectPath {
        let path =
            OwnedObjectPath::try_from(format!("/org/freedesktop/portal/desktop/session/1_0/s{n}"))
                .unwrap();
        self.core
            .create_session(path.clone(), app.into(), Some(":1.5".into()));
        path
    }

    fn part(&self, name: &str) -> Value {
        self.hub
            .snapshot()
            .parts
            .get(name)
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// Waits for the card, and returns it.
    async fn card(&self) -> Value {
        for _ in 0..200 {
            if let Some(d) = self.part("portalDialogs").get(0) {
                return d.clone();
            }
            tokio::task::yield_now().await;
        }
        panic!("no card");
    }

    /// Answers the card: `keys` is what was ticked, id to combo.
    async fn answer(&self, response: u32, keys: Value) {
        let card = self.card().await;
        let id = card["id"].as_u64().unwrap();
        self.dialogs.shown(id).unwrap();
        let mut results = Map::new();
        results.insert("shortcuts".into(), keys);
        assert!(self.dialogs.answer(id, response, results).unwrap());
    }

    fn bind(
        &self,
        session: &OwnedObjectPath,
        shortcuts: &[(&str, &str, &str)],
    ) -> tokio::task::JoinHandle<Result<Option<Vec<Bound>>, ()>> {
        let core = self.core.clone();
        let dialogs = self.dialogs.clone();
        let session = session.clone();
        let requested: Vec<Requested> = shortcuts
            .iter()
            .map(|(id, description, preferred)| Requested {
                id: (*id).into(),
                description: (*description).into(),
                preferred: (*preferred).into(),
            })
            .collect();
        tokio::spawn(async move {
            core.bind_shortcuts(
                &dialogs,
                &session,
                Some(":1.5"),
                requested,
                "wayland:x".into(),
            )
            .await
        })
    }

    fn signals(&self) -> Vec<String> {
        std::mem::take(&mut *self.signals.0.lock().unwrap())
    }
}

const SIGNAL: &str = "org.signal.Signal";

fn signal_shortcuts() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("ptt", "Push to talk", "CTRL+SHIFT+m"),
        ("mute", "Toggle mute", "LOGO+m"),
        ("answer", "Answer call", ""),
    ]
}

#[tokio::test]
async fn the_card_lists_new_shortcuts_and_what_is_taken() {
    let f = Fixture::new(vec![nix(keys::SUPER, "M", "toggle-mic")]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(&s, &signal_shortcuts());
    let card = f.card().await;
    assert_eq!(card["kind"], "shortcuts");
    assert_eq!(card["appId"], SIGNAL);
    assert_eq!(card["body"]["persistent"], true);
    let rows = &card["body"]["shortcuts"];
    assert_eq!(rows[0]["id"], "ptt");
    assert_eq!(rows[0]["key"], "CTRL + SHIFT + M");
    assert_eq!(rows[0]["display"], "Ctrl+Shift+M");
    assert!(rows[0].get("problem").is_none(), "{rows}");
    assert_eq!(rows[1]["problem"], "taken");
    assert_eq!(rows[1]["takenBy"], "toggle-mic");
    assert_eq!(rows[2]["key"], "");

    // Push to talk with its key, answer with none, mute not ticked.
    f.answer(0, json!({ "ptt": "CTRL + SHIFT + M", "answer": "" }))
        .await;
    let bound = bound.await.unwrap().unwrap().unwrap();
    assert_eq!(
        bound,
        vec![
            Bound {
                id: "ptt".into(),
                description: "Push to talk".into(),
                trigger: "Ctrl+Shift+M".into()
            },
            Bound {
                id: "answer".into(),
                description: "Answer call".into(),
                trigger: "".into()
            },
        ]
    );
    assert_eq!(f.hypr.log(), ["bind CTRL + SHIFT + M"]);
    assert_eq!(f.keys.0.lock().unwrap().len(), 2);
    let rows = store::load(&f.store.conn()).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].trigger,
        Some(Trigger::parse("CTRL+SHIFT+M").unwrap())
    );
    assert_eq!(rows[1].trigger, None);

    let part = f.part("appShortcuts");
    assert_eq!(part[0]["state"], "bound");
    assert_eq!(part[0]["live"], true);
    assert_eq!(part[1]["state"], "nokey");
}

#[tokio::test]
async fn approved_shortcuts_are_bound_again_without_asking() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let first = f.bind(&s, &signal_shortcuts()[..1]);
    f.answer(0, json!({ "ptt": "CTRL + SHIFT + M" })).await;
    first.await.unwrap().unwrap();

    // Signal starts again: a new session, the same shortcut, no card.
    let again = f.session(2, SIGNAL);
    let bound = f
        .bind(&again, &signal_shortcuts()[..1])
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(bound[0].trigger, "Ctrl+Shift+M");
    assert_eq!(f.part("portalDialogs"), json!([]));
    assert_eq!(f.hypr.log(), ["bind CTRL + SHIFT + M"]);

    // And after strata-core restarts, from the store.
    let restarted = Fixture::with_store(f.store.clone(), FakeHypr::with(vec![]));
    restarted.core.sync().await;
    assert_eq!(restarted.hypr.log(), ["bind CTRL + SHIFT + M"]);
    let s = restarted.session(3, SIGNAL);
    let bound = restarted
        .bind(&s, &signal_shortcuts()[..1])
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(bound.len(), 1);
}

#[tokio::test]
async fn denying_stores_nothing() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(&s, &signal_shortcuts());
    f.answer(1, json!({})).await;
    assert_eq!(bound.await.unwrap(), Ok(None));
    assert!(store::load(&f.store.conn()).unwrap().is_empty());
    assert!(f.hypr.log().is_empty());
}

#[tokio::test]
async fn a_key_taken_meanwhile_is_never_taken() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(&s, &signal_shortcuts()[..1]);
    f.card().await;
    // A nix bind arrives while the card is up.
    f.hypr
        .reload(vec![nix(keys::CTRL | keys::SHIFT, "M", "mic")]);
    f.answer(0, json!({ "ptt": "CTRL + SHIFT + M" })).await;
    let bound = bound.await.unwrap().unwrap().unwrap();
    assert_eq!(bound[0].trigger, "");
    assert!(f.hypr.log().is_empty());

    // An answer with a key the card would not offer is not bound either.
    let s2 = f.session(2, "org.example.Other");
    let other = f.bind(&s2, &[("x", "X", "")]);
    f.answer(0, json!({ "x": "m" })).await;
    assert_eq!(other.await.unwrap().unwrap().unwrap()[0].trigger, "");
}

#[tokio::test]
async fn presses_reach_the_apps_sessions_that_bound_them() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let other = f.session(2, "org.example.Other");
    let bound = f.bind(&s, &signal_shortcuts()[..1]);
    f.answer(0, json!({ "ptt": "CTRL + SHIFT + M" })).await;
    bound.await.unwrap().unwrap();
    let name = f.core.find(SIGNAL, Some("ptt"))[0];

    f.core.key(name, true, 1000).await;
    f.core.key(name, false, 1450).await;
    let path = s.as_str();
    assert_eq!(
        f.signals(),
        [
            format!("Activated {path} ptt 1000"),
            format!("Deactivated {path} ptt 1450")
        ]
    );
    // A session of the app that did not bind it hears nothing.
    let _ = other;
    let idle = f.session(3, SIGNAL);
    f.core.key(name, true, 2000).await;
    assert_eq!(f.signals(), [format!("Activated {path} ptt 2000")]);
    let _ = idle;
}

#[tokio::test]
async fn an_app_with_no_id_keeps_its_keys_for_its_session_only() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, "");
    let bound = f.bind(&s, &[("play", "Play / pause", "LOGO+p")]);
    let card = f.card().await;
    assert_eq!(card["body"]["persistent"], false);
    f.answer(0, json!({ "play": "SUPER + P" })).await;
    assert_eq!(bound.await.unwrap().unwrap().unwrap()[0].trigger, "Super+P");
    assert!(store::load(&f.store.conn()).unwrap().is_empty());
    assert_eq!(f.part("appShortcuts")[0]["stored"], false);

    // Another app with no id does not get it without asking.
    let s2 = f.session(2, "");
    let second = f.bind(&s2, &[("play", "Play / pause", "LOGO+p")]);
    let card = f.card().await;
    assert_eq!(card["body"]["shortcuts"][0]["problem"], "taken");
    f.answer(1, json!({})).await;
    assert_eq!(second.await.unwrap(), Ok(None));

    f.core.end_session(&s).await;
    assert_eq!(f.hypr.log(), ["bind SUPER + P", "unbind SUPER + P"]);
    assert!(f.keys.0.lock().unwrap().is_empty());
    assert_eq!(f.part("appShortcuts"), json!([]));
}

#[tokio::test]
async fn a_reload_binds_them_again_unless_the_key_was_taken() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(
        &s,
        &[
            ("ptt", "Push to talk", "CTRL+SHIFT+m"),
            ("mute", "Mute", "CTRL+ALT+m"),
        ],
    );
    f.answer(
        0,
        json!({ "ptt": "CTRL + SHIFT + M", "mute": "CTRL + ALT + M" }),
    )
    .await;
    bound.await.unwrap().unwrap();

    // The keymap now binds Ctrl+Alt+M itself.
    f.hypr
        .reload(vec![nix(keys::CTRL | keys::ALT, "M", "lock")]);
    f.core.sync().await;
    assert_eq!(f.hypr.ours(), ["5:M"]);
    let part = f.part("appShortcuts");
    assert_eq!(part[0]["state"], "bound");
    assert_eq!(part[1]["state"], "taken");
    assert_eq!(part[1]["takenBy"], "lock");

    // A second sync binds nothing twice.
    f.core.sync().await;
    assert_eq!(f.hypr.ours(), ["5:M"]);

    // Removing the taken one leaves the keymap's bind alone.
    let mute = f.core.find(SIGNAL, Some("mute"));
    f.core.remove(&mute).await;
    assert!(!f.hypr.log().iter().any(|l| l == "unbind CTRL + ALT + M"));
}

#[tokio::test]
async fn removing_one_tells_the_app_and_asks_again_next_time() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(&s, &signal_shortcuts()[..1]);
    f.answer(0, json!({ "ptt": "CTRL + SHIFT + M" })).await;
    bound.await.unwrap().unwrap();
    f.signals();

    assert_eq!(f.core.remove(&f.core.find(SIGNAL, None)).await, 1);
    assert!(f.hypr.ours().is_empty());
    assert!(store::load(&f.store.conn()).unwrap().is_empty());
    assert_eq!(f.signals(), [format!("ShortcutsChanged {} []", s.as_str())]);

    let again = f.bind(&s, &signal_shortcuts()[..1]);
    f.answer(1, json!({})).await;
    assert_eq!(again.await.unwrap(), Ok(None));
}

#[tokio::test]
async fn rebinding_checks_the_key_and_tells_the_app() {
    let f = Fixture::new(vec![nix(keys::SUPER, "Q", "close-window")]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(&s, &signal_shortcuts()[..1]);
    f.answer(0, json!({ "ptt": "CTRL + SHIFT + M" })).await;
    bound.await.unwrap().unwrap();
    f.signals();
    let name = f.core.find(SIGNAL, Some("ptt"))[0];

    let err = f.core.rebind(name, Some("SUPER + Q")).await.unwrap_err();
    assert!(err.message.contains("close-window"), "{}", err.message);
    assert_eq!(
        f.core.check("SUPER + Q", Some(name)).await["takenBy"],
        "close-window"
    );
    // Its own key is no conflict.
    assert!(f
        .core
        .check("CTRL + SHIFT + M", Some(name))
        .await
        .get("problem")
        .is_none());
    assert_eq!(f.core.check("m", None).await["problem"], "bare");

    let view = f.core.rebind(name, Some("CTRL + ALT + P")).await.unwrap();
    assert_eq!(view["display"], "Ctrl+Alt+P");
    assert_eq!(f.hypr.ours(), ["12:P"]);
    assert_eq!(
        f.signals(),
        [format!("ShortcutsChanged {} [ptt=Ctrl+Alt+P]", s.as_str())]
    );
    assert_eq!(
        store::load(&f.store.conn()).unwrap()[0].trigger,
        Some(Trigger::parse("CTRL+ALT+P").unwrap())
    );

    f.core.rebind(name, None).await.unwrap();
    assert!(f.hypr.ours().is_empty());
    assert_eq!(f.part("appShortcuts")[0]["state"], "nokey");
}

#[tokio::test]
async fn another_connection_cannot_use_a_session() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let got = f
        .core
        .bind_shortcuts(&f.dialogs, &s, Some(":1.99"), vec![], String::new())
        .await;
    assert_eq!(got, Err(()));
    assert_eq!(f.core.list_session(&s, Some(":1.99")), None);
    assert_eq!(f.core.list_session(&s, Some(":1.5")), Some(vec![]));
}

#[tokio::test(start_paused = true)]
async fn capture_ends_on_its_own() {
    let f = Fixture::new(vec![]);
    let mut events = f.hub.events();
    f.core.capture(true).await.unwrap();
    tokio::time::sleep(CAPTURE_FOR + std::time::Duration::from_secs(1)).await;
    assert_eq!(f.hypr.log(), ["capture true", "capture false"]);
    // The shell is told, and stops waiting for a key.
    let e = events.recv().await.unwrap();
    assert_eq!(e.method, "shortcuts.captureEnded");

    // Ended by the shell first: the timer leaves it be.
    f.core.capture(true).await.unwrap();
    f.core.capture(false).await.unwrap();
    tokio::time::sleep(CAPTURE_FOR * 2).await;
    assert!(events.try_recv().is_err(), "ended by the shell: no event");
    assert_eq!(
        f.hypr.log(),
        [
            "capture true",
            "capture false",
            "capture true",
            "capture false"
        ]
    );
}

#[tokio::test]
async fn configure_asks_the_shell_for_the_keys_list() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let mut events = f.hub.events();
    f.core.configure(&s, Some(":1.5"));
    let e = events.recv().await.unwrap();
    assert_eq!(e.method, "shortcuts.configure");
    assert_eq!(e.params, json!({ "appId": SIGNAL }));
}

#[tokio::test]
async fn a_session_that_ends_while_asking_binds_nothing() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, "");
    let bound = f.bind(&s, &[("play", "Play / pause", "LOGO+p")]);
    f.card().await;
    f.core.end_session(&s).await;
    f.answer(0, json!({ "play": "SUPER + P" })).await;
    let _ = bound.await.unwrap();
    assert!(f.hypr.log().is_empty(), "{:?}", f.hypr.log());
    assert!(f.keys.0.lock().unwrap().is_empty());
    assert_eq!(f.part("appShortcuts"), json!([]));
}

#[test]
fn a_stored_row_is_taken_over_by_a_new_approval() {
    let store = Store::open_in_memory().unwrap();
    let conn = store.conn();
    let first = store::insert(&conn, SIGNAL, "ptt", "Push to talk", None).unwrap();
    let t = Trigger::parse("CTRL+SHIFT+m").unwrap();
    let again = store::insert(&conn, SIGNAL, "ptt", "Talk", Some(&t)).unwrap();
    assert_eq!(first, again);
    let rows = store::load(&conn).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].trigger, Some(t));
}

#[tokio::test]
async fn a_rebind_the_store_refuses_leaves_the_old_key() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(&s, &signal_shortcuts()[..1]);
    f.answer(0, json!({ "ptt": "CTRL + SHIFT + M" })).await;
    bound.await.unwrap().unwrap();
    let name = f.core.find(SIGNAL, Some("ptt"))[0];
    f.store
        .conn()
        .execute("DROP TABLE app_shortcuts", [])
        .unwrap();
    assert!(f.core.rebind(name, Some("CTRL + ALT + P")).await.is_err());
    assert_eq!(f.hypr.ours(), ["5:M"]);
    assert_eq!(f.part("appShortcuts")[0]["state"], "bound");
}

#[tokio::test]
async fn binds_with_no_shortcut_are_unbound_on_sync() {
    // One left by an earlier run, for a shortcut removed since.
    let left = LiveBind {
        modmask: keys::SUPER | 16,
        key: "P".into(),
        description: format!("{APP}:99:{SIGNAL}/play"),
        ..Default::default()
    };
    let f = Fixture::new(vec![left, nix(keys::SUPER, "Q", "close-window")]);
    f.core.sync().await;
    assert_eq!(f.hypr.log(), ["unbind SUPER + P"]);
    assert!(f.hypr.ours().is_empty());
}

#[tokio::test]
async fn a_failed_shortcut_still_frees_its_key_when_removed() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(&s, &signal_shortcuts()[..1]);
    f.answer(0, json!({ "ptt": "CTRL + SHIFT + M" })).await;
    bound.await.unwrap().unwrap();
    // A restart: the bind is still in Hyprland, the entry starts as failed.
    let f = Fixture::with_store(f.store.clone(), f.hypr.clone());
    assert_ne!(f.part("appShortcuts")[0]["state"], "bound");
    let name = f.core.find(SIGNAL, Some("ptt"))[0];
    f.core.rebind(name, None).await.unwrap();
    assert!(f.hypr.ours().is_empty());
}

#[tokio::test]
async fn named_keys_conflict_whatever_their_case() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(&s, &[("play", "Play", "LOGO+XF86AudioPlay")]);
    f.answer(0, json!({ "play": "SUPER + XF86AudioPlay" }))
        .await;
    bound.await.unwrap().unwrap();
    assert_eq!(
        f.core.check("SUPER + xf86audioplay", None).await["problem"],
        "taken"
    );
}

#[tokio::test]
async fn bound_shortcuts_are_not_working_while_unregistered() {
    let f = Fixture::new(vec![]);
    let s = f.session(1, SIGNAL);
    let bound = f.bind(&s, &signal_shortcuts()[..1]);
    f.answer(0, json!({ "ptt": "CTRL + SHIFT + M" })).await;
    bound.await.unwrap().unwrap();
    assert_eq!(f.part("appShortcuts")[0]["state"], "bound");
    f.keys.1.store(true, std::sync::atomic::Ordering::SeqCst);
    f.core.publish();
    assert_eq!(f.part("appShortcuts")[0]["state"], "unregistered");
}
